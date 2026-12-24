//! Cheevio companion: a small Windows app that lives in the tray and shows the achievements you have left
//! in the game you are running. This file is the desktop side: windows, tray, hotkey, toasts, and the
//! threads that watch Steam and ask the helper. What it all means is core.rs's; Steam's files are steam.rs's.
//!
//! One engine thread owns the Core and takes one message at a time. Everything else only sends it messages,
//! so nothing ever waits for it (the main thread least of all: the windows need it free).
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod core;
mod helper;
mod steam;
mod stream;
#[cfg(test)]
mod tests;

use crate::core::{Answer, AskError, Core, Def, Host, Job, Settings};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::mpsc::{channel, Receiver, Sender};
use std::time::{Duration, Instant};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::{AppHandle, Emitter, LogicalPosition, LogicalSize, Manager, WebviewUrl, WebviewWindow, WebviewWindowBuilder, WindowEvent};
use tauri_plugin_global_shortcut::{GlobalShortcutExt, ShortcutState};

const SITE: &str = "https://cheevio.sylent.eu/";
const ID: &str = "eu.sylent.cheevio";
const REPO: &str = "sylentxd/companion"; // where new versions are released
const LOOK_EVERY: Duration = Duration::from_secs(5 * 60); // gentle: the helper's Steam allowance is shared
const PROGRAMS_EVERY: u64 = 5;    // seconds between looks at which game runs
const GAMES_EVERY: u64 = 120;     // seconds between readings of the installed games
const KEPT_HIDDEN: Duration = Duration::from_secs(60); // a hidden window is ready at once this long, then its memory is freed

enum Msg {
    Tick, Game(Option<steam::Game>), Local,
    Answer(u64, Result<Answer, AskError>), Defs(u32, Vec<Def>), Challenge(String, Value), Art(u32, String),
    SignedIn(String, String), Synced(Option<Value>), Signing, Friends(u32, Value), Marks(u32, Value), Update(Value),
    Page { window: String, action: String, value: Value },
    Toggle, Show, Menu, Moved, Hide(&'static str), Quit,
}

type Bus = Sender<Msg>;

static LOG: std::sync::OnceLock<PathBuf> = std::sync::OnceLock::new();
/// A line in cheevio.log (in the data folder): what went wrong, for helping someone with it. Over 512 KB it starts
/// anew (the one before kept as cheevio.old.log).
pub fn log(what: &str) {
    use std::io::Write;
    eprintln!("{what}");
    let Some(file) = LOG.get() else { return };
    if std::fs::metadata(file).is_ok_and(|m| m.len() > 512 * 1024) { let _ = std::fs::rename(file, file.with_extension("old.log")); }
    if let Ok(mut out) = std::fs::OpenOptions::new().create(true).append(true).open(file) {
        let _ = writeln!(out, "{} v{} {what}", chrono::Local::now().format("%Y-%m-%d %H:%M:%S"), env!("CARGO_PKG_VERSION"));
    }
}

// --- The windows ------------------------------------------------------------------------------------

/// A window's size: (width, height, least height).
fn companion_size(settings: &Settings) -> (f64, f64, f64) {
    let (w, h) = match settings.size() { "small" => (300.0, 440.0), "large" => (400.0, 640.0), _ => (340.0, 520.0) };
    if settings.flag("miniMode") { (w, 74.0, 64.0) } else { (w, h, 200.0) }
}

/// A screen's usable part, as Windows scales it: x, y, width, height.
fn work_area(monitor: &tauri::Monitor) -> [f64; 4] {
    let (area, scale) = (monitor.work_area(), monitor.scale_factor());
    [area.position.x as f64 / scale, area.position.y as f64 / scale, area.size.width as f64 / scale, area.size.height as f64 / scale]
}
/// The screen the settings name ("" or one not there: the main one).
fn screen_named(app: &AppHandle, name: &str) -> Option<tauri::Monitor> {
    let named = (!name.is_empty()).then(|| app.available_monitors().ok()?.into_iter().find(|m| m.name().is_some_and(|n| n == name))).flatten();
    named.or_else(|| app.primary_monitor().ok().flatten())
}
/// Where the companion goes on a screen it isn't on yet: the top right corner.
fn corner(monitor: &tauri::Monitor, (w, _): (f64, f64)) -> (f64, f64) {
    let [x, y, sw, _] = work_area(monitor);
    (x + sw - w - 16.0, y + 16.0)
}
fn keep_inside([x, y, w, h]: [f64; 4], at: (f64, f64), size: (f64, f64)) -> (f64, f64) {
    (at.0.min(x + w - size.0).max(x), at.1.min(y + h - size.1).max(y))
}

/// On screen without taking the keyboard from the game (that can minimize a full-screen one), or off it.
fn put_on_screen(window: &WebviewWindow, on: bool) {
    use windows_sys::Win32::UI::WindowsAndMessaging::*;
    let Ok(hwnd) = window.hwnd() else { return };
    // SAFETY: a live window's handle; both calls only change how it's shown.
    unsafe {
        ShowWindow(hwnd.0 as _, if on { SW_SHOWNOACTIVATE } else { SW_HIDE });
        if on { SetWindowPos(hwnd.0 as _, HWND_TOPMOST, 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE); }
    }
}

struct Desk {
    app: AppHandle,
    bus: Bus,
    hidden_at: HashMap<&'static str, Instant>, // windows that are hidden, and since when
    wanted: bool,                 // the companion is to be shown (once its page is ready)
    ready: bool,                  // its page is
    moved_at: Option<Instant>,
    pop: Option<Value>,           // what the popup is to show, once its page is ready
    badge: Option<u64>,           // the number on the tray icon
    pop_place: ([f64; 4], String), // the popup's screen (its work area) and where on it
    signing: Signing,             // a sign-in under way (start_sign_in)
    stream: Option<stream::Stream>, // stream mode's card for OBS, while it's on
    stream_state: stream::State,  // what it shows
}

/// Signing in to a Cheevio account: the code the site is to show (None: not under way), or what went wrong.
type Signing = std::sync::Arc<std::sync::Mutex<(Option<String>, String)>>;

/// Sign in: the helper gives a code, the site (opened at it) asks the player to allow this app, and the app
/// asks every few seconds whether it was (worker/accounts.js: app-start, app-allow, app-poll).
fn start_sign_in(signing: Signing, bus: Bus) {
    std::thread::spawn(move || {
        let set = |code: Option<String>, error: &str| { if let Ok(mut state) = signing.lock() { *state = (code, error.to_string()); } let _ = bus.send(Msg::Signing); };
        let start = match helper::account("app-start", &json!({}), None) {
            Ok((200, start)) => start,
            Ok((_, answer)) => return set(None, answer["error"].as_str().unwrap_or("Cheevio couldn't start a sign-in. Try again in a minute.")),
            Err(_) => return set(None, "Couldn't reach Cheevio. Check your connection."),
        };
        let (Some(code), Some(secret)) = (start["code"].as_str(), start["secret"].as_str()) else { return set(None, "Cheevio couldn't start a sign-in.") };
        set(Some(code.to_string()), "");
        open_link(&format!("{SITE}?link={code}"));
        let until = Instant::now() + Duration::from_secs(10 * 60);
        let ours = || signing.lock().is_ok_and(|state| state.0.as_deref() == Some(code));
        while Instant::now() < until && ours() {
            std::thread::sleep(Duration::from_secs(3));
            match helper::account("app-poll", &json!({ "code": code, "secret": secret }), None) {
                Ok((200, answer)) if answer["session"].is_string() => {
                    let _ = bus.send(Msg::SignedIn(answer["session"].as_str().unwrap_or("").into(), answer["name"].as_str().unwrap_or("").into()));
                    break;
                }
                Ok((404, _)) => break,
                _ => {}
            }
        }
        if ours() { set(None, ""); }
    });
}

impl Desk {
    fn window(&self, label: &str) -> Option<WebviewWindow> { self.app.get_webview_window(label) }

