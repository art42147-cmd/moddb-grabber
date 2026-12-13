use std::{fs, io::{self, Read}, path::Path};

const LIMIT: u64 = 1024 * 1024;
/// Game asset types that are never worth opening to check.
const BINARY: [&str; 22] = ["vtf", "mdl", "vvd", "vtx", "phy", "wav", "mp3", "ogg", "bsp", "vpk", "dll", "exe", "so",
    "dx80", "ani", "ain", "nav", "tga", "jpg", "png", "zip", "ttf"];

#[derive(Clone, Copy)]
enum Enc { Utf8, Utf8Bom, Utf16Le, Latin1 }

fn decode(b: &[u8]) -> Option<(String, Enc)> {
    if let Some(rest) = b.strip_prefix(&[0xFF, 0xFE]) {
        let units: Vec<u16> = rest.chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect();
        return (rest.len() % 2 == 0).then(|| String::from_utf16(&units).ok()).flatten().map(|s| (s, Enc::Utf16Le));
    }
    if b.iter().any(|&c| c < 32 && !matches!(c, b'\t' | b'\n' | b'\r' | 12)) {
        return None;
    }
    let (body, enc) = match b.strip_prefix(&[0xEF, 0xBB, 0xBF]) {
        Some(rest) => (rest, Enc::Utf8Bom),
        None => (b, Enc::Utf8),
    };
    Some(match std::str::from_utf8(body) {
        Ok(s) => (s.to_owned(), enc),
        // Old Windows text: map each byte to one character so it round-trips exactly.
        Err(_) => (b.iter().map(|&c| c as char).collect(), Enc::Latin1),
    })
}

fn encode(s: &str, enc: Enc) -> Result<Vec<u8>, String> {
    Ok(match enc {
        Enc::Utf8 => s.as_bytes().to_vec(),
        Enc::Utf8Bom => [&[0xEF, 0xBB, 0xBF], s.as_bytes()].concat(),
        Enc::Utf16Le => [0xFF, 0xFE].into_iter().chain(s.encode_utf16().flat_map(u16::to_le_bytes)).collect(),
        Enc::Latin1 => s.chars().map(|c| u8::try_from(c as u32)
            .map_err(|_| format!("This file's old encoding can't hold the character {c}"))).collect::<Result<_, _>>()?,
    })
}

/// Relative paths of every editable text file under the folder.
pub fn list(root: &Path) -> Vec<String> {
    let mut found = Vec::new();
    let mut dirs = vec![root.to_path_buf()];
    while let Some(dir) = dirs.pop() {
        for e in fs::read_dir(dir).into_iter().flatten().flatten() {
            let Ok(kind) = e.file_type() else { continue };
            let path = e.path();
            if kind.is_dir() {
                dirs.push(path);
            } else if kind.is_file() && path.extension().map_or(true, |x| {
                let x = x.to_string_lossy().to_lowercase();
                x != "bak" && !BINARY.contains(&x.as_str())
            })
                && e.metadata().is_ok_and(|m| m.len() <= LIMIT)
            {
                let mut head = Vec::new();
                let ok = fs::File::open(&path).and_then(|f| f.take(4096).read_to_end(&mut head)).is_ok();
                let utf16 = head.starts_with(&[0xFF, 0xFE]);
                if ok && (utf16 || !head.iter().any(|&c| c < 32 && !matches!(c, b'\t' | b'\n' | b'\r' | 12))) {
                    if let Ok(rel) = path.strip_prefix(root) {
                        found.push(rel.to_string_lossy().into_owned());
                    }
                }
            }
        }
    }
    found.sort_by_key(|s| s.to_lowercase());
    found
}

pub fn open(path: &Path) -> Result<String, String> {
    let bytes = fs::read(path).map_err(|e| e.to_string())?;
    decode(&bytes).map(|d| d.0).ok_or_else(|| "That file isn't plain text.".into())
}

/// Saves in the file's original encoding and line endings. The first save keeps a .bak copy.
pub fn save(path: &Path, text: &str) -> Result<(), String> {
    let io = |e: io::Error| e.to_string();
    let old = fs::read(path).map_err(io)?;
    let (before, enc) = decode(&old).ok_or("That file isn't plain text.")?;
    let text = if before.contains("\r\n") { text.replace('\n', "\r\n") } else { text.to_owned() };
    let bytes = encode(&text, enc)?;
    let mut backup = path.as_os_str().to_owned();
    backup.push(".bak");
    if !Path::new(&backup).exists() {
        fs::write(&backup, &old).map_err(io)?;
    }
    fs::write(path, bytes).map_err(io)
}
