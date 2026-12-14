use crate::{alert, browser, load, save, Instance};
use std::{path::PathBuf, process::Command, time::{SystemTime, UNIX_EPOCH}};
use tao::{
    dpi::LogicalSize,
    event::{Event, WindowEvent},
    event_loop::{ControlFlow, EventLoopBuilder},
    window::WindowBuilder,
};
use wry::{DragDropEvent, WebViewBuilder};

/// The saved games plus each one's measured playtime, for the page.
fn page_json(list: &[Instance]) -> serde_json::Value {
    let played = crate::play::playtime();
    let mut v = serde_json::json!(list);
    for (item, inst) in v.as_array_mut().into_iter().flatten().zip(list) {
        item["played"] = serde_json::json!(played.get(&inst.id).copied().unwrap_or(0));
    }
    v
}

/// Looks the numbers up off the window thread, so a slow network never freezes the app.
fn start_stats(tx: &tao::event_loop::EventLoopProxy<String>, settings: &mut crate::stats::Settings) {
    let tx = tx.clone();
    let mut copy = crate::stats::Settings { enabled: settings.enabled, id: settings.id.clone(), last_ping_day: settings.last_ping_day };
    std::thread::spawn(move || {
        let (active, downloads) = crate::stats::refresh(&mut copy);
        let msg = serde_json::json!({"cmd": "stats_result", "active": active, "downloads": downloads});
        let _ = tx.send_event(msg.to_string());
    });
}