    fn build(&self, label: &'static str, title: &str, size: (f64, f64), at: (f64, f64)) -> Option<WebviewWindow> {
        let mut builder = WebviewWindowBuilder::new(&self.app, label, WebviewUrl::App(format!("{label}.html").into()))
            .title(title).inner_size(size.0, size.1).position(at.0, at.1).decorations(false).transparent(true).shadow(false)
            .always_on_top(true).resizable(false).maximizable(false).visible(false).focused(false).skip_taskbar(matches!(label, "menu" | "unlock"));
        if let Some(dir) = std::env::var_os("CHEEVIO_USERDATA") { builder = builder.data_directory(PathBuf::from(dir).join("webview")); }
        let window = builder.build().map_err(|error| log(&format!("window {label}: {error}"))).ok()?;
        let bus = self.bus.clone();
        window.on_window_event(move |event| match event {
            WindowEvent::CloseRequested { api, .. } => { api.prevent_close(); let _ = bus.send(Msg::Hide(label)); }
            WindowEvent::Focused(false) if label == "menu" => { let _ = bus.send(Msg::Hide(label)); }
            WindowEvent::Moved(_) if label == "companion" => { let _ = bus.send(Msg::Moved); }
            _ => {}
        });
        Some(window)
    }

    fn shown(&self) -> bool { self.wanted }

    /// Stream mode on or off, as the settings say.
    fn follow_stream(&mut self, settings: &Settings) {
        if !settings.flag("streamMode") { self.stream = None; return; }
        if self.stream.is_some() { return; }
        let app = self.app.clone();
        let files = move |name: &str| app.asset_resolver().get(name.to_string()).map(|file| (file.bytes, file.mime_type));
        match stream::Stream::start(stream::PORT, self.stream_state.clone(), files) {
            Ok(stream) => self.stream = Some(stream),
            Err(error) => log(&format!("stream mode: {error}")),
        }
    }

    /// Where the popup goes, at this size.
    fn pop_spot(&self, (pw, ph): (f64, f64)) -> (f64, f64) {
        let ([x, y, w, h], at) = (&self.pop_place.0, self.pop_place.1.as_str());
        match at {
            "topRight" => (x + w - pw, *y),
            "bottomRight" => (x + w - pw, y + h - ph),
            _ => (x + (w - pw) / 2.0, *y),
        }
    }

    /// Show the companion (made first when there is none; it then appears once its page is drawn).
    fn reveal(&mut self, settings: &Settings) {
        self.wanted = true;
        self.hidden_at.remove("companion");
        if let Some(window) = self.window("companion") {
            if self.ready { let _ = window.emit("reveal", ()); put_on_screen(&window, true); }
            return;
        }
        self.ready = false;
        let (w, h, _) = companion_size(settings);
        let screens = self.app.available_monitors().unwrap_or_default();
        let target = screen_named(&self.app, settings.screen());
        let at = match (settings.pos(), &target) {
            // Where it was left, if that's on the chosen screen; else that screen's corner.
            (Some(pos), Some(target)) => {
                let on = screens.iter().find(|m| { let [x, y, sw, sh] = work_area(m); pos.0 + w / 2.0 >= x && pos.0 + w / 2.0 < x + sw && pos.1 >= y - 1.0 && pos.1 < y + sh });
                if on.is_some_and(|m| m.name() == target.name()) { keep_inside(work_area(target), pos, (w, h)) } else { corner(target, (w, h)) }
            }
            (None, Some(target)) => corner(target, (w, h)),
            (pos, None) => pos.unwrap_or((16.0, 16.0)),
        };
        if let Some(window) = self.build("companion", TITLE, (w, h), at) {
            let _ = window.set_ignore_cursor_events(settings.flag("clickThrough"));
        }
    }

    fn hide(&mut self, label: &'static str) {
        if label == "companion" { self.wanted = false; }
        if let Some(window) = self.window(label) {
            if matches!(label, "settings" | "unlock") { let _ = window.destroy(); return; }
            put_on_screen(&window, false);
            self.hidden_at.insert(label, Instant::now());
        }
    }

    fn open_settings(&mut self) {
        if let Some(window) = self.window("settings") { let _ = window.set_focus(); return; }
        let on = self.window("companion").and_then(|w| w.current_monitor().ok().flatten()).or(self.app.primary_monitor().ok().flatten());
        let [x, y, w, h] = on.as_ref().map_or([0.0, 0.0, 1280.0, 720.0], work_area);
        let size = (380.0, 900.0_f64.min(h));
        self.build("settings", "Cheevio Companion settings", size, (x + (w - size.0) / 2.0, y + (h - size.1) / 2.0));
    }

