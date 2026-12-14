use std::{error::Error, fs, io, path::{Component, Path, PathBuf}};

type Res<T> = Result<T, Box<dyn Error>>;

/// Rejects absolute paths, "..", and drive or stream syntax inside archives.
fn safe(p: &Path) -> bool {
    !p.to_string_lossy().contains(':')
        && p.components().all(|c| matches!(c, Component::Normal(_) | Component::CurDir))
}

fn clean(name: &str) -> PathBuf {
    PathBuf::from(name.replace('\\', "/"))
}

/// Copies in chunks, reporting bytes done out of the archive's unpacked total.
fn copy(from: &mut dyn io::Read, to: &Path, done: &mut u64, total: u64, progress: &mut dyn FnMut(u64, u64)) -> io::Result<()> {
    let mut file = fs::File::create(to)?;
    let mut buf = vec![0u8; 1 << 16];
    loop {
        let n = from.read(&mut buf)?;
        if n == 0 {
            return Ok(());
        }
        io::Write::write_all(&mut file, &buf[..n])?;
        *done += n as u64;
        progress(*done, total);
    }
}

fn unpack(archive: &Path, out: &Path, progress: &mut dyn FnMut(u64, u64)) -> Res<bool> {
    let mut done = 0u64;
    let mut magic = [0u8; 4];
    let n = io::Read::read(&mut fs::File::open(archive)?, &mut magic)?;
    match &magic[..n] {
        [b'P', b'K', ..] => {
            let mut zip = zip::ZipArchive::new(fs::File::open(archive)?)?;
            let mut total = 0u64;
            for i in 0..zip.len() {
                total += zip.by_index_raw(i)?.size();
            }
            for i in 0..zip.len() {
                let mut entry = zip.by_index(i)?;
                let rel = clean(entry.name());
                if !safe(&rel) {
                    return Err(format!("unsafe path in archive: {}", entry.name()).into());
                }
                let dest = out.join(rel);
                if entry.is_dir() {
                    fs::create_dir_all(&dest)?;
                } else {
                    fs::create_dir_all(dest.parent().ok_or("bad path")?)?;
                    copy(&mut entry, &dest, &mut done, total, progress)?;
                }
            }
        }
        [b'7', b'z', 0xBC, 0xAF] => {
            let total: u64 = sevenz_rust2::Archive::open(archive)?.files.iter().map(|f| f.size).sum();
            sevenz_rust2::decompress_file_with_extract_fn(archive, out, |entry, reader, _| {
                let rel = clean(entry.name());
                if !safe(&rel) {
                    return Err(io::Error::other("unsafe path in archive").into());
                }
                let dest = out.join(rel);
                if entry.is_directory() {
                    fs::create_dir_all(&dest)?;
                } else {
                    if let Some(parent) = dest.parent() {
                        fs::create_dir_all(parent)?;
                    }
                    copy(reader, &dest, &mut done, total, progress)?;
                }
                Ok(true)
            })?;
        }
        [b'R', b'a', b'r', b'!'] => {
            // RAR reports no progress inside a file, so this advances file by file.
            let mut total = 0u64;
            for entry in unrar::Archive::new(archive).open_for_listing()? {
                total += entry?.unpacked_size as u64;
            }
            let mut rar = unrar::Archive::new(archive).open_for_processing()?;
            while let Some(header) = rar.read_header()? {
                let name = header.entry().filename.clone();
                if !safe(&clean(&name.to_string_lossy())) {
                    return Err("unsafe path in archive".into());
                }
                let size = header.entry().unpacked_size as u64;
                rar = if header.entry().is_file() {
                    header.extract_with_base(out)?
                } else {
                    header.skip()?
                };
                done += size;
                progress(done, total);
            }
        }
        _ => return Ok(false),
    }
    Ok(true)
}

pub fn is_archive(path: &Path) -> bool {
    let mut magic = [0u8; 4];
    fs::File::open(path).and_then(|mut f| io::Read::read(&mut f, &mut magic)).is_ok_and(|n| {
        matches!(&magic[..n], [b'P', b'K', ..] | [b'7', b'z', 0xBC, 0xAF] | [b'R', b'a', b'r', b'!'])
    })
}

