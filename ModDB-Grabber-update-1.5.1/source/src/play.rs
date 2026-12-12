use crate::{data_dir, Instance};
use std::{collections::HashMap, fs, process::Command, time::Instant};

fn file() -> std::path::PathBuf {
    data_dir().join("playtime.json")
}

/// Seconds played per game id, as measured by this app (not used for Steam launches).
pub fn playtime() -> HashMap<String, u64> {
    fs::read(file()).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default()
}

fn encode(args: &str) -> String {
    args.bytes()
        .map(|b| match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => (b as char).to_string(),
            _ => format!("%{b:02X}"),
        })
        .collect()
}

/// Hands the game to Steam, so Steam's own playtime counter runs.
pub fn via_steam(inst: &Instance) -> Result<(), String> {
    if inst.steam_id.is_empty() || !inst.steam_id.bytes().all(|b| b.is_ascii_digit()) {
        return Err("The Steam App ID must be a number.".into());
    }
    let url = format!("steam://rungameid/{}//{}", inst.steam_id, encode(inst.args.trim()));
    Command::new("rundll32").args(["url.dll,FileProtocolHandler", &url]).spawn().map(|_| ()).map_err(|e| e.to_string())
}

/// Runs the game's exe, waits for it to close and adds the time to playtime.json.
pub fn track(inst: &Instance) -> Result<(), String> {
    let exe = inst.exe.as_ref().filter(|p| p.is_file()).ok_or("The game's .exe was not found. Choose it again in Launch settings.")?;
    let mut cmd = Command::new(exe);
    if let Some(dir) = exe.parent() {
        cmd.current_dir(dir);
    }
    #[cfg(windows)]
    std::os::windows::process::CommandExt::raw_arg(&mut cmd, inst.args.trim());
    #[cfg(not(windows))]
    cmd.args(inst.args.split_whitespace());
    let started = Instant::now();
    cmd.spawn().and_then(|mut c| c.wait()).map_err(|e| format!("Couldn't start the game: {e}"))?;
    let mut all = playtime();
    *all.entry(inst.id.clone()).or_insert(0) += started.elapsed().as_secs();
    let _ = fs::create_dir_all(data_dir());
    let tmp = data_dir().join("playtime.tmp");
    fs::write(&tmp, serde_json::to_vec(&all).map_err(|e| e.to_string())?).map_err(|e| e.to_string())?;
    fs::rename(tmp, file()).map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    #[test]
    fn encodes_spaces_and_quotes() {
        assert_eq!(super::encode("-game smod"), "-game%20smod");
        assert_eq!(super::encode("+map \"a&b\""), "%2Bmap%20%22a%26b%22");
    }
}