    /// The tray menu, at the cursor (which is on the icon): toward the middle of the screen, and upward if there's room.
    fn open_menu(&mut self) {
        const SIZE: (f64, f64) = (280.0, 200.0);
        let Ok(cursor) = self.app.cursor_position() else { return };
        let Some(monitor) = self.app.monitor_from_point(cursor.x, cursor.y).ok().flatten() else { return };
        let (scale, area) = (monitor.scale_factor(), work_area(&monitor));
        let (x, y) = (cursor.x / scale, cursor.y / scale);
        let left = if x < area[0] + area[2] / 2.0 { x } else { x - SIZE.0 };
        let top = if y - SIZE.1 - 4.0 < area[1] { y + 24.0 } else { y - SIZE.1 - 4.0 };
        let at = keep_inside(area, (left, top), SIZE);
        self.hidden_at.remove("menu");
        match self.window("menu") {
            Some(window) => { let _ = window.set_position(LogicalPosition::new(at.0, at.1)); put_on_screen(&window, true); let _ = window.set_focus(); }
            None => { self.build("menu", "Cheevio Companion menu", SIZE, at); }
        }
    }

    /// A window hidden for a while is taken down, which frees its memory.
    fn tidy(&mut self) {
        let old: Vec<&'static str> = self.hidden_at.iter().filter(|(_, at)| at.elapsed() > KEPT_HIDDEN).map(|(label, _)| *label).collect();
        for label in old {
            self.hidden_at.remove(label);
            if label == "companion" { self.ready = false; }
            if let Some(window) = self.window(label) { let _ = window.destroy(); }
        }
    }
}

const TITLE: &str = "Cheevio Companion";

impl Host for Desk {
    fn now(&self) -> chrono::DateTime<chrono::Local> { chrono::Local::now() }
    fn chime(&mut self, tone: &str, volume: u64) { play(tone, volume); }
    fn popup(&mut self, text: &str, pop: Value) {
        // One showing: this one instead (its page not ready yet: once it is).
        if self.window("unlock").is_some() {
            if self.pop.is_some() { self.pop = Some(pop); } else { let _ = self.app.emit_to("unlock", "update", pop); }
            return;
        }
        // On the chosen screen (the companion's: see Msg::Tick), where the settings say (core::POPUP_AT); the page then
        // says its capsule's size, and the window becomes just that (so it takes no clicks around it).
        let on = screen_named(&self.app, pop["screen"].as_str().unwrap_or(""));
        self.pop_place = (on.as_ref().map_or([0.0, 0.0, 1280.0, 720.0], work_area), pop["at"].as_str().unwrap_or("top").to_string());
        const SIZE: (f64, f64) = (460.0, 76.0);
        let at = self.pop_spot(SIZE);
        self.pop = Some(pop);
        if self.build("unlock", "Cheevio Companion popup", SIZE, at).is_none() { toast(TITLE, text, None); }
    }
    fn ask(&mut self, job: Job) {
        let bus = self.bus.clone();
        std::thread::spawn(move || { let _ = bus.send(Msg::Answer(job.id, helper::look(&job))); });
    }
    fn ask_challenge(&mut self, steamid: &str) {
        let (bus, steamid) = (self.bus.clone(), steamid.to_string());
        std::thread::spawn(move || if let Ok(answer) = helper::ask("/challenge", &[("me", steamid.clone())]) { let _ = bus.send(Msg::Challenge(steamid, answer)); });
    }
    fn sync(&mut self, token: &str, companion: Value) {
        let (bus, token) = (self.bus.clone(), token.to_string());
        std::thread::spawn(move || match helper::account("app-sync", &json!({ "companion": companion }), Some(&token)) {
            Ok((200, answer)) => { let _ = bus.send(Msg::Synced(Some(answer["companion"].clone()))); }
            Ok((401, _)) => { let _ = bus.send(Msg::Synced(None)); } // (signed out on the site, under Devices)
            Ok((status, answer)) => log(&format!("sync: {status} {}", answer["error"])),
            Err(_) => {} // (offline: the next sync)
        });
    }
    fn share_unlock(&mut self, token: &str, unlock: Value) {
        let token = token.to_string();
        std::thread::spawn(move || match helper::account("app-unlock", &unlock, Some(&token)) {
            Ok((200, _)) | Err(_) => {} // (offline: it just isn't live news)
            Ok((status, answer)) => log(&format!("share unlock: {status} {}", answer["error"])),
        });
    }
    fn ask_friends(&mut self, token: &str, appid: u32, have: bool) {
        let (bus, token) = (self.bus.clone(), token.to_string());
        std::thread::spawn(move || if let Ok((200, answer)) = helper::account("app-friends", &json!({ "appid": appid, "have": have }), Some(&token)) {
            let _ = bus.send(Msg::Friends(appid, answer));
        });
    }
    fn sign_out(&mut self, token: &str) {
        let token = token.to_string();
        std::thread::spawn(move || { let _ = helper::account("logout", &json!({}), Some(&token)); });
    }
    fn ask_art(&mut self, appid: u32) {
        let bus = self.bus.clone();
        std::thread::spawn(move || if let Ok(answer) = helper::ask("/art", &[("appid", appid.to_string())]) {
            let _ = bus.send(Msg::Art(appid, answer["header"].as_str().unwrap_or("").to_string()));
        });
    }
    fn ask_defs(&mut self, appid: u32) {
        let bus = self.bus.clone();
        std::thread::spawn(move || if let Ok(defs) = helper::defs(appid) { let _ = bus.send(Msg::Defs(appid, defs)); });
    }
    fn ask_marks(&mut self, appid: u32) {
        let bus = self.bus.clone();
        std::thread::spawn(move || if let Ok((200, answer)) = helper::account("hunt-notes", &json!({ "appid": appid }), None) { let _ = bus.send(Msg::Marks(appid, answer)); });
    }
    fn stream(&mut self, shown: Value) { if let Ok(mut state) = self.stream_state.lock() { *state = shown.to_string(); } }
    fn view(&mut self, view: Value) { let _ = self.app.emit_to("companion", "update", view); }
    fn status(&mut self, text: &str, left: Option<u64>) {
        let short: String = text.chars().take(120).collect(); // (as much as Windows shows)
        let Some(tray) = self.app.tray_by_id("tray") else { return };
        let _ = tray.set_tooltip(Some(short));
        if left != self.badge {
            self.badge = left;
            let _ = tray.set_icon(Some(left.map_or_else(|| tauri::include_image!("icons/icon.png"), badged)));
        }
    }
    fn settings_changed(&mut self, key: &str, settings: &Settings) {
        if let Some(window) = self.window("companion") {
            if matches!(key, "size" | "miniMode") {
                let (w, h, _) = companion_size(settings);
                let _ = window.set_size(LogicalSize::new(w, h));
            }
            if key == "clickThrough" { let _ = window.set_ignore_cursor_events(settings.flag("clickThrough")); }
            // Another screen chosen: the window goes to its corner (not when it was dragged there: it's there).
            if let Some(target) = screen_named(&self.app, settings.screen()).filter(|_| key == "screen") {
                let here = window.current_monitor().ok().flatten();
                if here.as_ref().and_then(|m| m.name()) != target.name() {
                    let (w, h, _) = companion_size(settings);
                    let (x, y) = corner(&target, (w, h));
                    let _ = window.set_position(LogicalPosition::new(x, y));
                }
            }
            if !self.shown() { put_on_screen(&window, false); } // (changing a hidden window can bring it out)
        }
        if key == "streamMode" { self.follow_stream(settings); }
        let mut panel = settings.panel();
        panel["streamLink"] = json!(self.stream.as_ref().map(stream::Stream::link));
        panel["startWithWindows"] = json!(startup::is_on());
        if let Ok(state) = self.signing.lock() { (panel["signingIn"], panel["signInError"]) = (json!(state.0), json!(state.1)); }
        // The screens to choose from (only with more than one).
        let screens = self.app.available_monitors().unwrap_or_default();
        let main = self.app.primary_monitor().ok().flatten().and_then(|m| m.name().cloned());
        if screens.len() > 1 {
            let mut n = 1;
            panel["screens"] = screens.iter().map(|m| {
                let label = if m.name() == main.as_ref() { "Main screen".to_string() } else { n += 1; format!("Screen {n}") };
                json!({ "value": m.name(), "label": label })
            }).collect();
            panel["screen"] = json!(screen_named(&self.app, settings.screen()).and_then(|m| m.name().cloned()));
        }
        let _ = self.app.emit_to("settings", "update", panel);
    }
    fn identities(&self) -> Vec<steam::Identity> { steam::root().map_or(vec![], |root| steam::identities(&root)) }
    fn local_unlocks(&self, accountid: &str, appid: u32) -> Option<HashMap<String, i64>> { steam::local_unlocks(&steam::root()?, accountid, appid) }
    fn near_done(&self, accountid: &str) -> Vec<(steam::Game, usize, usize)> {
        let Some(root) = steam::root() else { return vec![] };
        // shortcut: reads each installed game's two small stats files whenever the idle view is drawn; cache them if libraries get big.
        let mut out: Vec<_> = steam::installed(&root).into_iter().filter_map(|item| {
            let total = steam::local_total(&root, item.game.appid)?;
            let got = steam::local_unlocks(&root, accountid, item.game.appid)?.len();
            (got > 0 && got < total).then_some((item.game, got, total))
        }).collect();
        out.sort_by(|a, b| (b.1 * a.2).cmp(&(a.1 * b.2))); // the larger share done first
        out
    }
}

// --- Windows itself: toasts, the chime, links, starting at sign-in ----------------------------------

/// A Windows toast; `link`: what a click on it opens.
fn toast(title: &str, body: &str, link: Option<String>) {
    use tauri_winrt_notification::Toast;
    let shown = Toast::new(ID).title(title).text1(body)
        .on_activated(move |_| { if let Some(link) = &link { open_link(link); } Ok(()) }).show();
    if let Err(error) = shown { log(&format!("toast: {error}")); }
}

/// Windows shows toasts only of apps it knows by name: this one's name and icon, for this user.
fn introduce(folder: &std::path::Path) {
    let icon = folder.join("icon.png");
    let _ = std::fs::create_dir_all(folder).and_then(|_| std::fs::write(&icon, include_bytes!("../icons/icon.png")));
    let user = winreg::RegKey::predef(winreg::enums::HKEY_CURRENT_USER);
    if let Ok((key, _)) = user.create_subkey(format!("Software\\Classes\\AppUserModelId\\{ID}")) {
        let _ = key.set_value("DisplayName", &"Cheevio Companion");
        let _ = key.set_value("IconUri", &icon.to_string_lossy().into_owned());
    }
}

/// The tray icon with a number on it (achievements left; over 99: 99+), drawn at 64 pixels: Windows scales it.
fn badged(left: u64) -> tauri::image::Image<'static> {
    const S: usize = 64;
    // The digits and +, 3×5 pixels each (a row: 3 bits, the left one first).
    const FONT: [[u8; 5]; 11] = [[7, 5, 5, 5, 7], [2, 6, 2, 2, 7], [7, 1, 7, 4, 7], [7, 1, 7, 1, 7], [5, 5, 7, 1, 1], [7, 4, 7, 1, 7],
        [7, 4, 7, 5, 7], [7, 1, 2, 2, 2], [7, 5, 7, 5, 7], [7, 5, 7, 1, 7], [0, 2, 7, 2, 0]];
    let base = tauri::include_image!("icons/icon.png");
    let (bw, src) = (base.width() as usize, base.rgba());
    let mut out = vec![0u8; S * S * 4];
    // The icon made small: each pixel the average of its square of the big one.
    let step = bw / S;
    for y in 0..S { for x in 0..S { for c in 0..4 {
        let mut sum = 0usize;
        for dy in 0..step { for dx in 0..step { sum += src[((y * step + dy) * bw + x * step + dx) * 4 + c] as usize; } }
        out[(y * S + x) * 4 + c] = (sum / (step * step)) as u8;
    } } }
    let text: Vec<usize> = if left > 99 { vec![9, 9, 10] } else { left.to_string().bytes().map(|b| (b - b'0') as usize).collect() };
    const SCALE: usize = 4; // a font pixel
    let text_w = text.len() * 3 * SCALE + (text.len() - 1) * SCALE;
    let (ph, pw) = (32.0, (text_w + 14).max(32) as f64); // the pill: right and bottom edges on the icon's
    let (px, py) = (S as f64 - pw, S as f64 - ph);
    let r = ph / 2.0;
    // How far a point is inside the pill (negative: outside), for smooth edges.
    let inside = |x: f64, y: f64| { let cx = x.clamp(px + r, px + pw - r); r - ((x - cx).powi(2) + (y - (py + r)).powi(2)).sqrt() };
    for y in 0..S { for x in 0..S {
        let d = inside(x as f64 + 0.5, y as f64 + 0.5);
        let i = (y * S + x) * 4;
        if d > -2.5 && d <= 0.5 { out[i + 3] = (out[i + 3] as f64 * (-0.5 - d).clamp(0.0, 1.0)) as u8; } // a gap around it
        let a = (d + 0.5).clamp(0.0, 1.0);
        if a > 0.0 { for (c, v) in [255u8, 92, 134].into_iter().enumerate() { out[i + c] = v; } out[i + 3] = (a * 255.0) as u8; }
    } }
    let (tx, ty) = (px as usize + (pw as usize - text_w) / 2, py as usize + (ph as usize - 5 * SCALE) / 2);
    for (k, &ch) in text.iter().enumerate() {
        for (row, bits) in FONT[ch].iter().enumerate() { for col in 0..3 {
            if bits >> (2 - col) & 1 == 0 { continue; }
            for dy in 0..SCALE { for dx in 0..SCALE {
                let i = ((ty + row * SCALE + dy) * S + tx + k * 4 * SCALE + col * SCALE + dx) * 4;
                out[i..i + 4].copy_from_slice(&[0, 0, 0, 255]);
            } }
        } }
    }
    tauri::image::Image::new_owned(out, S as u32, S as u32)
}

