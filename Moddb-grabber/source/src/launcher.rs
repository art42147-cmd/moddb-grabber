use crate::{alert, browser, load, save, Instance};
use std::{path::PathBuf, process::Command, time::{SystemTime, UNIX_EPOCH}};
use tao::{
    dpi::LogicalSize,
    event::{Event, WindowEvent},
    event_loop::{ControlFlow, EventLoopBuilder},
    window::WindowBuilder,
};
use wry::{DragDropEvent, WebViewBuilder};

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
    events.run(move |event, _, flow| {
        *flow = ControlFlow::Wait;
        match event {
            Event::WindowEvent { event: WindowEvent::CloseRequested, .. } => *flow = ControlFlow::Exit,
            Event::UserEvent(body) => {
                let m: serde_json::Value = serde_json::from_str(&body).unwrap_or_default();
                let text = |k: &str| m[k].as_str().unwrap_or("").trim().to_string();
                let found = list.iter().position(|i| i.id == text("id"));
                let mut changed = false;
                match text("cmd").as_str() {
                    "ready" => {
                        let version = serde_json::json!(env!("CARGO_PKG_VERSION"));
                        let _ = view.evaluate_script(&format!("document.getElementById('ver').textContent = 'v' + {version}"));
                        changed = true;
                        if crate::account_login_url().is_some() {
                            let _ = view.evaluate_script("document.getElementById('login').hidden = false");
                        }
                    }
                    "update" => {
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
                        } else if !browser::allowed(&url) {
                            alert("The start page must be an https://www.moddb.com address.");
                        } else {
                            let id = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_millis().to_string();
                            list.push(Instance {
                                id,
                                name: text("name"),
                                folder: folder.take().unwrap(),
                                url,
                                own_folder: m["own"].as_bool().unwrap_or(true),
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
                    let _ = view.evaluate_script(&format!("render({})", serde_json::json!(list)));
                }
            }
            _ => {}
        }
    })
}
