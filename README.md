[README.md](https://github.com/user-attachments/files/36267888/README.md)
# ModDB Grabber

A small Windows app, written in Rust, for getting mods from [ModDB](https://www.moddb.com) into the right folder for each game.

You browse ModDB normally inside the app. When you download a mod, it is unzipped straight into that game's mods folder, with the archive removed afterwards.

## Features

- **Multiple games.** Each game has its own mods folder, ModDB start page and browser profile. Open only the one you're playing.
- **Auto unzip.** Handles `.zip`, `.7z` and `.rar`. Anything else is saved as is. Archives that try to write outside the mods folder are rejected.
- **Browser toolbar** with back, forward, reload and a home button, plus download and unzip progress bars.
- **Launch game.** Pick the game's `.exe` and launch options, or give a Steam App ID to start it through Steam (Steam then counts the playtime). Without an App ID, the app times the session itself.
- **Text editor tab.** Point it at a folder (made with Half-Life 2 SMOD in mind) and edit its plain text files. Original encoding, including UTF-16, and line endings are kept, and a `.bak` copy is made on first save.
- **ModDB account plugin (optional).** Put `moddb_account.dll` next to the exe to add a **ModDB account** button. All games then share one browser profile, so you sign in once, on ModDB's own page.
- **Drag-and-drop updates.** Drop an update zip containing `moddb-grabber.exe` onto the Games tab.

## Requirements

Windows 10 or 11 with the [Microsoft Edge WebView2 Runtime](https://developer.microsoft.com/microsoft-edge/webview2/), which is already installed on most systems. This is the Chromium-based engine that shows ModDB.

## Install

Download `ModDB-Grabber-windows.zip` from the Releases page, extract it, and run `moddb-grabber.exe`. The exe is not code-signed, so SmartScreen may warn you.

Settings are stored in `%LOCALAPPDATA%\ModDB Grabber`.

## Build from source

Install Rust (MSVC toolchain) and the Visual Studio C++ Build Tools, then:

```
cargo build --release
cargo build --release --manifest-path plugin/Cargo.toml
cargo test
```

The app is `target/release/moddb-grabber.exe`; the plugin is `plugin/target/release/moddb_account.dll`. A GitHub Actions workflow builds both on every push, and attaches them to a release when you push a tag such as `v1.4.0`.

## How it works

- `src/launcher.rs` and `launcher.html`: the main window. Each game opens in its own process (`--instance <id>`), which gives it a separate profile and window.
- `src/browser.rs`: the ModDB window, built on [wry](https://github.com/tauri-apps/wry), with navigation limited to `moddb.com` and `dbolical.com`.
- `src/extract.rs`: unpacking and install logic.
- `src/editor.rs`: text file detection and encoding-preserving save.
- `src/play.rs`: launching and playtime.
- `src/update.rs`: the drag-and-drop updater. It only replaces `moddb-grabber.exe`, `WebView2Loader.dll` and `moddb_account.dll` from the zip, so only install update files you trust.
- `plugin/`: the account DLL. It exports `mg_plugin_api_version` and `mg_login_url`, and never sees your credentials.

## Status

This was built with an AI assistant and has had limited testing on real Windows machines. Expect rough edges and please open issues. RAR extraction and Steam launching are the least tested parts.

## Notes

You download mods yourself in the ModDB page; the app does not scrape or automate ModDB. This project is not affiliated with ModDB. Please follow their terms of use.

RAR support uses the `unrar` crate, which bundles the official UnRAR source under its own license. Check that it suits how you distribute this.