/// Plays an unlock sound (core::TONES) at a volume of 0–100, without waiting for it.
fn play(tone: &str, volume: u64) {
    use windows_sys::Win32::Media::Audio::*;
    // (sounds/make.py makes these.)
    let mut wav: Vec<u8> = match tone {
        "pluck" => include_bytes!("../sounds/pluck.wav").to_vec(),
        "sunrise" => include_bytes!("../sounds/sunrise.wav").to_vec(),
        "taptap" => include_bytes!("../sounds/taptap.wav").to_vec(),
        _ => chime(),
    };
    // All of them 16-bit samples after a 44-byte header: each made quieter.
    for sample in wav.get_mut(44..).unwrap_or_default().chunks_exact_mut(2) {
        let quieter = (i16::from_le_bytes([sample[0], sample[1]]) as i64 * volume.min(100) as i64 / 100) as i16;
        sample.copy_from_slice(&quieter.to_le_bytes());
    }
    std::thread::spawn(move || {
        // SAFETY: a whole wav in memory, which outlives the call (SND_SYNC: it returns once played).
        unsafe { PlaySoundW(wav.as_ptr() as _, std::ptr::null_mut(), SND_MEMORY | SND_SYNC | SND_NODEFAULT); }
    });
}

/// The Chime: E6, then B6, softly in and out, as a wav.
fn chime() -> Vec<u8> {
    const RATE: usize = 22050;
    let mut samples: Vec<u8> = Vec::new();
    for (freq, ms) in [(1318.5f64, 110), (1975.5, 230)] {
        let n = RATE * ms / 1000;
        for i in 0..n {
            let (i, left, rate) = (i as f64, (n - i) as f64, RATE as f64);
            let loud = (i / (rate * 0.01)).min(1.0) * (left / (rate * 0.04)).min(1.0) * 0.4;
            let value = (std::f64::consts::TAU * freq * i / rate).sin() * loud;
            samples.extend(((value * 32767.0) as i16).to_le_bytes());
        }
    }
    let mut wav: Vec<u8> = Vec::with_capacity(44 + samples.len());
    wav.extend(b"RIFF"); wav.extend((36 + samples.len() as u32).to_le_bytes()); wav.extend(b"WAVEfmt ");
    wav.extend(16u32.to_le_bytes()); wav.extend(1u16.to_le_bytes()); wav.extend(1u16.to_le_bytes());
    wav.extend((RATE as u32).to_le_bytes()); wav.extend((RATE as u32 * 2).to_le_bytes()); wav.extend(2u16.to_le_bytes()); wav.extend(16u16.to_le_bytes());
    wav.extend(b"data"); wav.extend((samples.len() as u32).to_le_bytes()); wav.extend(samples);
    wav
}

