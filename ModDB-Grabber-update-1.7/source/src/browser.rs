use crate::{data_dir, extract, Instance};
use std::{fs, path::PathBuf, time::{SystemTime, UNIX_EPOCH}};
use tao::{
    dpi::{LogicalPosition, LogicalSize},
    event::{Event, WindowEvent},
    event_loop::{ControlFlow, EventLoopBuilder},
    window::WindowBuilder,
};
use wry::{NewWindowResponse, Rect, WebContext, WebViewBuilder};

const BAR: f64 = 44.0;
const TOOLBAR: &str = r#"<!doctype html><meta charset="utf-8"><style>
body{margin:0;height:44px;display:flex;align-items:center;gap:4px;padding:0 8px;background:#2f3236;overflow:hidden;user-select:none}
button{width:34px;height:32px;border:0;border-radius:16px;background:none;color:#e8e9ea;font:19px "Segoe UI Symbol",sans-serif;cursor:pointer}
button:hover{background:#45494f}
</style>
<button title="Back" onclick="ipc.postMessage('back')">←</button>
<button title="Forward" onclick="ipc.postMessage('forward')">→</button>
<button title="Reload" onclick="ipc.postMessage('reload')">⟳</button>
<button title="Game's start page" onclick="ipc.postMessage('home')">⌂</button>
<progress id="p" max="1" style="flex:1;min-width:60px;margin-left:12px" hidden></progress>
<span id="t" style="color:#e8e9ea;font:13px 'Segoe UI';white-space:nowrap"></span>
<script>function bar(show,value,text){p.hidden=!show;if(value<0)p.removeAttribute('value');else p.value=value;t.textContent=text}</script>"#;

fn area(y: f64, width: f64, height: f64) -> Rect {
    Rect {
        position: LogicalPosition::new(0.0, y).into(),
        size: LogicalSize::new(width, height.max(0.0)).into(),
    }
}

enum Msg {
    Nav(String),
    Installer(PathBuf),
    Progress(i64, i64),
    Unzip(u64),
    Go(String),
    Started(String),
    Downloaded(Option<PathBuf>, bool),
    Installed(String),
}

const MODDB: [&str; 2] = ["moddb.com", "dbolical.com"];
const CODREPO: [&str; 1] = ["callofdutyrepo.com"];
/// File hosts that the Call of Duty Repo links to. Only reachable from a Repo game.
const MIRRORS: [&str; 9] = [
    "onedrive.live.com", "1drv.com", "1drv.ms", "mediafire.com", "mega.nz", "mega.io",
    "drive.google.com", "drive.usercontent.google.com", "docs.google.com",
];

fn host_in(url: &str, hosts: &[&str]) -> bool {
    url::Url::parse(url).ok().is_some_and(|u| {
        let host = u.host_str().unwrap_or("");
        u.scheme() == "https" && hosts.iter().any(|d| host == *d || host.ends_with(&format!(".{d}")))
    })
}

/// Sites a game's start page may point at.
pub fn supported_start(url: &str) -> bool {
    host_in(url, &MODDB) || host_in(url, &CODREPO)
}

/// Whether a game that started at `start` may navigate to `url`.
pub fn allowed_for(start: &str, url: &str) -> bool {
    if url == "about:blank" {
        return true;
    }
    // Downloads made in a page arrive as blob: links that carry the page's own address.
    if let Some(inner) = url.strip_prefix("blob:") {
        return allowed_for(start, inner);
    }
    host_in(url, &MODDB) || (host_in(start, &CODREPO) && (host_in(url, &CODREPO) || host_in(url, &MIRRORS)))
}

pub fn run(inst: Instance) -> Result<(), String> {
    let incoming = inst.folder.join(".incoming");
    fs::create_dir_all(&incoming).map_err(|e| format!("Can't use the mods folder: {e}"))?;

    let events = EventLoopBuilder::<Msg>::with_user_event().build();
    let proxy = events.create_proxy();
    let title = format!("{} - ModDB Grabber", inst.name);
    let window = WindowBuilder::new()
        .with_title(&title)
        .with_inner_size(LogicalSize::new(1200.0, 850.0))
        .build(&events)
        .map_err(|e| e.to_string())?;

    // With the account plugin, every game shares one profile so one sign-in covers all.
    let profile = match crate::account_login_url() {
        Some(_) => "account",
        None => inst.id.as_str(),
    };
    let mut context = WebContext::new(Some(data_dir().join("profiles").join(profile)));
    let (p1, p2, p3) = (proxy.clone(), proxy.clone(), proxy.clone());
    let (start_a, start_b) = (inst.url.clone(), inst.url.clone());
    let size = window.inner_size().to_logical::<f64>(window.scale_factor());
    let nav = proxy.clone();
    let toolbar = WebViewBuilder::new_with_web_context(&mut context)
        .with_html(TOOLBAR)
        .with_bounds(area(0.0, size.width, BAR))
        .with_ipc_handler(move |req| {
            let _ = nav.send_event(Msg::Nav(req.body().clone()));
        })
        .build_as_child(&window)
        .map_err(|e| e.to_string())?;

    let view = WebViewBuilder::new_with_web_context(&mut context)
        .with_bounds(area(BAR, size.width, size.height - BAR))
        .with_url(&inst.url)
        .with_navigation_handler(move |url| allowed_for(&start_a, &url))
        .with_new_window_req_handler(move |url, _| {
            if allowed_for(&start_b, &url) {
                let _ = p1.send_event(Msg::Go(url));
            }
            NewWindowResponse::Deny
        })
        .with_download_started_handler(move |_, path| {
            let name = path.file_name().map(|n| n.to_owned()).unwrap_or_else(|| "mod".into());
            let stamp = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_nanos();
            let stage = incoming.join(stamp.to_string());
            if fs::create_dir_all(&stage).is_err() {
                return false;
            }
            *path = stage.join(&name);
            let _ = p2.send_event(Msg::Started(name.to_string_lossy().into_owned()));
            true
        })
        .with_download_completed_handler(move |_, path, ok| {
            let _ = p3.send_event(Msg::Downloaded(path, ok));
        })
        .build_as_child(&window)
        .map_err(|e| e.to_string())?;

    #[cfg(windows)]
    if let Err(e) = watch_progress(&view, proxy.clone()) {
        crate::alert(&format!("The progress bar is unavailable: {e}"));
    }

    let mut pending = 0usize;
    let mut closing = false;
    events.run(move |event, _, flow| {
        *flow = ControlFlow::Wait;
        let status = |text: &str| {
            window.set_title(&format!("{text} | {title}"));
            let js = format!(
                "(()=>{{let b=document.getElementById('mg-status')||document.body.appendChild(document.createElement('div'));\
                 b.id='mg-status';b.style.cssText='position:fixed;left:16px;bottom:16px;z-index:2147483647;\
                 background:#14202b;color:#fff;padding:12px 16px;border:2px solid #7fd1ae;font:15px sans-serif';\
                 b.textContent={}}})()",
                serde_json::Value::from(text)
            );
            let _ = view.evaluate_script(&js);
        };
        let bar = |show: bool, value: f64, text: &str| {
            let _ = toolbar.evaluate_script(&format!("bar({show},{value},{})", serde_json::Value::from(text)));
        };
        match event {
            Event::UserEvent(Msg::Unzip(percent)) => {
                bar(true, percent as f64 / 100.0, &format!("Unzipping {percent}%"));
            }
            Event::UserEvent(Msg::Progress(got, total)) => {
                let mb = |n: i64| n as f64 / 1_048_576.0;
                if total > 0 {
                    let part = got as f64 / total as f64;
                    bar(true, part, &format!("{:.0}%  ({:.1} of {:.1} MB)", part * 100.0, mb(got), mb(total)));
                } else {
                    bar(true, -1.0, &format!("{:.1} MB downloaded", mb(got)));
                }
            }
            Event::UserEvent(Msg::Nav(action)) => match action.as_str() {
                "back" => {
                    let _ = view.evaluate_script("history.back()");
                }
                "forward" => {
                    let _ = view.evaluate_script("history.forward()");
                }
                "reload" => {
                    let _ = view.evaluate_script("location.reload()");
                }
                "home" => {
                    let _ = view.load_url(&inst.url);
                }
                _ => {}
            },
            Event::WindowEvent { event: WindowEvent::Resized(new), .. } => {
                let s = new.to_logical::<f64>(window.scale_factor());
                let _ = toolbar.set_bounds(area(0.0, s.width, BAR));
                let _ = view.set_bounds(area(BAR, s.width, s.height - BAR));
            }
            Event::UserEvent(Msg::Go(url)) => {
                let _ = view.load_url(&url);
            }
            Event::UserEvent(Msg::Started(name)) => {
                pending += 1;
                bar(true, -1.0, "Starting download");
                status(&format!("Downloading {name}"));
            }
            Event::UserEvent(Msg::Downloaded(path, ok)) => match path {
                Some(path) if ok => {
                    status("Unzipping");
                    bar(true, -1.0, "Unzipping");
                    let (proxy, mods, own) = (proxy.clone(), inst.folder.clone(), inst.own_folder);
                    std::thread::spawn(move || {
                        // A downloaded Windows installer can't be unzipped, so keep it for the user to run.
                        let is_exe = path.extension().is_some_and(|e| e.eq_ignore_ascii_case("exe"));
                        if is_exe && !extract::is_archive(&path) {
                            let msg = match extract::keep_installer(&path, &mods) {
                                Ok(saved) => Msg::Installer(saved),
                                Err(e) => Msg::Installed(format!("Unzip failed: {e}. The download is in {}", path.display())),
                            };
                            let _ = proxy.send_event(msg);
                            return;
                        }
                        let mut last = u64::MAX;
                        let report = proxy.clone();
                        let mut progress = move |done: u64, total: u64| {
                            let percent = (done.saturating_mul(100) / total.max(1)).min(100);
                            if percent != last {
                                last = percent;
                                let _ = report.send_event(Msg::Unzip(percent));
                            }
                        };
                        let text = extract::install(&path, &mods, own, &mut progress).unwrap_or_else(|e| {
                            format!("Unzip failed: {e}. The download is in {}", path.display())
                        });
                        let _ = proxy.send_event(Msg::Installed(text));
                    });
                }
                _ => {
                    pending = pending.saturating_sub(1);
                    status("Download failed. Try again or pick another mirror");
                    bar(false, 0.0, "");
                }
            },
            Event::UserEvent(Msg::Installer(path)) => {
                pending = pending.saturating_sub(1);
                bar(false, 0.0, "");
                let run = rfd::MessageDialog::new()
                    .set_title("Installer downloaded")
                    .set_description(format!("{} is a Windows installer, not a zip, so it can't be unzipped.\n\nInstallers can change your PC. Run it now? Only run files you trust.", path.display()))
                    .set_buttons(rfd::MessageButtons::YesNo)
                    .show() == rfd::MessageDialogResult::Yes;
                if run {
                    let _ = std::process::Command::new("explorer").arg(&path).spawn();
                    status("Started the installer");
                } else {
                    status(&format!("Saved the installer to {}", path.display()));
                }
            }
            Event::UserEvent(Msg::Installed(text)) => {
                pending = pending.saturating_sub(1);
                status(&text);
                if pending == 0 {
                    bar(false, 0.0, "");
                }
                if text.starts_with("Unzip failed") {
                    crate::alert(&text);
                }
            }
            Event::WindowEvent { event: WindowEvent::CloseRequested, .. } => {
                closing = true;
                // Keep running hidden until downloads and unzipping finish.
                window.set_visible(false);
            }
            _ => {}
        }
        if closing && pending == 0 {
            *flow = ControlFlow::Exit;
        }
    })
}

/// wry has no progress callback, so this listens to WebView2's download events directly.
#[cfg(windows)]
fn watch_progress(view: &wry::WebView, proxy: tao::event_loop::EventLoopProxy<Msg>) -> windows_core::Result<()> {
    use webview2_com::{BytesReceivedChangedEventHandler, DownloadStartingEventHandler, Microsoft::Web::WebView2::Win32::ICoreWebView2_4};
    use windows_core::Interface;
    use wry::WebViewExtWindows;

    let handler = DownloadStartingEventHandler::create(Box::new(move |_, args| {
        let Some(args) = args else { return Ok(()) };
        let proxy = proxy.clone();
        let changed = BytesReceivedChangedEventHandler::create(Box::new(move |op, _| {
            if let Some(op) = op {
                let (mut got, mut total) = (0i64, 0i64);
                unsafe {
                    op.BytesReceived(&mut got)?;
                    op.TotalBytesToReceive(&mut total)?;
                }
                let _ = proxy.send_event(Msg::Progress(got, total));
            }
            Ok(())
        }));
        let mut token = Default::default();
        unsafe { args.DownloadOperation()?.add_BytesReceivedChanged(&changed, &mut token) }
    }));
    let mut token = Default::default();
    unsafe {
        let core: ICoreWebView2_4 = view.controller().CoreWebView2()?.cast()?;
        core.add_DownloadStarting(&handler, &mut token)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    const MODDB_START: &str = "https://www.moddb.com/games";
    const REPO_START: &str = "https://callofdutyrepo.com/";

    #[test]
    fn moddb_games_stay_on_moddb() {
        assert!(allowed_for(MODDB_START, "https://www.moddb.com/games"));
        assert!(!allowed_for(MODDB_START, "https://moddb.com.evil.net/"));
        assert!(!allowed_for(MODDB_START, "http://www.moddb.com/"));
        assert!(!allowed_for(MODDB_START, "https://www.mediafire.com/file/x"));
    }

    #[test]
    fn repo_games_can_reach_its_file_hosts() {
        assert!(allowed_for(REPO_START, "https://callofdutyrepo.com/2018/12/20/kabine-der-toten/"));
        assert!(allowed_for(REPO_START, "https://onedrive.live.com/download?cid=1"));
        assert!(allowed_for(REPO_START, "https://download123.mediafire.com/a/file.zip"));
        assert!(allowed_for(REPO_START, "blob:https://mega.nz/1234"));
        assert!(!allowed_for(REPO_START, "blob:https://evil.example/1234"));
        assert!(!allowed_for(REPO_START, "https://mediafire.com.evil.net/"));
        assert!(!allowed_for(REPO_START, "https://ads.example/"));
    }

    #[test]
    fn only_supported_start_pages() {
        assert!(supported_start("https://www.moddb.com/games"));
        assert!(supported_start("https://callofdutyrepo.com/"));
        assert!(!supported_start("https://mega.nz/"));
    }
}