/// Moves a downloaded installer out of the staging folder into <mods>/Installers.
pub fn keep_installer(file: &Path, mods: &Path) -> Res<PathBuf> {
    let dir = mods.join("Installers");
    fs::create_dir_all(&dir)?;
    let dest = unused(&dir, &file.file_name().ok_or("bad file name")?.to_string_lossy());
    fs::rename(file, &dest)?;
    if let Some(stage) = file.parent() {
        let _ = fs::remove_dir(stage);
    }
    Ok(dest)
}

pub fn unused(dir: &Path, name: &str) -> PathBuf {
    let mut p = dir.join(name);
    let mut i = 2;
    while p.exists() {
        p = dir.join(format!("{name} ({i})"));
        i += 1;
    }
    p
}

pub fn merge(from: &Path, to: &Path) -> io::Result<()> {
    fs::create_dir_all(to)?;
    for e in fs::read_dir(from)? {
        let e = e?;
        let dest = to.join(e.file_name());
        if e.file_type()?.is_dir() {
            merge(&e.path(), &dest)?;
        } else {
            fs::copy(e.path(), dest)?;
        }
    }
    Ok(())
}

/// Installs a finished download from its staging folder into the mods folder.
pub fn install(archive: &Path, mods: &Path, own_folder: bool, progress: &mut dyn FnMut(u64, u64)) -> Res<String> {
    let stage = archive.parent().ok_or("bad download path")?;
    let file = archive.file_name().ok_or("bad file name")?.to_string_lossy().into_owned();
    let out = stage.join("out");
    fs::create_dir_all(&out)?;

    let message = if !unpack(archive, &out, progress)? {
        let dest = unused(mods, &file);
        fs::rename(archive, &dest)?;
        format!("{file} is not a zip, 7z or rar, so it was saved as is")
    } else if own_folder {
        let items: Vec<_> = fs::read_dir(&out)?.collect::<Result<_, _>>()?;
        // An archive that already wraps everything in one folder keeps that folder.
        let (src, name) = match items.as_slice() {
            [one] if one.file_type()?.is_dir() => {
                (one.path(), one.file_name().to_string_lossy().into_owned())
            }
            _ => {
                let stem = archive.file_stem().ok_or("bad file name")?;
                (out.clone(), stem.to_string_lossy().into_owned())
            }
        };
        let dest = unused(mods, &name);
        fs::rename(src, &dest)?;
        format!("Installed {}", dest.file_name().unwrap_or_default().to_string_lossy())
    } else {
        merge(&out, mods)?;
        format!("Unzipped {file} into the mods folder")
    };
    fs::remove_dir_all(stage)?;
    Ok(message)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;
    use zip::write::SimpleFileOptions;

    fn setup(tag: &str, entry: &str) -> (PathBuf, PathBuf) {
        let root = std::env::temp_dir().join(format!("mg-test-{tag}-{}", std::process::id()));
        let stage = root.join(".incoming/1");
        fs::create_dir_all(&stage).unwrap();
        let path = stage.join("cool.zip");
        let mut z = zip::ZipWriter::new(fs::File::create(&path).unwrap());
        z.start_file(entry, SimpleFileOptions::default()).unwrap();
        z.write_all(b"hi").unwrap();
        z.finish().unwrap();
        (root, path)
    }

    #[test]
    fn installs_zip_and_removes_archive() {
        let (root, zip) = setup("ok", "data/a.txt");
        install(&zip, &root, true, &mut |_, _| {}).unwrap();
        assert!(root.join("data/a.txt").exists());
        assert!(!zip.exists());
    }

    #[test]
    fn loose_files_get_a_folder() {
        let (root, zip) = setup("loose", "a.txt");
        install(&zip, &root, true, &mut |_, _| {}).unwrap();
        assert!(root.join("cool/a.txt").exists());
    }

    #[test]
    fn rejects_path_escape() {
        let (root, zip) = setup("bad", "../../evil.txt");
        assert!(install(&zip, &root, true, &mut |_, _| {}).is_err());
        assert!(!root.join("evil.txt").exists());
    }
}
