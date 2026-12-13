//! Steam Workshop downloads through Valve's SteamCMD, signed in anonymously.
use crate::{data_dir, extract};
use std::{fs, io::Read, path::{Path, PathBuf}, process::{Command, Stdio}, time::{Duration, Instant}};

const STEAMCMD_ZIP: &str = "https://steamcdn-a.akamaihd.net/client/installer/steamcmd.zip";
const DETAILS: &str = "https://api.steampowered.com/ISteamRemoteStorage/GetPublishedFileDetails/v1/";

/// Workshop item ids from pasted links or plain numbers.
pub fn parse_ids(input: &str) -> Result<Vec<String>, String> {
    let mut ids: Vec<String> = Vec::new();
    for token in input.split(|c: char| c.is_whitespace() || c == ',').filter(|t| !t.is_empty()) {
        let id = if token.bytes().all(|b| b.is_ascii_digit()) {
            Some(token.to_string())
        } else {
            url::Url::parse(token).ok().filter(|u| u.host_str().is_some_and(|h| h == "steamcommunity.com" || h.ends_with(".steamcommunity.com")))
                .and_then(|u| u.query_pairs().find(|(k, _)| k == "id").map(|(_, v)| v.into_owned()))
                .filter(|v| !v.is_empty() && v.bytes().all(|b| b.is_ascii_digit()))
        };
        let id = id.ok_or_else(|| format!("Couldn't find a workshop item number in: {token}"))?;
        if !ids.contains(&id) {
            ids.push(id);
        }
    }
    if ids.is_empty() { Err("Paste at least one Steam Workshop link or item number.".into()) } else { Ok(ids) }
}

/// A folder name that is safe on Windows.
pub fn folder_name(title: &str, id: &str) -> String {
    let clean: String = title.chars().map(|c| if "\\/:*?\"<>|".contains(c) || c.is_control() { ' ' } else { c }).collect();
    let clean: String = clean.split_whitespace().collect::<Vec<_>>().join(" ").chars().take(80).collect();
    let clean = clean.trim_matches(|c| c == '.' || c == ' ');
    if clean.is_empty() { id.to_string() } else { format!("{clean} [{id}]") }
}

pub fn parse_details(v: &serde_json::Value) -> Result<(String, String), String> {
    let item = &v["response"]["publishedfiledetails"][0];
    if item["result"].as_u64() != Some(1) {
        return Err("Steam couldn't find that workshop item. It may be private or deleted.".into());
    }
    let app = item["consumer_app_id"].as_u64().filter(|a| *a > 0).ok_or("Steam didn't say which game this item is for.")?;
    Ok((app.to_string(), item["title"].as_str().unwrap_or("").to_string()))
}

fn agent() -> ureq::Agent {
    ureq::AgentBuilder::new().timeout(Duration::from_secs(60)).user_agent("moddb-grabber").build()
}

fn run_hidden(exe: &Path, args: &[&str], limit: Duration) -> Result<String, String> {
    let mut cmd = Command::new(exe);
    cmd.args(args).current_dir(exe.parent().unwrap_or(Path::new("."))).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::null());
    #[cfg(windows)]
    std::os::windows::process::CommandExt::creation_flags(&mut cmd, 0x0800_0000); // no console window
    let mut child = cmd.spawn().map_err(|e| format!("Couldn't start SteamCMD: {e}"))?;
    let mut out = child.stdout.take().ok_or("no output")?;
    let reader = std::thread::spawn(move || {
        let mut bytes = Vec::new();
        let _ = out.read_to_end(&mut bytes);
        String::from_utf8_lossy(&bytes).into_owned()
    });
    let start = Instant::now();
    while child.try_wait().map_err(|e| e.to_string())?.is_none() {
        if start.elapsed() > limit {
            let _ = child.kill();
            return Err("SteamCMD took too long and was stopped.".into());
        }
        std::thread::sleep(Duration::from_millis(300));
    }
    Ok(reader.join().unwrap_or_default())
}