/// A session recap's picture (the page draws it: a PNG as a data: link), kept in Pictures\Cheevio Companion and shown there.
fn save_picture(app: &AppHandle, name: &str, png: &str) {
    let Some(bytes) = png.strip_prefix("data:image/png;base64,").and_then(base64).filter(|b| b.starts_with(b"\x89PNG")) else { return };
    let Ok(folder) = app.path().picture_dir().map(|dir| dir.join("Cheevio Companion")) else { return };
    // (A file name: only what Windows allows, and the moment, so none is written over.)
    let name: String = name.chars().map(|c| if c.is_alphanumeric() || " -_".contains(c) { c } else { ' ' }).take(60).collect();
    let file = folder.join(format!("{} {}.png", name.trim(), chrono::Local::now().format("%Y-%m-%d %H-%M-%S")));
    match std::fs::create_dir_all(&folder).and_then(|_| std::fs::write(&file, bytes)) {
        Ok(()) => { let _ = std::process::Command::new("explorer").arg(format!("/select,{}", file.display())).spawn(); }
        Err(error) => log(&format!("recap picture: {error}")),
    }
}

/// Standard base64 (no line breaks), or None.
fn base64(text: &str) -> Option<Vec<u8>> {
    let value = |c: u8| match c { b'A'..=b'Z' => Some(c - b'A'), b'a'..=b'z' => Some(c - b'a' + 26), b'0'..=b'9' => Some(c - b'0' + 52), b'+' => Some(62), b'/' => Some(63), _ => None };
    let text = text.trim_end_matches('=').as_bytes();
    let mut out = Vec::with_capacity(text.len() * 3 / 4);
    for chunk in text.chunks(4) {
        let n = chunk.iter().try_fold(0u32, |n, &c| Some(n << 6 | value(c)? as u32))? << (6 * (4 - chunk.len()));
        out.extend(&n.to_be_bytes()[1..chunk.len()]);
    }
    Some(out)
}

/// Open one of the web pages this app links to, in the default browser.
fn open_link(url: &str) {
    // (Steam's guides: the "?" on an achievement, core.rs: guide.)
    if ![SITE, "https://steamcommunity.com/app/", "steam://rungameid/"].iter().any(|start| url.starts_with(start)) && !url.starts_with(&format!("https://github.com/{REPO}/")) { return; }
    let wide = |text: &str| text.encode_utf16().chain([0]).collect::<Vec<u16>>();
    let (verb, url) = (wide("open"), wide(url));
    // SAFETY: both strings end in 0 and outlive the call.
    unsafe {
        windows_sys::Win32::UI::Shell::ShellExecuteW(std::ptr::null_mut(), verb.as_ptr(), url.as_ptr(), std::ptr::null(), std::ptr::null(),
            windows_sys::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL);
    }
}

