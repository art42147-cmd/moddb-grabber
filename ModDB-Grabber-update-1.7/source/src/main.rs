#![cfg_attr(all(windows, not(test)), windows_subsystem = "windows")]

mod browser;
mod editor;
mod extract;
mod launcher;
mod play;
mod stats;
mod update;
mod workshop;

use serde::{Deserialize, Serialize};
use std::{fs, path::PathBuf};

#[derive(Serialize, Deserialize, Clone)]
pub struct Instance {
    pub id: String,
    pub name: String,
    pub folder: PathBuf,
    pub url: String,
    pub own_folder: bool,
    #[serde(default)]
    pub exe: Option<PathBuf>,
    #[serde(default)]
    pub args: String,
    #[serde(default)]
    pub steam_id: String,
}

pub fn data_dir() -> PathBuf {
    dirs::data_local_dir().unwrap_or_else(|| ".".into()).join("ModDB Grabber")
}

pub fn load() -> Result<Vec<Instance>, String> {
    match fs::read(data_dir().join("instances.json")) {
        Ok(b) => serde_json::from_slice(&b).map_err(|e| format!("instances.json is damaged: {e}")),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Vec::new()),
        Err(e) => Err(e.to_string()),
    }
}

pub fn save(list: &[Instance]) -> Result<(), String> {
    let write = || -> std::io::Result<()> {
        fs::create_dir_all(data_dir())?;
        let tmp = data_dir().join("instances.tmp");
        fs::write(&tmp, serde_json::to_vec_pretty(list)?)?;
        fs::rename(tmp, data_dir().join("instances.json"))
    };
    write().map_err(|e| e.to_string())
}

/// Returns the sign-in page if moddb_account.dll sits next to the exe.
pub fn account_login_url() -> Option<String> {
    let dll = std::env::current_exe().ok()?.parent()?.join("moddb_account.dll");
    if !dll.exists() {
        return None;
    }
    unsafe {
        let lib = libloading::Library::new(dll).ok()?;
        let version: libloading::Symbol<extern "C" fn() -> u32> = lib.get(b"mg_plugin_api_version\0").ok()?;
        if version() != 1 {
            return None;
        }
        let login: libloading::Symbol<extern "C" fn() -> *const std::ffi::c_char> = lib.get(b"mg_login_url\0").ok()?;
        let url = std::ffi::CStr::from_ptr(login()).to_str().ok()?.to_owned();
        browser::supported_start(&url).then_some(url)
    }
}

pub fn alert(text: &str) {
    rfd::MessageDialog::new().set_title("ModDB Grabber").set_description(text).show();
}

fn main() {
    // Without a console a crash is silent, so record it and say where.
    std::panic::set_hook(Box::new(|info| {
        let _ = fs::create_dir_all(data_dir());
        let log = data_dir().join("crash.log");
        let _ = fs::write(&log, info.to_string());
        alert(&format!("ModDB Grabber crashed. Details were saved to {}", log.display()));
    }));
    update::clean_old();
    let args: Vec<String> = std::env::args().collect();
    let result = match args.get(1).map(String::as_str) {
        Some("--instance") => load().and_then(|list| {
            let inst = list.into_iter().find(|i| Some(&i.id) == args.get(2));
            browser::run(inst.ok_or("That instance no longer exists.")?)
        }),
        Some("--play") => load().and_then(|list| {
            let inst = list.into_iter().find(|i| Some(&i.id) == args.get(2)).ok_or("That game no longer exists.")?;
            play::track(&inst)
        }),
        Some("--login") => match account_login_url() {
            Some(url) => browser::run(Instance {
                id: "account".into(),
                name: "ModDB account".into(),
                folder: data_dir().join("account-downloads"),
                url,
                own_folder: true,
                exe: None,
                args: String::new(),
                steam_id: String::new(),
            }),
            None => Err("moddb_account.dll was not found next to the app.".into()),
        },
        _ => launcher::run(),
    };
    if let Err(e) = result {
        alert(&format!("{e}\n\nIf the window never opened, install the Microsoft Edge WebView2 Runtime."));
    }
}