fn steamcmd(report: &mut dyn FnMut(String)) -> Result<PathBuf, String> {
    let dir = data_dir().join("steamcmd");
    let exe = dir.join("steamcmd.exe");
    if exe.exists() {
        return Ok(exe);
    }
    report("Getting SteamCMD from Valve".into());
    fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let mut bytes = Vec::new();
    agent().get(STEAMCMD_ZIP).call().map_err(|e| format!("Couldn't download SteamCMD: {e}"))?
        .into_reader().take(50 << 20).read_to_end(&mut bytes).map_err(|e| e.to_string())?;
    let mut zip = zip::ZipArchive::new(std::io::Cursor::new(bytes)).map_err(|e| e.to_string())?;
    let mut file = zip.by_name("steamcmd.exe").map_err(|_| "Valve's download didn't contain steamcmd.exe.")?;
    std::io::copy(&mut file, &mut fs::File::create(&exe).map_err(|e| e.to_string())?).map_err(|e| e.to_string())?;
    report("Setting up SteamCMD (the first run can take a few minutes)".into());
    if let Err(e) = run_hidden(&exe, &["+quit"], Duration::from_secs(900)) {
        let _ = fs::remove_file(&exe);
        return Err(e);
    }
    Ok(exe)
}

/// Downloads each item and installs it into the game's mods folder.
pub fn run(mods: &Path, own_folder: bool, input: &str, report: &mut dyn FnMut(String)) -> Result<String, String> {
    let ids = parse_ids(input)?;
    let exe = steamcmd(report)?;
    let mut failures = Vec::new();
    for (n, id) in ids.iter().enumerate() {
        let step = format!("({} of {})", n + 1, ids.len());
        let mut one = || -> Result<String, String> {
            report(format!("Looking up item {id} {step}"));
            let answer: serde_json::Value = agent().post(DETAILS)
                .send_form(&[("itemcount", "1"), ("publishedfileids[0]", id)])
                .map_err(|e| format!("Couldn't reach Steam: {e}"))?.into_json().map_err(|e| e.to_string())?;
            let (app, title) = parse_details(&answer)?;
            let shown = if title.is_empty() { id.clone() } else { title.clone() };
            report(format!("Downloading {shown} {step}"));
            let out = run_hidden(&exe, &["+login", "anonymous", "+workshop_download_item", &app, id, "+quit"], Duration::from_secs(1800))?;
            let content = exe.parent().unwrap_or(Path::new(".")).join("steamapps/workshop/content").join(&app).join(id);
            if !out.contains("Success") || !content.is_dir() {
                let why = out.lines().rev().find(|l| l.contains("ERROR") || l.contains("failed")).unwrap_or("no details").trim().to_string();
                return Err(format!("SteamCMD couldn't download it ({why}). Some games only allow downloads from an account that owns them, and this app signs in anonymously."));
            }
            report(format!("Installing {shown} {step}"));
            let name = folder_name(&title, id);
            if own_folder {
                let dest = extract::unused(mods, &name);
                fs::create_dir_all(&dest).map_err(|e| e.to_string())?;
                extract::merge(&content, &dest).map_err(|e| e.to_string())?;
            } else {
                extract::merge(&content, mods).map_err(|e| e.to_string())?;
            }
            let _ = fs::remove_dir_all(&content);
            Ok(shown)
        };
        if let Err(e) = one() {
            failures.push(format!("{id}: {e}"));
        }
    }
    if failures.is_empty() {
        Ok(format!("Installed {} workshop item{}", ids.len(), if ids.len() == 1 { "" } else { "s" }))
    } else {
        Err(failures.join("\n"))
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn reads_links_and_numbers() {
        let ids = super::parse_ids("https://steamcommunity.com/sharedfiles/filedetails/?id=123456&searchtext=x 789, 123456").unwrap();
        assert_eq!(ids, ["123456", "789"]);
        assert!(super::parse_ids("https://evil.example/?id=1").is_err());
        assert!(super::parse_ids("   ").is_err());
    }

    #[test]
    fn makes_safe_folder_names() {
        assert_eq!(super::folder_name("My: Mod?/v2.", "5"), "My Mod v2 [5]");
        assert_eq!(super::folder_name("***", "5"), "5");
    }

    #[test]
    fn reads_item_details() {
        let ok = serde_json::json!({"response": {"publishedfiledetails": [{"result": 1, "consumer_app_id": 4000, "title": "T"}]}});
        assert_eq!(super::parse_details(&ok).unwrap(), ("4000".to_string(), "T".to_string()));
        let missing = serde_json::json!({"response": {"publishedfiledetails": [{"result": 9}]}});
        assert!(super::parse_details(&missing).is_err());
    }
}