/// Start with Windows: this user's Run list. (The app before this one used the same entry.)
mod startup {
    use winreg::{enums::*, RegKey};
    const RUN: &str = "Software\\Microsoft\\Windows\\CurrentVersion\\Run";
    const NAME: &str = "Cheevio";

    fn mine() -> Option<String> { Some(format!("\"{}\"", std::env::current_exe().ok()?.display())) }
    fn entry() -> Option<String> { RegKey::predef(HKEY_CURRENT_USER).open_subkey(RUN).ok()?.get_value(NAME).ok() }
    /// Turned off in Windows' own list (Task Manager)?
    fn blocked() -> bool {
        RegKey::predef(HKEY_CURRENT_USER).open_subkey(format!("{}\\StartupApproved\\Run", RUN.trim_end_matches("\\Run").replace("CurrentVersion", "CurrentVersion\\Explorer")))
            .and_then(|key| key.get_raw_value(NAME)).is_ok_and(|value| value.bytes.first().is_some_and(|b| b & 1 == 1))
    }
    /// None while developing: it would start the build folder's exe.
    pub fn is_on() -> Option<bool> { (!cfg!(debug_assertions)).then(|| entry().is_some() && entry() == mine() && !blocked()) }

    pub fn set(on: bool) {
        if cfg!(debug_assertions) { return; }
        let user = RegKey::predef(HKEY_CURRENT_USER);
        let Ok((run, _)) = user.create_subkey(RUN) else { return };
        if !on { let _ = run.delete_value(NAME); return; }
        if let Some(mine) = mine() { let _ = run.set_value(NAME, &mine); }
        if let Ok(list) = user.open_subkey_with_flags("Software\\Microsoft\\Windows\\CurrentVersion\\Explorer\\StartupApproved\\Run", KEY_WRITE) { let _ = list.delete_value(NAME); }
    }

    /// Windows still starts an older exe of this app (`old`: the path that one kept): this one instead.
    pub fn take_over(old: Option<&str>) -> bool {
        let Some(old) = old.filter(|_| !cfg!(debug_assertions)) else { return false };
        if !entry().is_some_and(|entry| entry.trim_matches('"').eq_ignore_ascii_case(old)) || entry() == mine() { return false; }
        if let (Ok((run, _)), Some(mine)) = (RegKey::predef(HKEY_CURRENT_USER).create_subkey(RUN), mine()) { return run.set_value(NAME, &mine).is_ok(); }
        false
    }
}

// --- The threads --------------------------------------------------------------------------------------

/// Watches which game runs, and Steam's file about it; and is the engine's clock (a Tick a second).
fn watch(bus: Bus, account: std::sync::Arc<std::sync::Mutex<Option<String>>>) {
    let mut installed = Vec::new();
    let mut game: Option<steam::Game> = None;
    let mut noted = None; // Steam's file for this game: which one, and when it was written
    for second in 0u64.. {
        let root = steam::root();
        if second % GAMES_EVERY == 0 { installed = root.as_deref().map_or(vec![], steam::installed); }
        if second % PROGRAMS_EVERY == 0 {
            let now = if installed.is_empty() { None } else { steam::find_running(&installed, &steam::programs()) };
            if now != game { game = now; let _ = bus.send(Msg::Game(game.clone())); }
        }
        let who = account.lock().ok().and_then(|who| who.clone());
        let file = root.zip(who).zip(game.as_ref()).map(|((root, who), game)| steam::stats_file(&root, &who, game.appid));
        let now = file.map(|file| { let at = std::fs::metadata(&file).and_then(|m| m.modified()).ok(); (file, at) });
        if now != noted {
            let same = matches!((&now, &noted), (Some((a, _)), Some((b, _))) if a == b);
            noted = now;
            if same { let _ = bus.send(Msg::Local); }
        }
        if bus.send(Msg::Tick).is_err() { return; }
        std::thread::sleep(Duration::from_secs(1));
    }
}

/// The newer version on GitHub, once one was found.
static NEWER: std::sync::Mutex<Option<std::sync::Arc<tauri_plugin_updater::Update>>> = std::sync::Mutex::new(None);

/// A newer, signed version on GitHub: said once, and in the companion's bar till it's installed.
fn watch_updates(app: AppHandle, bus: Bus) {
    use tauri_plugin_updater::UpdaterExt;
    let mut said = String::new();
    loop {
        match app.updater().map(|u| tauri::async_runtime::block_on(u.check())) {
            Ok(Ok(Some(update))) if update.version != said => {
                said = update.version.clone();
                if let Ok(mut newer) = NEWER.lock() { *newer = Some(std::sync::Arc::new(update)); }
                let _ = bus.send(Msg::Update(json!({ "version": said })));
                let clicks = bus.clone();
                let shown = tauri_winrt_notification::Toast::new(ID).title(&format!("Version {said} is ready"))
                    .text1("Click to update: Cheevio Companion closes for a few seconds and opens again.")
                    .on_activated(move |_| { install_update(clicks.clone()); Ok(()) }).show();
                if let Err(error) = shown { log(&format!("toast: {error}")); }
            }
            Ok(Err(error)) => log(&format!("update check: {error}")),
            Err(error) => log(&format!("updater: {error}")),
            _ => {}
        }
        std::thread::sleep(Duration::from_secs(6 * 3600));
    }
}

/// Install the newer version and open the app again (the notice or the bar was clicked). It didn't work: the bar says so.
fn install_update(bus: Bus) {
    static BUSY: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
    use std::sync::atomic::Ordering::SeqCst;
    let Some(update) = NEWER.lock().ok().and_then(|newer| newer.clone()) else { return };
    if BUSY.swap(true, SeqCst) { return; }
    std::thread::spawn(move || {
        let _ = bus.send(Msg::Update(json!({ "version": update.version, "busy": true })));
        if let Err(error) = tauri::async_runtime::block_on(update.download_and_install(|_, _| {}, || {})) {
            log(&format!("update: {error}"));
            let _ = bus.send(Msg::Update(json!({ "version": update.version, "failed": true })));
        }
        BUSY.store(false, SeqCst);
    });
}

