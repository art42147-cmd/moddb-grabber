//! Optional community stats. Does nothing unless the user opted in.
//!
//! Sent when enabled, at most once per day: a random anonymous install id and the app version.
//! Nothing else: no game names, folders, files or account details.
use serde::{Deserialize, Serialize};
use std::{collections::hash_map::RandomState, fs, hash::{BuildHasher, Hasher}, time::{Duration, SystemTime, UNIX_EPOCH}};

/// Set these two after publishing: your "owner/name" GitHub repo and your Worker's address.
/// With no repo the whole feature stays hidden. With a repo but no server, only the public
/// GitHub download count is shown and nothing is sent about the user.
pub const GITHUB_REPO: &str = "art42147-cmd/moddb-grabber";
pub const SERVER_URL: &str = "";

pub fn configured() -> bool {
    !GITHUB_REPO.is_empty()
}

pub fn has_server() -> bool {
    !SERVER_URL.is_empty()
}

#[derive(Serialize, Deserialize, Default)]
pub struct Settings {
    pub enabled: Option<bool>,
    pub id: String,
    pub last_ping_day: u64,
}

fn path() -> std::path::PathBuf {
    crate::data_dir().join("settings.json")
}

pub fn load() -> Settings {
    fs::read(path()).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default()
}

pub fn save(s: &Settings) {
    let _ = fs::create_dir_all(crate::data_dir());
    if let Ok(bytes) = serde_json::to_vec_pretty(s) {
        let _ = fs::write(path(), bytes);
    }
}

/// 128 random bits from the OS-seeded hasher, as hex. It identifies nothing about the person.
pub fn new_id() -> String {
    (0..2).map(|_| format!("{:016x}", RandomState::new().build_hasher().finish())).collect()
}

fn today() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs() / 86_400)
}

/// Returns (active users, total downloads); either is None if its lookup failed.
pub fn refresh(settings: &mut Settings) -> (Option<u64>, Option<u64>) {
    let agent = ureq::AgentBuilder::new().timeout(Duration::from_secs(10)).user_agent("moddb-grabber").build();
    let base = SERVER_URL.trim_end_matches('/');
    if settings.id.is_empty() {
        settings.id = new_id();
    }
    if has_server() && settings.last_ping_day != today() {
        let body = serde_json::json!({"id": settings.id, "v": env!("CARGO_PKG_VERSION")});
        if agent.post(&format!("{base}/ping")).send_json(body).is_ok() {
            settings.last_ping_day = today();
        }
    }
    save(settings);
    let active = if !has_server() { None } else { agent.get(&format!("{base}/stats")).call().ok()
        .and_then(|r| r.into_json::<serde_json::Value>().ok())
        .and_then(|v| v["active"].as_u64()) };
    let downloads = agent.get(&format!("https://api.github.com/repos/{GITHUB_REPO}/releases")).call().ok()
        .and_then(|r| r.into_json::<serde_json::Value>().ok())
        .map(|v| count_downloads(&v));
    (active, downloads)
}

pub fn count_downloads(releases: &serde_json::Value) -> u64 {
    releases.as_array().into_iter().flatten()
        .flat_map(|r| r["assets"].as_array().into_iter().flatten())
        .filter_map(|a| a["download_count"].as_u64())
        .sum()
}

#[cfg(test)]
mod tests {
    #[test]
    fn ids_are_random_hex() {
        let (a, b) = (super::new_id(), super::new_id());
        assert_eq!(a.len(), 32);
        assert!(a.bytes().all(|c| c.is_ascii_hexdigit()));
        assert_ne!(a, b);
    }

    #[test]
    fn sums_release_downloads() {
        let v = serde_json::json!([{"assets": [{"download_count": 3}, {"download_count": 4}]}, {"assets": []}]);
        assert_eq!(super::count_downloads(&v), 7);
    }
}
