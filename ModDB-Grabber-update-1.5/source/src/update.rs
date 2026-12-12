use std::{fs, io, path::PathBuf, time::{SystemTime, UNIX_EPOCH}};

const FILES: [&str; 3] = ["moddb-grabber.exe", "WebView2Loader.dll", "moddb_account.dll"];

/// Replaces the app's files from an update zip. Returns the exe to restart.
pub fn apply(zip_path: &std::path::Path) -> Result<PathBuf, Box<dyn std::error::Error>> {
    let exe = std::env::current_exe()?;
    let dir = exe.parent().ok_or("no app folder")?;
    let mut zip = zip::ZipArchive::new(fs::File::open(zip_path)?)?;
    if zip.by_name(FILES[0]).is_err() {
        return Err("That isn't a ModDB Grabber update file.".into());
    }
    // Unpack everything first so a damaged zip changes nothing.
    let mut ready = Vec::new();
    for name in FILES {
        let Ok(mut entry) = zip.by_name(name) else { continue };
        let new = dir.join(format!("{name}.new"));
        io::copy(&mut entry, &mut fs::File::create(&new)?)?;
        ready.push((new, dir.join(name)));
    }
    let stamp = SystemTime::now().duration_since(UNIX_EPOCH)?.as_millis();
    let mut done: Vec<(PathBuf, Option<PathBuf>)> = Vec::new();
    for (new, target) in ready {
        // Windows lets a running exe or DLL be renamed, but not overwritten.
        let old = target.exists().then(|| PathBuf::from(format!("{}.{stamp}.old", target.display())));
        let swap = old.as_ref().map_or(Ok(()), |o| fs::rename(&target, o))
            .and_then(|_| fs::rename(&new, &target));
        done.push((target, old));
        if let Err(e) = swap {
            for (target, old) in done.iter().rev() {
                if let Some(old) = old.as_ref().filter(|o| o.exists()) {
                    let _ = fs::remove_file(target);
                    let _ = fs::rename(old, target);
                }
            }
            return Err(e.into());
        }
    }
    Ok(exe)
}

pub fn clean_old() {
    let dir = std::env::current_exe().ok().and_then(|e| e.parent().map(PathBuf::from));
    for entry in dir.and_then(|d| fs::read_dir(d).ok()).into_iter().flatten().flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        if name.ends_with(".old") && FILES.iter().any(|f| name.starts_with(f)) {
            let _ = fs::remove_file(entry.path());
        }
    }
}