fn engine(app: AppHandle, bus: Bus, inbox: Receiver<Msg>, folder: PathBuf) {
    introduce(&folder);
    let account = std::sync::Arc::new(std::sync::Mutex::new(None));
    let desk = Desk { app: app.clone(), bus: bus.clone(), hidden_at: HashMap::new(), wanted: false, ready: false, moved_at: None, pop: None, badge: None, pop_place: ([0.0; 4], String::new()), signing: Default::default(),
        stream: None, stream_state: std::sync::Arc::new(std::sync::Mutex::new("{}".into())) };
    let mut core = Core::new(desk, folder.join("companion-data.json"));
    if startup::take_over(core.settings().login_path()) {
        let exe = std::env::current_exe().map(|exe| exe.display().to_string()).unwrap_or_default();
        core.set_setting("loginPath", json!(exe));
    }
    { let settings = core.settings().clone(); core.host.follow_stream(&settings); }
    bind(&app, None, core.settings().hotkey(), &bus);
    // (The first start: the window and its tip, so a new user sees where Cheevio is.)
    if core.settings().flag("showOnStart") || core.welcome_due() { let settings = core.settings().clone(); core.host.reveal(&settings); }
    core.refresh();
    { let (bus, account) = (bus.clone(), account.clone()); std::thread::spawn(move || watch(bus, account)); }
    let mut looked = Instant::now();
    core.sync();

    for msg in inbox {
        match msg {
            Msg::Tick => {
                if looked.elapsed() >= LOOK_EVERY { looked = Instant::now(); core.refresh(); core.sync(); }
                core.tick();
                core.host.tidy();
                // Where it was dragged, once it has stopped moving.
                if core.host.moved_at.is_some_and(|at| at.elapsed() > Duration::from_millis(800)) {
                    core.host.moved_at = None;
                    let place = core.host.window("companion").filter(|_| core.host.shown()).and_then(|w| Some(w.outer_position().ok()?.to_logical::<f64>(w.scale_factor().ok()?)));
                    if let Some(at) = place { core.moved(at.x.round(), at.y.round()); }
                    // Dragged to another screen: that's the chosen one now (popups follow it).
                    let here = core.host.window("companion").and_then(|w| w.current_monitor().ok().flatten()).and_then(|m| m.name().cloned());
                    let chosen = screen_named(&core.host.app, core.settings().screen()).and_then(|m| m.name().cloned());
                    if let Some(here) = here.filter(|here| Some(here) != chosen.as_ref()) { core.set_setting("screen", json!(here)); }
                }
            }
            Msg::Game(game) => { looked = Instant::now(); core.game_changed(game); }
            Msg::Local => core.local_changed(),
            Msg::Answer(id, outcome) => core.answered(id, outcome),
            Msg::Defs(appid, defs) => core.defs_came(appid, defs),
            Msg::Challenge(steamid, answer) => core.challenge_came(&steamid, answer),
            Msg::Art(appid, header) => core.art_came(appid, &header),
            Msg::SignedIn(token, name) => {
                if let Ok(mut state) = core.host.signing.lock() { *state = (None, String::new()); }
                core.signed_in(&token, &name);
            }
            Msg::Synced(theirs) => core.sync_came(theirs),
            Msg::Friends(appid, answer) => core.friends_came(appid, answer),
            Msg::Marks(appid, answer) => core.marks_came(appid, answer),
            Msg::Update(update) => core.set_update(update),
            Msg::Signing => { let settings = core.settings().clone(); core.host.settings_changed("", &settings); }
            Msg::Moved => core.host.moved_at = Some(Instant::now()),
            Msg::Hide(label) => core.host.hide(label),
            Msg::Menu => core.host.open_menu(),
            Msg::Show => show(&mut core),
            Msg::Toggle => {
                if core.settings().flag("clickThrough") {
                    core.set_setting("clickThrough", json!(false)); // the way back from click-through
                    show(&mut core);
                } else if core.host.shown() { core.host.hide("companion"); } else { show(&mut core); }
            }
            Msg::Quit => { core.stop(); app.exit(0); return; }
            Msg::Page { window, action, value } => page(&mut core, &window, &action, value, &bus),
        }
        if let Ok(mut who) = account.lock() { *who = core.accountid(); }
    }
}

/// The show/hide key (core: Settings::hotkey) taken in place of the old one. Taken by another program:
/// false, and the old one is kept (the tray still does it all).
fn bind(app: &AppHandle, old: Option<&str>, new: &str, bus: &Bus) -> bool {
    let keys = app.global_shortcut();
    let take = |key: &str| {
        let bus = bus.clone();
        keys.on_shortcut(key, move |_, _, event| if event.state() == ShortcutState::Pressed { let _ = bus.send(Msg::Toggle); })
    };
    if let Some(old) = old { let _ = keys.unregister(old); }
    match take(new) {
        Ok(()) => true,
        Err(error) => {
            log(&format!("hotkey {new}: {error}"));
            if let Some(old) = old { let _ = take(old); }
            false
        }
    }
}

fn show(core: &mut Core<Desk>) {
    let settings = core.settings().clone();
    core.host.reveal(&settings);
    core.refresh();
}