pub fn run() -> Result<(), String> {
    let mut list = load()?;
    let events = EventLoopBuilder::<String>::with_user_event().build();
    let proxy = events.create_proxy();
    let window = WindowBuilder::new()
        .with_title("ModDB Grabber")
        .with_inner_size(LogicalSize::new(960.0, 620.0))
        .build(&events)
        .map_err(|e| e.to_string())?;
    let drops = proxy.clone();
    let scans = proxy.clone();
    let proxy_for_stats = proxy.clone();
    let mut context = wry::WebContext::new(Some(crate::data_dir().join("launcher")));
    let view = WebViewBuilder::new_with_web_context(&mut context)
        .with_html(include_str!("launcher.html"))
        .with_ipc_handler(move |req| {
            let m: serde_json::Value = serde_json::from_str(req.body()).unwrap_or_default();
            if m["cmd"] != "update" {
                let _ = proxy.send_event(req.body().clone());
            }
        })
        .with_drag_drop_handler(move |event| {
            if let DragDropEvent::Drop { paths, .. } = event {
                if let Some(path) = paths.first() {
                    let msg = serde_json::json!({"cmd": "update", "path": path.to_string_lossy()});
                    let _ = drops.send_event(msg.to_string());
                }
            }
            true
        })
        .build(&window)
        .map_err(|e| e.to_string())?;

    let mut folder: Option<PathBuf> = None;
    let saved = crate::data_dir().join("editor.txt");
    let mut root: Option<PathBuf> = std::fs::read_to_string(&saved).ok().map(PathBuf::from).filter(|p| p.is_dir());
    let mut files: Vec<String> = Vec::new();
    let mut dirty = false;
    let mut exe_pick: Option<PathBuf> = None;
    let mut ws_busy = false;
    let ws_tx = proxy_for_stats.clone();
    let mut settings = crate::stats::load();
    let stats_tx = proxy_for_stats;
    let discard = || {
        rfd::MessageDialog::new()
            .set_title("Unsaved changes")
            .set_description("Discard your unsaved text file changes?")
            .set_buttons(rfd::MessageButtons::YesNo)
            .show() == rfd::MessageDialogResult::Yes
    };
    events.run(move |event, _, flow| {
        *flow = ControlFlow::Wait;
        match event {
            Event::WindowEvent { event: WindowEvent::CloseRequested, .. } => {
                if !dirty || discard() {
                    *flow = ControlFlow::Exit;
                }
            }
            Event::WindowEvent { event: WindowEvent::Focused(true), .. } => {
                // Coming back from a game: show the new playtime.
                let _ = view.evaluate_script(&format!("render({})", page_json(&list)));
            }
            Event::UserEvent(body) => {
                let m: serde_json::Value = serde_json::from_str(&body).unwrap_or_default();
                let text = |k: &str| m[k].as_str().unwrap_or("").trim().to_string();
                let found = list.iter().position(|i| i.id == text("id"));
                let mut changed = false;
                match text("cmd").as_str() {
                    "ready" => {
                        if crate::stats::configured() {
                            if settings.enabled.is_none() {
                                settings.enabled = Some(rfd::MessageDialog::new()
                                    .set_title("Community stats")
                                    .set_description(if !crate::stats::has_server() {
                                        "Show how many times ModDB Grabber has been downloaded?\n\nIf you say yes, the app asks GitHub for the public download count when it starts. Nothing about you, your games or your files is sent. You can switch this off any time at the bottom of the window."
                                    } else { "Show how many people use ModDB Grabber, and help count them?\n\nIf you say yes, once a day the app sends a random anonymous ID and its version number to a counter. It never sends your games, folders, files or ModDB account. You can switch this off any time at the bottom of the window." })
                                    .set_buttons(rfd::MessageButtons::YesNo)
                                    .show() == rfd::MessageDialogResult::Yes);
                                crate::stats::save(&settings);
                            }
                            let _ = view.evaluate_script(&format!("statsState({})", settings.enabled == Some(true)));
                            if settings.enabled == Some(true) {
                                start_stats(&stats_tx, &mut settings);
                            }
                        }
                        let version = serde_json::json!(env!("CARGO_PKG_VERSION"));
                        let _ = view.evaluate_script(&format!("document.getElementById('ver').textContent = 'v' + {version}"));
                        changed = true;
                        if crate::account_login_url().is_some() {
                            let _ = view.evaluate_script("document.getElementById('login').hidden = false");
                        }
                    }
                    cmd @ ("ed_list" | "ed_pick") => {
                        if cmd == "ed_pick" {
                            let Some(f) = rfd::FileDialog::new().set_title("Choose the smod folder").pick_folder() else { return };
                            let _ = std::fs::create_dir_all(crate::data_dir());
                            let _ = std::fs::write(&saved, f.to_string_lossy().as_bytes());
                            root = Some(f);
                            dirty = false;
                        }
                        if let Some(r) = root.clone() {
                            // Scan in the background so a big game folder can't freeze the window.
                            let (done, fresh) = (scans.clone(), cmd == "ed_pick");
                            let _ = view.evaluate_script("scanning()");
                            std::thread::spawn(move || {
                                let found = crate::editor::list(&r);
                                let msg = serde_json::json!({"cmd": "ed_scanned", "root": r.to_string_lossy(), "files": found, "fresh": fresh});
                                let _ = done.send_event(msg.to_string());
                            });
                        }
                    }
                    "ed_scanned" => {
                        // Ignore a scan of a folder that is no longer selected.
                        if root.as_ref().is_some_and(|r| r.to_string_lossy() == m["root"].as_str().unwrap_or("")) {
                            files = serde_json::from_value(m["files"].clone()).unwrap_or_default();
                            let js = serde_json::json!([m["root"], files]);
                            let _ = view.evaluate_script(&format!("listed(...{js}, {})", m["fresh"] == true));
                        }
                    }
                    "ed_dirty" => dirty = m["dirty"].as_bool().unwrap_or(false),
                    cmd @ ("ed_open" | "ed_save") => {
                        // Only files that the scan listed can be read or written.
                        let name = m["file"].as_str().unwrap_or("").to_string();
                        let Some(r) = root.as_ref().filter(|_| files.contains(&name)) else { return };
                        let path = r.join(&name);
                        if cmd == "ed_open" {
                            match crate::editor::open(&path) {
                                Ok(body) => {
                                    dirty = false;
                                    let _ = view.evaluate_script(&format!("opened(...{})", serde_json::json!([name, body])));
                                }
                                Err(e) => alert(&e),
                            }
                        } else {
                            // Not text(): that trims whitespace the file should keep.
                            match crate::editor::save(&path, m["body"].as_str().unwrap_or("")) {
                                Ok(()) => {
                                    dirty = false;
                                    let _ = view.evaluate_script("saved()");
                                }
                                Err(e) => alert(&format!("Couldn't save: {e}")),
                            }
                        }
                    }
                    "update" => {
                        if dirty && !discard() {
                            return;
                        }
                        let path = PathBuf::from(text("path"));
                        let sure = rfd::MessageDialog::new()
                            .set_title("Install update?")
                            .set_description(format!("Install {}? Only install update files you trust. Close any mod windows first.", path.display()))
                            .set_buttons(rfd::MessageButtons::YesNo)
                            .show();
                        if sure == rfd::MessageDialogResult::Yes {
                            match crate::update::apply(&path).and_then(|exe| Ok(Command::new(exe).spawn()?)) {
                                Ok(_) => *flow = ControlFlow::Exit,
                                Err(e) => alert(&format!("Update failed: {e}")),
                            }
                        }
                    }
                    "login" => {
                        let started = std::env::current_exe().and_then(|exe| Command::new(exe).arg("--login").spawn());
                        if let Err(e) = started {
                            alert(&e.to_string());
                        }
                    }
                    "browse" => {
                        if let Some(f) = rfd::FileDialog::new().set_title("Choose the mods folder").pick_folder() {
                            let js = serde_json::json!(f.to_string_lossy());
                            let _ = view.evaluate_script(&format!("picked({js})"));
                            folder = Some(f);
                        }
                    }
                    "add" => {
                        let url = text("url");
                        if text("name").is_empty() || folder.is_none() {
                            alert("Enter a game name and choose a mods folder.");
                        } else if !browser::supported_start(&url) {
                            alert("The start page must be an https:// address on moddb.com or callofdutyrepo.com.");
                        } else {
                            let id = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_millis().to_string();
                            list.push(Instance {
                                id,
                                name: text("name"),
                                folder: folder.take().unwrap(),
                                url,
                                own_folder: m["own"].as_bool().unwrap_or(true),
                                exe: None,
                                args: String::new(),
                                steam_id: String::new(),
                            });
                            changed = true;
                            let _ = view.evaluate_script("added()");
                        }
                    }
                    "remove" => {
                        if let Some(i) = found {
                            list.remove(i);
                            changed = true;
                        }
                    }
                    "ws_download" => {
                        if let (Some(i), false) = (found, ws_busy) {
                            ws_busy = true;
                            let (mods, own, input, tx) = (list[i].folder.clone(), list[i].own_folder, text("input"), ws_tx.clone());
                            std::thread::spawn(move || {
                                let say = |text: String, done: bool, ok: bool| {
                                    let _ = tx.send_event(serde_json::json!({"cmd": "ws_status", "text": text, "done": done, "ok": ok}).to_string());
                                };
                                let result = crate::workshop::run(&mods, own, &input, &mut |t| say(t, false, true));
                                match result {
                                    Ok(t) => say(t, true, true),
                                    Err(t) => say(t, true, false),
                                }
                            });
                        }
                    }
                    "ws_status" => {
                        if m["done"] == true {
                            ws_busy = false;
                        }
                        let js = format!("workshopStatus({}, {}, {})", serde_json::json!(m["text"]), m["done"] == true, m["ok"] == true);
                        let _ = view.evaluate_script(&js);
                    }
                    "stats_toggle" => {
                        let on = settings.enabled != Some(true);
                        settings.enabled = Some(on);
                        crate::stats::save(&settings);
                        let _ = view.evaluate_script(&format!("statsState({on})"));
                        if on {
                            start_stats(&stats_tx, &mut settings);
                        }
                    }
                    "stats_result" => {
                        let n = |k: &str| m[k].as_u64().map_or("null".to_string(), |v| v.to_string());
                        let _ = view.evaluate_script(&format!("showStats({}, {})", n("active"), n("downloads")));
                    }
                    "cfg_open" => exe_pick = None,
                    "pick_exe" => {
                        if let Some(f) = rfd::FileDialog::new().set_title("Choose the game's .exe").add_filter("Program", &["exe"]).pick_file() {
                            let _ = view.evaluate_script(&format!("pickedExe({})", serde_json::json!(f.to_string_lossy())));
                            exe_pick = Some(f);
                        }
                    }
                    "cfg_save" => {
                        let steam = text("steam");
                        if let Some(i) = found {
                            if !steam.bytes().all(|b| b.is_ascii_digit()) {
                                alert("The Steam App ID must be a number, for example 220 for Half-Life 2.");
                            } else {
                                list[i].args = text("args");
                                list[i].steam_id = steam;
                                if exe_pick.is_some() {
                                    list[i].exe = exe_pick.take();
                                }
                                changed = true;
                                let _ = view.evaluate_script("cfgSaved()");
                            }
                        }
                    }
                    "launch" => {
                        if let Some(i) = found {
                            let inst = &list[i];
                            let result = if !inst.steam_id.is_empty() {
                                crate::play::via_steam(inst)
                            } else if inst.exe.as_ref().is_some_and(|p| p.is_file()) {
                                std::env::current_exe()
                                    .and_then(|exe| Command::new(exe).args(["--play", &inst.id]).spawn())
                                    .map(|_| ())
                                    .map_err(|e| e.to_string())
                            } else {
                                Err("Set the game's .exe or Steam App ID in Launch settings first.".into())
                            };
                            if let Err(e) = result {
                                alert(&e);
                            }
                        }
                    }
                    "play" => {
                        if found.is_some() {
                            let started = std::env::current_exe()
                                .and_then(|exe| Command::new(exe).args(["--instance", &text("id")]).spawn());
                            if let Err(e) = started {
                                alert(&e.to_string());
                            }
                        }
                    }
                    "folder" => {
                        if let Some(i) = found {
                            let _ = Command::new("explorer").arg(&list[i].folder).spawn();
                        }
                    }
                    _ => {}
                }
                if changed {
                    if let Err(e) = save(&list) {
                        alert(&format!("Couldn't save: {e}"));
                    }
                    let _ = view.evaluate_script(&format!("render({})", page_json(&list)));
                }
            }
            _ => {}
        }
    })
}