/// Something done in one of the windows (ui/bridge.js).
fn page(core: &mut Core<Desk>, window: &str, action: &str, value: Value, bus: &Bus) {
    match (window, action) {
        ("companion", "ready") => {
            core.redraw();
            core.host.ready = true;
            if core.host.shown() { let settings = core.settings().clone(); core.host.reveal(&settings); }
        }
        ("settings", "ready") => {
            let settings = core.settings().clone();
            core.host.settings_changed("", &settings);
            if let Some(window) = core.host.window("settings") { let _ = window.show(); let _ = window.set_focus(); }
        }
        ("menu", "ready") => if let Some(window) = core.host.window("menu") {
            let _ = core.host.app.emit_to("menu", "update", json!({ "hotkey": core.settings().hotkey() }));
            put_on_screen(&window, true);
            let _ = window.set_focus();
        },
        ("companion", "open") => open_link(value.as_str().unwrap_or("")),
        ("companion", "hunt") => {
            let appid = value["appid"].as_u64().or(value["appid"].as_str().and_then(|id| id.parse().ok())).and_then(|id| u32::try_from(id).ok());
            if let (Some(appid), Some(id)) = (appid, value["id"].as_str()) { core.toggle_hunt(appid, id); }
        }
        ("companion", "goal") => {
            let appid = value["appid"].as_u64().or(value["appid"].as_str().and_then(|id| id.parse().ok())).and_then(|id| u32::try_from(id).ok());
            if let (Some(appid), Some(id)) = (appid, value["id"].as_str()) { core.toggle_goal(appid, id); }
        }
        ("companion", "identity") => core.set_identity(value.as_str().unwrap_or("")),
        ("companion", "view") => core.set_view(value.as_str().unwrap_or("")),
        ("companion", "hide") => core.host.hide("companion"),
        ("companion", "welcomed") => core.welcomed(),
        ("companion", "update") => install_update(bus.clone()),
        ("companion", "update-later") => core.set_update(Value::Null),
        ("companion", "note") => {
            let appid = value["appid"].as_u64().or(value["appid"].as_str().and_then(|id| id.parse().ok())).and_then(|id| u32::try_from(id).ok());
            if let (Some(appid), Some(id)) = (appid, value["id"].as_str()) { core.set_note(appid, id, value["text"].as_str().unwrap_or("")); }
        }
        ("companion", "settings") => core.host.open_settings(),
        ("companion", "friends-seen") => core.friends_seen(),
        ("companion", "recap-close") => core.close_recap(),
        ("companion", "recap-save") => save_picture(&core.host.app, value["name"].as_str().unwrap_or("Cheevio"), value["png"].as_str().unwrap_or("")),
        ("settings", "set") if value["key"] == "startWithWindows" => {
            let on = value["value"] == true;
            startup::set(on);
            let exe = std::env::current_exe().map(|exe| exe.display().to_string()).ok();
            core.set_setting("loginPath", json!(exe.filter(|_| on)));
        }
        ("settings", "set") if value["key"] == "hotkey" => {
            let old = core.settings().hotkey().to_string();
            match value["value"].as_str().filter(|key| crate::core::hotkey_fits(key)) {
                Some(new) if new == old => {}
                Some(new) if bind(&core.host.app, Some(&old), new, bus) => core.set_setting("hotkey", json!(new)),
                // (Not taken: the page shows the old key again.)
                _ => { let settings = core.settings().clone(); core.host.settings_changed("", &settings); }
            }
        }
        ("settings", "set") if value["key"] != "loginPath" => core.set_setting(value["key"].as_str().unwrap_or(""), value["value"].clone()),
        ("settings", "signin") => {
            if core.host.signing.lock().is_ok_and(|state| state.0.is_none()) { start_sign_in(core.host.signing.clone(), bus.clone()); }
        }
        ("settings", "signin-cancel") => {
            if let Ok(mut state) = core.host.signing.lock() { *state = (None, String::new()); }
            let settings = core.settings().clone();
            core.host.settings_changed("", &settings);
        }
        ("settings", "signout") => core.sign_out(),
        ("settings", "hear") => if let Some(tone) = value.as_str().filter(|t| crate::core::TONES.contains(t)) { play(tone, core.settings().volume()) },
        ("unlock", "ready") => if let Some(window) = core.host.window("unlock") {
            if let Some(pop) = core.host.pop.take() { let _ = core.host.app.emit_to("unlock", "update", pop); }
            put_on_screen(&window, true);
        },
        ("unlock", "open") => { open_link(value.as_str().unwrap_or("")); core.host.hide("unlock"); }
        ("unlock", "done") => core.host.hide("unlock"),
        ("unlock", "fit") => if let (Some(window), Some(w), Some(h)) = (core.host.window("unlock"), value["w"].as_f64(), value["h"].as_f64()) {
            let size = (w.clamp(80.0, 600.0), h.clamp(30.0, 200.0));
            let at = core.host.pop_spot(size);
            let _ = window.set_size(LogicalSize::new(size.0, size.1));
            let _ = window.set_position(LogicalPosition::new(at.0, at.1));
        },
        ("settings", "close") => core.host.hide("settings"),
        ("menu", action) => {
            core.host.hide("menu");
            match action {
                "show" => show(core), "site" => open_link(&format!("{SITE}?from=app")), "settings" => core.host.open_settings(),
                "quit" => { let _ = bus.send(Msg::Quit); } _ => {}
            }
        }
        _ => {}
    }
}

#[tauri::command]
fn page_action(window: WebviewWindow, bus: tauri::State<Bus>, action: String, value: Value) {
    if action == "drag" { let _ = window.start_dragging(); return; }
    let _ = bus.send(Msg::Page { window: window.label().to_string(), action, value });
}

fn main() {
    let (bus, inbox) = channel::<Msg>();
    let own_folder = std::env::var_os("CHEEVIO_USERDATA").map(PathBuf::from); // (for a test run beside the real one)
    let mut builder = tauri::Builder::default();
    if own_folder.is_none() {
        let bus = bus.clone();
        builder = builder.plugin(tauri_plugin_single_instance::init(move |_, _, _| { let _ = bus.send(Msg::Show); }));
    }
    builder.plugin(tauri_plugin_updater::Builder::new().build()).plugin(tauri_plugin_global_shortcut::Builder::new().build())
        .manage(bus.clone())
        .invoke_handler(tauri::generate_handler![page_action])
        .setup(move |app| {
            let clicks = bus.clone();
            TrayIconBuilder::with_id("tray").icon(tauri::include_image!("icons/icon.png")).tooltip(TITLE)
                .on_tray_icon_event(move |_, event| if let TrayIconEvent::Click { button, button_state: MouseButtonState::Up, .. } = event {
                    let _ = clicks.send(if button == MouseButton::Left { Msg::Toggle } else { Msg::Menu });
                }).build(app)?;
            // The same folder as the app before this one: its stars, history and settings are kept.
            let folder = match own_folder { Some(folder) => folder, None => app.path().data_dir()?.join("Cheevio") };
            let _ = std::fs::create_dir_all(&folder);
            let _ = LOG.set(folder.join("cheevio.log"));
            std::panic::set_hook(Box::new(|info| log(&format!("crash: {info}"))));
            log("started");
            let handle = app.handle().clone();
            let (updates, news) = (handle.clone(), bus.clone());
            std::thread::spawn(move || engine(handle, bus, inbox, folder));
            std::thread::spawn(move || watch_updates(updates, news));
            Ok(())
        })
        .build(tauri::generate_context!()).expect("Cheevio Companion couldn't start")
        // No window open: the tray keeps the app alive.
        .run(|_, event| if let tauri::RunEvent::ExitRequested { code: None, api, .. } = event { api.prevent_exit(); });
}
