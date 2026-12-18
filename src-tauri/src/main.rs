// Hide the console window in release builds.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use cm_native as native;
use native::input::{PadEvent, Shared, MODE_CONSOLE, MODE_DESKTOP, MODE_GAME};
use std::io::{Read, Write};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tauri::menu::{Menu, MenuItem};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::{AppHandle, Emitter, Manager, PhysicalPosition, PhysicalSize, State, WebviewUrl, WebviewWindowBuilder};
use tauri_plugin_autostart::{MacosLauncher, ManagerExt};
use tauri_plugin_dialog::DialogExt;

struct AppState {
    shared: Arc<Shared>,
    stats: Mutex<native::stats::Stats>,
    /// Windows shown in the app switcher, and the selected one.
    sw: Mutex<Vec<native::capture::Win>>,
    sw_sel: AtomicUsize,
    sw_hwnd: std::sync::atomic::AtomicIsize,
}

/// This build's number (set by the GitHub build), for update checks.
/// Every webview must share the same browser arguments. Sounds may play without a click.
const BROWSER_ARGS: &str = "--disable-features=msWebOOUI,msPdfOOUI,msSmartScreenProtection --autoplay-policy=no-user-gesture-required";

const BUILD: u32 = match option_env!("CM_BUILD") {
    Some(_) => parse_build(),
    None => 0,
};
const fn parse_build() -> u32 {
    let b = match option_env!("CM_BUILD") {
        Some(s) => s.as_bytes(),
        None => b"0",
    };
    let mut n = 0u32;
    let mut i = 0;
    while i < b.len() {
        if b[i] >= b'0' && b[i] <= b'9' {
            n = n * 10 + (b[i] - b'0') as u32;
        }
        i += 1;
    }
    n
}

/// The app the quick menu was last opened over. If the launcher ends up in front by
/// accident while that app is still open, Guide brings the quick menu back over it.
static OV_SESSION: std::sync::atomic::AtomicIsize = std::sync::atomic::AtomicIsize::new(0);

/// Puts the taskbar back (and the user's own auto-hide setting); leaving for the desktop
/// also ends the quick-menu session.
fn show_taskbar() {
    OV_SESSION.store(0, Ordering::SeqCst);
    native::window::set_taskbar(true);
}

fn shared(app: &AppHandle) -> Arc<Shared> {
    app.state::<AppState>().shared.clone()
}

/// Shows the console full screen and gives it focus.
fn bring_front(app: &AppHandle) {
    OV_SESSION.store(0, Ordering::SeqCst);
    hide_osk(app);
    hide_overlay(app);
    native::window::set_taskbar(false);
    if let Some(w) = app.get_webview_window("main") {
        let _ = w.unminimize();
        let _ = w.show();
        let _ = w.set_fullscreen(true);
        native::window::focus(shared(app).our_hwnd.load(Ordering::SeqCst));
        let _ = w.set_focus();
    }
}

/// The game (or other window) to go back to from the quick menu.
fn target_window(s: &Shared) -> isize {
    let prev = s.prev_fg.load(Ordering::SeqCst);
    if native::window::exists(prev) {
        return prev;
    }
    let game = s.game_hwnd.load(Ordering::SeqCst);
    if native::window::exists(game) {
        game
    } else {
        0
    }
}

// ---------- on-screen keyboard window ----------

fn show_osk(app: &AppHandle) {
    let s = shared(app);
    let h = s.osk_hwnd.load(Ordering::SeqCst);
    if h == 0 {
        return;
    }
    if let Some(w) = app.get_webview_window("osk") {
        let (mx, my, mw, mh) = native::window::monitor_rect(native::window::foreground());
        let kh = ((mh as f64) * 0.36).clamp(280.0, 460.0) as i32;
        let _ = w.set_size(PhysicalSize::new(mw as u32, kh as u32));
        let _ = w.set_position(PhysicalPosition::new(mx, my + mh - kh));
    }
    native::window::show_no_activate(h);
    s.osk_open.store(true, Ordering::SeqCst);
    // Over a program that reads the controller itself (Rockstar Games Launcher),
    // the keyboard takes focus so that program stops moving its own pointer.
    let fg = native::window::foreground();
    if s.osk_target.load(Ordering::SeqCst) == 0 && fg != h && native::window::reads_controller(fg) {
        s.osk_target.store(fg, Ordering::SeqCst);
        native::window::set_activatable(h, true);
        native::window::focus(h);
    }
    let _ = app.emit_to("osk", "osk-open", ());
}

static OSK_TYPING: Mutex<()> = Mutex::new(());

/// Types into the right window: straight away normally, or by handing focus
/// back to the target for a moment when the keyboard is holding focus.
fn osk_send(app: &AppHandle, key: String) {
    let s = shared(app);
    let target = s.osk_target.load(Ordering::SeqCst);
    if target == 0 || !native::window::exists(target) {
        send_key(&key);
        return;
    }
    let osk = s.osk_hwnd.load(Ordering::SeqCst);
    std::thread::spawn(move || {
        let _g = OSK_TYPING.lock();
        native::window::focus(target);
        std::thread::sleep(Duration::from_millis(45));
        send_key(&key);
        std::thread::sleep(Duration::from_millis(25));
        native::window::focus(osk);
    });
}

fn send_key(key: &str) {
    match key {
        "Backspace" => native::keys::tap(native::keys::VK_BACK),
        "Enter" => native::keys::tap(native::keys::VK_RETURN),
        "Tab" => native::keys::tap(native::keys::VK_TAB),
        "Left" => native::keys::tap(native::keys::VK_LEFT),
        "Right" => native::keys::tap(native::keys::VK_RIGHT),
        _ => native::keys::type_text(key),
    }
}

fn hide_osk(app: &AppHandle) {
    let s = shared(app);
    if s.osk_open.swap(false, Ordering::SeqCst) {
        let h = s.osk_hwnd.load(Ordering::SeqCst);
        native::window::hide(h);
        let target = s.osk_target.swap(0, Ordering::SeqCst);
        if target != 0 {
            native::window::set_activatable(h, false);
            native::window::focus(target);
        }
    }
}

#[tauri::command]
fn osk_key(app: AppHandle, key: String) {
    osk_send(&app, key);
}

#[tauri::command]
fn osk_hide(app: AppHandle) {
    hide_osk(&app);
}

// ---------- library ----------

#[tauri::command]
async fn scan_games(state: State<'_, AppState>) -> Result<Vec<native::games::Game>, ()> {
    let games = native::games::scan();
    native::input::set_game_dirs(&state.shared, games.iter().filter_map(|g| g.folder.clone()));
    Ok(games)
}

/// The library's game folders, including games added by hand.
#[tauri::command]
fn set_game_dirs(state: State<AppState>, dirs: Vec<String>) {
    native::input::set_game_dirs(&state.shared, dirs);
}

#[tauri::command]
async fn scan_apps() -> Vec<native::apps::App> {
    native::apps::scan()
}

#[tauri::command]
fn launch(app: AppHandle, state: State<AppState>, kind: String, target: String, workdir: Option<String>, is_app: Option<bool>) -> bool {
    let ok = match kind.as_str() {
        "uri" => native::launch::open(&target, None, None),
        "exe" => {
            let dir = workdir.or_else(|| {
                std::path::Path::new(&target).parent().map(|p| p.to_string_lossy().into_owned())
            });
            native::launch::open(&target, None, dir.as_deref())
        }
        "appid" => native::launch::apps_folder(&target),
        _ => false,
    };
    if ok {
        state.shared.prev_fg.store(0, Ordering::SeqCst);
        state.shared.game_hwnd.store(0, Ordering::SeqCst);
        if is_app.unwrap_or(false) {
            fullscreen_next_app(&app);
        }
    }
    ok
}

/// After opening an app, waits for its window to come to the front and makes it fill the screen
/// with no title bar. The controller then works as a mouse in it.
fn fullscreen_next_app(app: &AppHandle) {
    let app = app.clone();
    let s = shared(&app);
    if !s.fullscreen_apps.load(Ordering::SeqCst) {
        return;
    }
    let ours = s.our_hwnd.load(Ordering::SeqCst);
    let start_fg = native::window::foreground();
    std::thread::spawn(move || {
        let mut done: Vec<isize> = Vec::new();
        let start = std::time::Instant::now();
        let mut last_hit: Option<std::time::Instant> = None;
        while start.elapsed() < Duration::from_secs(25) {
            std::thread::sleep(Duration::from_millis(300));
            if let Some(t) = last_hit {
                if t.elapsed() > Duration::from_secs(4) {
                    break;
                }
            }
            let fg = native::window::foreground();
            if fg == ours || fg == start_fg || done.contains(&fg) || !native::window::is_app_window(fg) {
                continue;
            }
            // give the window a moment to finish appearing
            std::thread::sleep(Duration::from_millis(500));
            if native::window::make_borderless_fullscreen(fg) {
                done.push(fg);
                if let Ok(mut v) = s.app_hwnds.lock() {
                    v.retain(|h| native::window::exists(*h));
                    if !v.contains(&fg) {
                        v.push(fg);
                    }
                }
                if last_hit.is_none() {
                    let (a, h) = (app.clone(), fg);
                    std::thread::spawn(move || {
                        std::thread::sleep(Duration::from_millis(900));
                        show_hint(&a, h);
                    });
                }
                last_hit = Some(std::time::Instant::now());
            }
        }
    });
}

#[tauri::command]
fn set_fullscreen_apps(state: State<AppState>, on: bool) {
    state.shared.fullscreen_apps.store(on, Ordering::SeqCst);
}

#[tauri::command]
fn set_taskbar_autohide(on: bool) {
    native::window::TB_AUTOHIDE.store(on, Ordering::SeqCst);
    if !on {
        native::window::set_taskbar(false); // puts the user's own setting back
    }
}

#[tauri::command]
async fn downloads() -> Vec<native::games::Download> {
    native::games::downloads()
}

#[tauri::command]
fn open_url(url: String) -> bool {
    native::launch::open(&url, None, None)
}

#[tauri::command]
fn open_folder(path: String) -> bool {
    native::launch::open("explorer.exe", Some(&format!("\"{path}\"")), None)
}

#[tauri::command]
async fn pick_exe(app: AppHandle) -> Option<String> {
    app.dialog()
        .file()
        .set_title("Add a game")
        .add_filter("Games and shortcuts", &["exe", "lnk", "url", "bat"])
        .blocking_pick_file()
        .map(|p| p.to_string())
}

// ---------- console / game / desktop ----------

#[tauri::command]
fn set_mode(state: State<AppState>, mode: String) {
    let m = match mode.as_str() {
        "game" => MODE_GAME,
        "desktop" => MODE_DESKTOP,
        _ => MODE_CONSOLE,
    };
    state.shared.mode.store(m, Ordering::SeqCst);
}

#[tauri::command]
fn go_desktop(app: AppHandle) {
    show_taskbar();
    if let Some(w) = app.get_webview_window("main") {
        let _ = w.set_fullscreen(false);
        let _ = w.minimize();
    }
}

#[tauri::command]
fn resume_game(app: AppHandle, state: State<AppState>) -> bool {
    let h = target_window(&state.shared);
    if h == 0 {
        return false;
    }
    if let Some(w) = app.get_webview_window("main") {
        let _ = w.minimize();
    }
    native::window::focus(h);
    true
}

#[tauri::command]
fn quit_game(state: State<AppState>) -> bool {
    let h = target_window(&state.shared);
    state.shared.prev_fg.store(0, Ordering::SeqCst);
    state.shared.game_hwnd.store(0, Ordering::SeqCst);
    native::window::close(h)
}

#[tauri::command]
async fn record_clip(app: AppHandle) -> bool {
    let h = target_window(&shared(&app));
    if h == 0 {
        return false;
    }
    if let Some(w) = app.get_webview_window("main") {
        let _ = w.minimize();
    }
    native::window::focus(h);
    std::thread::sleep(Duration::from_millis(600));
    native::keys::record_clip();
    true
}

#[tauri::command]
fn set_cursor(state: State<AppState>, speed: u32, left_stick: bool) {
    state.shared.cursor_speed.store(speed.clamp(25, 300), Ordering::SeqCst);
    state.shared.left_stick_mouse.store(left_stick, Ordering::SeqCst);
}

// ---------- music ----------

#[tauri::command]
async fn media_info(art: bool) -> Option<native::winrt::MediaInfo> {
    native::winrt::now_playing(art).or_else(|| {
        native::media::now_playing().filter(|n| !n.title.is_empty()).map(|n| native::winrt::MediaInfo {
            title: n.title,
            artist: n.artist,
            source: n.source,
            playing: n.playing,
            ..Default::default()
        })
    })
}

#[tauri::command]
async fn media_control(cmd: String) -> bool {
    native::winrt::control(&cmd) || native::media::key(&cmd)
}

#[tauri::command]
async fn get_volume() -> Option<(u32, bool)> {
    native::winrt::get_volume()
}

#[tauri::command]
async fn set_volume(percent: u32) -> bool {
    native::winrt::set_volume(percent) || {
        native::media::key(if percent > 50 { "vol_up" } else { "vol_down" });
        false
    }
}

/// Waits (up to 5 minutes) for Spotify to send the browser back to us after sign-in.
#[tauri::command]
fn spotify_listen(app: AppHandle, port: u16) -> bool {
    let listener = match std::net::TcpListener::bind(("127.0.0.1", port)) {
        Ok(l) => l,
        // Already listening from an earlier attempt; that listener will answer.
        Err(_) => return true,
    };
    std::thread::spawn(move || {
        let _ = listener.set_nonblocking(true);
        let deadline = std::time::Instant::now() + Duration::from_secs(300);
        while std::time::Instant::now() < deadline {
            let Ok((mut s, _)) = listener.accept() else {
                std::thread::sleep(Duration::from_millis(150));
                continue;
            };
            let _ = s.set_nonblocking(false);
            let _ = s.set_read_timeout(Some(Duration::from_secs(5)));
            let mut buf = [0u8; 8192];
            let n = s.read(&mut buf).unwrap_or(0);
            let req = String::from_utf8_lossy(&buf[..n]).to_string();
            let path = req.lines().next().unwrap_or("").split_whitespace().nth(1).unwrap_or("").to_string();
            if !path.starts_with("/callback") {
                let _ = s.write_all(b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
                continue;
            }
            let query = path.split_once('?').map(|x| x.1).unwrap_or("");
            let (mut code, mut st, mut err) = (String::new(), String::new(), String::new());
            for kv in query.split('&') {
                if let Some((k, v)) = kv.split_once('=') {
                    match k {
                        "code" => code = v.to_string(),
                        "state" => st = v.to_string(),
                        "error" => err = v.to_string(),
                        _ => {}
                    }
                }
            }
            let msg = if code.is_empty() {
                "Spotify didn't connect. Close this tab and try again from CouchMode."
            } else {
                "Spotify is connected. You can close this tab and go back to CouchMode."
            };
            let html = format!(
                "<!doctype html><meta charset=utf-8><title>CouchMode</title><body style=\"margin:0;font:18px system-ui,sans-serif;background:#05070d;color:#fff;display:grid;place-items:center;height:100vh\"><p>{msg}</p></body>"
            );
            let _ = s.write_all(
                format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                    html.len(),
                    html
                )
                .as_bytes(),
            );
            let _ = app.emit("spotify_code", serde_json::json!({ "code": code, "state": st, "error": err }));
            bring_front(&app);
            break;
        }
    });
    true
}

// ---------- TV & power ----------

#[tauri::command]
async fn set_power(mode: String) -> bool {
    native::power::set_mode(&mode)
}

#[tauri::command]
async fn set_brightness(value: u32) -> bool {
    native::power::set_brightness(value)
}

#[tauri::command]
async fn get_brightness() -> Option<u32> {
    native::power::get_brightness()
}

#[tauri::command]
fn display_modes() -> native::display::Modes {
    native::display::modes()
}

#[tauri::command]
fn set_display(w: u32, h: u32, hz: u32) -> bool {
    native::display::set(w, h, hz)
}

#[tauri::command]
fn stats(state: State<AppState>) -> native::stats::Sample {
    state.stats.lock().unwrap().sample()
}

// ---------- startup ----------

#[tauri::command]
fn autostart_get(app: AppHandle) -> bool {
    app.autolaunch().is_enabled().unwrap_or(false)
}

#[tauri::command]
fn autostart_set(app: AppHandle, on: bool) -> bool {
    let a = app.autolaunch();
    if on {
        native::reg::remove_startup_delay();
        a.enable().is_ok()
    } else {
        a.disable().is_ok()
    }
}

#[tauri::command]
fn open_keyboard(app: AppHandle) {
    show_osk(&app);
}

// ---------- power, connectivity, artwork, home screen ----------

#[tauri::command]
async fn power_action(what: String) -> bool {
    native::power::action(&what)
}

#[tauri::command]
async fn wifi_list(scan: bool) -> Vec<native::wifi::Network> {
    if scan && native::wifi::scan() {
        std::thread::sleep(Duration::from_millis(3500));
    }
    native::wifi::networks()
}

#[tauri::command]
async fn wifi_connect(ssid: String, password: Option<String>) -> Result<(), String> {
    native::wifi::connect(&ssid, password.as_deref().filter(|p| !p.is_empty()))
}

#[tauri::command]
async fn wifi_disconnect() -> bool {
    native::wifi::disconnect()
}

#[tauri::command]
async fn radio_get(kind: String) -> Option<bool> {
    native::winrt::radio(&kind)
}

#[tauri::command]
async fn radio_set(kind: String, on: bool) -> bool {
    native::winrt::set_radio(&kind, on)
}

#[tauri::command]
async fn bt_list(scan: bool) -> Vec<native::bluetooth::Device> {
    native::bluetooth::devices(scan)
}

#[tauri::command]
async fn bt_pair(address: String) -> Result<(), String> {
    native::bluetooth::pair(&address)
}

#[tauri::command]
async fn bt_connect(address: String) -> bool {
    native::bluetooth::connect(&address)
}

#[tauri::command]
async fn bt_disconnect(address: String) -> bool {
    native::bluetooth::disconnect(&address)
}

#[tauri::command]
async fn bt_forget(address: String) -> bool {
    native::bluetooth::forget(&address)
}

#[tauri::command]
async fn art_steam(appid: String) -> native::art::Art {
    native::art::steam(&appid)
}

/// Finds a game on the Steam store by name and returns its id, name and official artwork.
#[tauri::command]
async fn art_steam_find(name: String) -> Option<serde_json::Value> {
    let m = native::art::steam_find(&name)?;
    let art = native::art::steam(&m.id.to_string());
    Some(serde_json::json!({ "appid": m.id, "name": m.name, "art": art }))
}

#[tauri::command]
async fn art_steam_search(query: String) -> Vec<native::art::Match> {
    native::art::steam_search(&query)
}

#[tauri::command]
async fn art_epic(item: String) -> Option<native::art::Art> {
    native::art::epic(&item)
}

#[tauri::command]
fn set_typing(state: State<AppState>, on: bool) {
    state.shared.typing.store(on, Ordering::SeqCst);
}

#[tauri::command]
async fn art_sgdb(key: String, name: String, appid: Option<String>) -> Result<native::art::Art, String> {
    native::art::steamgriddb(&key, &name, appid.as_deref())
}

/// Home-screen mode: the console behaves like the desktop itself (no taskbar button,
/// not in Alt+Tab, sits behind apps you open) instead of being one more window.
#[tauri::command]
fn set_home_screen(app: AppHandle, on: bool) {
    if let Some(w) = app.get_webview_window("main") {
        let _ = w.set_skip_taskbar(on);
    }
    native::window::set_home_screen(shared(&app).our_hwnd.load(Ordering::SeqCst), on);
}

// ---------- app switcher ----------

fn sw_emit(app: &AppHandle) {
    let st = app.state::<AppState>();
    let list = st.sw.lock().unwrap().clone();
    let sel = st.sw_sel.load(Ordering::SeqCst);
    let _ = app.emit_to("switcher", "sw-state", serde_json::json!({ "list": list, "sel": sel }));
}

fn sw_open(app: &AppHandle) {
    let s = shared(app);
    if s.switcher_open.swap(true, Ordering::SeqCst) {
        return;
    }
    hide_osk(app);
    let st = app.state::<AppState>();
    let sw_h = st.sw_hwnd.load(Ordering::SeqCst);
    let ours = s.our_hwnd.load(Ordering::SeqCst);
    let mut list = native::capture::windows(&[sw_h, s.osk_hwnd.load(Ordering::SeqCst)]);
    // The console itself is hidden from Alt+Tab in home-screen mode; keep it in our switcher.
    if native::window::is_visible(ours) && !list.iter().any(|w| w.hwnd == ours) {
        let fg = native::window::foreground();
        let pos = if fg == ours { 0 } else { list.len().min(1) };
        list.insert(pos, native::capture::Win { hwnd: ours, title: "CouchMode".into(), process: "CouchMode.exe".into(), icon: None });
    }
    let sel = if list.len() > 1 { 1 } else { 0 };
    *st.sw.lock().unwrap() = list.clone();
    st.sw_sel.store(sel, Ordering::SeqCst);
    if let Some(w) = app.get_webview_window("switcher") {
        let (mx, my, mw, mh) = native::window::monitor_rect(native::window::foreground());
        let _ = w.set_size(PhysicalSize::new(mw as u32, mh as u32));
        let _ = w.set_position(PhysicalPosition::new(mx, my));
    }
    native::window::show_no_activate(sw_h);
    sw_emit(app);
    let app2 = app.clone();
    std::thread::spawn(move || {
        for w in list {
            let icon = if w.hwnd == ours { None } else { native::capture::window_icon(w.hwnd) };
            let thumb = native::capture::window_thumb(w.hwnd, 360);
            let _ = app2.emit_to("switcher", "sw-item", serde_json::json!({ "hwnd": w.hwnd, "icon": icon, "thumb": thumb }));
        }
    });
}

fn sw_close(app: &AppHandle) {
    let st = app.state::<AppState>();
    shared(app).switcher_open.store(false, Ordering::SeqCst);
    native::window::hide(st.sw_hwnd.load(Ordering::SeqCst));
}

fn sw_key(app: &AppHandle, key: &str) {
    let st = app.state::<AppState>();
    match key {
        "open" => sw_open(app),
        "cancel" => sw_close(app),
        "commit" => {
            let list = st.sw.lock().unwrap().clone();
            let sel = st.sw_sel.load(Ordering::SeqCst);
            sw_close(app);
            if let Some(w) = list.get(sel) {
                if w.hwnd == shared(app).our_hwnd.load(Ordering::SeqCst) {
                    bring_front(app);
                } else {
                    native::window::focus(w.hwnd);
                }
            }
        }
        "X" => {
            let mut list = st.sw.lock().unwrap();
            let sel = st.sw_sel.load(Ordering::SeqCst);
            let ours = shared(app).our_hwnd.load(Ordering::SeqCst);
            if let Some(w) = list.get(sel).cloned() {
                if w.hwnd != ours && native::window::close(w.hwnd) {
                    list.remove(sel);
                    st.sw_sel.store(sel.min(list.len().saturating_sub(1)), Ordering::SeqCst);
                }
            }
            drop(list);
            sw_emit(app);
        }
        k => {
            let n = st.sw.lock().unwrap().len().max(1);
            let sel = st.sw_sel.load(Ordering::SeqCst);
            let next = match k {
                "Left" | "Up" | "LB" => (sel + n - 1) % n,
                _ => (sel + 1) % n,
            };
            st.sw_sel.store(next, Ordering::SeqCst);
            sw_emit(app);
        }
    }
}

#[tauri::command]
fn switcher_pick(app: AppHandle, index: usize) {
    app.state::<AppState>().sw_sel.store(index, Ordering::SeqCst);
    sw_key(&app, "commit");
}

#[tauri::command]
fn switcher_open(app: AppHandle) {
    sw_open(&app);
}

// ---------- extra buttons, controller test ----------

fn run_action(app: &AppHandle, action: &str) {
    match action {
        "switcher" => {
            if shared(app).switcher_open.load(Ordering::SeqCst) {
                sw_key(app, "commit")
            } else {
                sw_open(app)
            }
        }
        "quickmenu" => handle_pad(app, PadEvent::Guide),
        "home" => handle_pad(app, PadEvent::Desktop("home")),
        "desktop" => {
            hide_overlay(app);
            show_taskbar();
            if let Some(w) = app.get_webview_window("main") {
                let _ = w.minimize();
            }
        }
        "keyboard" => handle_pad(app, PadEvent::Desktop("keyboard")),
        "screenshot" => native::keys::screenshot(),
        "record" => native::keys::record_clip(),
        "mute" => {
            native::media::key("mute");
        }
        "playpause" => {
            if !native::winrt::control("play_pause") {
                native::media::key("play_pause");
            }
        }
        _ => {}
    }
}

#[tauri::command]
fn controller_debug() -> serde_json::Value {
    serde_json::json!({ "xinput": native::input::xinput_snapshot(), "raw": native::winrt::raw_pads() })
}

#[tauri::command]
fn set_extra_buttons(state: State<AppState>, map: Vec<(usize, String)>) {
    *state.shared.extra.lock().unwrap() = map;
}

// ---------- updates ----------

#[tauri::command]
async fn update_check() -> Result<serde_json::Value, String> {
    let r = native::update::latest()?;
    Ok(serde_json::json!({ "current": BUILD, "latest": r, "newer": r.build > BUILD }))
}

#[tauri::command]
async fn update_install(app: AppHandle, url: String) -> Result<(), String> {
    let a2 = app.clone();
    let path = native::update::download(&url, move |done, total| {
        let _ = a2.emit_to("main", "update-progress", serde_json::json!({ "done": done, "total": total }));
    })?;
    native::update::install_and_restart(&path)?;
    std::thread::sleep(Duration::from_millis(400));
    app.exit(0);
    Ok(())
}

#[tauri::command]
fn app_build() -> u32 {
    BUILD
}

// ---------- icons, web apps, artwork picking, tray ----------

#[tauri::command]
async fn app_icon(app_id: String) -> Option<String> {
    native::winrt::shell_icon(&format!("shell:AppsFolder\\{app_id}"), 128)
}

#[tauri::command]
async fn file_icon(path: String) -> Option<String> {
    native::winrt::shell_icon(&path, 128)
}

/// The blank "unknown file" picture Windows gives things it has no icon for, so the UI can
/// tell a real app icon from it.
#[tauri::command]
async fn generic_icon() -> Option<String> {
    let p = std::env::temp_dir().join("console-mode-icon-probe.cmunknown");
    let _ = std::fs::write(&p, b"");
    native::winrt::shell_icon(&p.to_string_lossy(), 128)
}

/// Picks a folder of sounds.
#[tauri::command]
async fn pick_folder(app: AppHandle) -> Option<String> {
    app.dialog().file().set_title("Choose your sound folder").blocking_pick_folder().map(|p| p.to_string())
}

/// Saves a settings backup file the user picks.
#[tauri::command]
async fn backup_save(app: AppHandle, text: String) -> Result<bool, String> {
    let Some(p) = app
        .dialog()
        .file()
        .set_title("Save CouchMode settings")
        .set_file_name("CouchMode settings.json")
        .add_filter("Settings backup", &["json"])
        .blocking_save_file()
    else {
        return Ok(false);
    };
    let path = p.into_path().map_err(|e| e.to_string())?;
    std::fs::write(path, text).map_err(|e| e.to_string())?;
    Ok(true)
}

/// A copy of the settings kept outside the app's data folder, so they survive a
/// reinstall or the move from Console Mode to CouchMode.
fn auto_backup_path() -> std::path::PathBuf {
    let base = std::env::var_os("LOCALAPPDATA").map(std::path::PathBuf::from).unwrap_or_else(std::env::temp_dir);
    base.join("CouchMode-settings-backup.json")
}

#[tauri::command]
async fn auto_backup(text: String) -> bool {
    std::fs::write(auto_backup_path(), text).is_ok()
}

#[tauri::command]
async fn auto_backup_read() -> Option<String> {
    std::fs::read_to_string(auto_backup_path()).ok()
}

/// Choices made in the CouchMode setup app, written to the registry before the first start.
/// Read once, then removed. {startup, pinpad} as 0/1, missing when setup didn't ask.
#[tauri::command]
fn setup_options(app: AppHandle) -> serde_json::Value {
    let root = native::reg::HKEY_CURRENT_USER;
    let key = "Software\\CouchMode\\Setup";
    let startup = native::reg::read_dword(root, key, "Startup");
    let pinpad = native::reg::read_dword(root, key, "PinPad");
    if let Some(on) = startup {
        let a = app.autolaunch();
        let _ = if on == 1 { native::reg::remove_startup_delay(); a.enable() } else { a.disable() };
    }
    native::reg::delete_value(root, key, "Startup");
    native::reg::delete_value(root, key, "PinPad");
    serde_json::json!({ "startup": startup, "pinpad": pinpad })
}

/// One-time move from the old "Console Mode" install: keeps start-with-Windows on for the
/// new app, then quietly uninstalls the old one (its settings are kept: same app data).
#[tauri::command]
fn migrate_old(app: AppHandle) -> bool {
    let root = native::reg::HKEY_CURRENT_USER;
    let run = "Software\\Microsoft\\Windows\\CurrentVersion\\Run";
    if native::reg::read_str(root, run, "Console Mode").is_some() {
        native::reg::delete_value(root, run, "Console Mode");
        native::reg::remove_startup_delay();
        let _ = app.autolaunch().enable();
    }
    let script = r#"$ErrorActionPreference = 'SilentlyContinue'
Start-Sleep -Seconds 6
$base = 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall'
foreach ($k in Get-ChildItem $base) {
  $p = Get-ItemProperty $k.PSPath
  if ($p.DisplayName -ne 'Console Mode') { continue }
  $u = ($p.UninstallString -replace '"', '')
  $dir = $p.InstallLocation
  if (-not $dir) { $dir = Split-Path $u }
  $dir = $dir.TrimEnd('\') + '\'
  Get-Process | Where-Object { $_.Path -and $_.Path.StartsWith($dir, 'OrdinalIgnoreCase') } | Stop-Process -Force
  Start-Sleep -Milliseconds 800
  if (Test-Path $u) { Start-Process -FilePath $u -ArgumentList '/S' -Wait }
}
"#;
    let path = std::env::temp_dir().join("CouchMode-migrate.ps1");
    if std::fs::write(&path, script).is_err() {
        return false;
    }
    let mut cmd = std::process::Command::new("powershell.exe");
    cmd.args(["-NoProfile", "-WindowStyle", "Hidden", "-ExecutionPolicy", "Bypass", "-File"]).arg(&path);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000 | 0x0000_0200);
    }
    cmd.spawn().is_ok()
}

/// Reads a settings backup file the user picks.
#[tauri::command]
async fn backup_open(app: AppHandle) -> Result<Option<String>, String> {
    let Some(p) = app
        .dialog()
        .file()
        .set_title("Restore CouchMode settings")
        .add_filter("Settings backup", &["json"])
        .blocking_pick_file()
    else {
        return Ok(None);
    };
    let path = p.into_path().map_err(|e| e.to_string())?;
    std::fs::read_to_string(path).map(Some).map_err(|e| e.to_string())
}

/// Connected controller: { level: 0-3 or null, kind } or null when none is connected.
#[tauri::command]
async fn pad_battery() -> Option<serde_json::Value> {
    native::input::pad_battery().map(|(l, k)| serde_json::json!({ "level": l, "kind": k }))
}

/// PC battery (laptops); null on PCs without one.
#[tauri::command]
async fn pc_battery() -> Option<native::window::PcBattery> {
    native::window::pc_battery()
}

/// A QR code for a link, as SVG.
#[tauri::command]
fn qr_svg(text: String) -> Option<String> {
    native::qr::svg(&text)
}

/// Audio files in a folder (name, full path).
#[tauri::command]
async fn list_sounds(folder: String) -> Vec<(String, String)> {
    let mut out = Vec::new();
    if let Ok(rd) = std::fs::read_dir(&folder) {
        for e in rd.flatten() {
            let p = e.path();
            let ext = p.extension().and_then(|x| x.to_str()).unwrap_or("").to_lowercase();
            if ["mp3", "wav", "ogg", "m4a", "aac", "flac", "opus", "webm"].contains(&ext.as_str()) {
                out.push((e.file_name().to_string_lossy().to_string(), p.to_string_lossy().to_string()));
            }
        }
    }
    out.sort();
    out
}

/// Icon of the app that is playing media (by its Windows app id).
#[tauri::command]
async fn source_icon(app_id: String) -> Option<String> {
    if let Some(i) = native::winrt::shell_icon(&format!("shell:AppsFolder\\{app_id}"), 96) {
        return Some(i);
    }
    let want = app_id.to_lowercase();
    let want = if want.ends_with(".exe") { want } else { format!("{want}.exe") };
    let alias = match want.as_str() {
        "msedge.exe" | "microsoftedge.exe" => "msedge.exe".to_string(),
        w => w.to_string(),
    };
    for w in native::capture::windows(&[]) {
        if w.process == alias {
            if let Some(p) = native::window::process_path(w.hwnd) {
                if let Some(i) = native::winrt::shell_icon(&p, 96) {
                    return Some(i);
                }
            }
            return native::capture::window_icon(w.hwnd);
        }
    }
    None
}

#[tauri::command]
fn open_webapp(app: AppHandle, url: String, fullscreen: bool) -> bool {
    let ok = native::webapp::open(&url, fullscreen);
    if ok {
        fullscreen_next_app(&app);
    }
    ok
}

#[tauri::command]
async fn art_search(key: String, query: String) -> Result<Vec<native::art::Match>, String> {
    native::art::search(&key, &query)
}

#[tauri::command]
async fn art_images(key: String, id: i64, kind: String) -> Result<Vec<native::art::Image>, String> {
    native::art::images(&key, id, &kind)
}

#[tauri::command]
async fn pick_image(app: AppHandle) -> Option<String> {
    app.dialog()
        .file()
        .set_title("Choose an image")
        .add_filter("Images", &["png", "jpg", "jpeg", "webp", "gif"])
        .blocking_pick_file()
        .map(|p| p.to_string())
}

/// Closes the console but keeps Console Mode running in the system tray:
/// the controller pointer, keyboard and Guide-to-reopen keep working.
#[tauri::command]
fn hide_to_tray(app: AppHandle) {
    show_taskbar();
    if let Some(w) = app.get_webview_window("main") {
        let _ = w.set_fullscreen(false);
        let _ = w.hide();
    }
}

#[tauri::command]
fn exit_app(app: AppHandle) {
    show_taskbar();
    app.exit(0);
}

// ---------- quick menu over games and apps ----------

fn hide_overlay(app: &AppHandle) {
    let s = shared(app);
    if s.overlay_open.swap(false, Ordering::SeqCst) {
        if let Some(w) = app.get_webview_window("overlay") {
            let _ = w.hide();
        }
    }
}

fn open_overlay(app: &AppHandle, target: isize) {
    let s = shared(app);
    hide_osk(app);
    s.prev_fg.store(target, Ordering::SeqCst);
    OV_SESSION.store(target, Ordering::SeqCst);
    let Some(w) = app.get_webview_window("overlay") else { return };
    let (x, y, wd, ht) = native::window::monitor_rect(target);
    let _ = w.set_position(PhysicalPosition::new(x, y));
    let _ = w.set_size(PhysicalSize::new(wd as u32, ht as u32));
    s.overlay_open.store(true, Ordering::SeqCst);
    s.mode.store(MODE_CONSOLE, Ordering::SeqCst);
    let _ = w.set_ignore_cursor_events(false);
    let _ = w.show();
    let _ = w.set_always_on_top(true);
    native::window::focus(s.overlay_hwnd.load(Ordering::SeqCst));
    let _ = w.set_focus();
    let title = native::window::title(target);
    let process = native::window::process_name(target);
    let is_app = s.app_hwnds.lock().map(|v| v.contains(&target)).unwrap_or(false) || !native::window::is_fullscreen(target);
    let _ = app.emit_to("overlay", "overlay-open", serde_json::json!({ "title": title, "process": process, "app": is_app, "icon": native::capture::window_icon(target) }));
}

#[tauri::command]
fn overlay_close(app: AppHandle) {
    let s = shared(&app);
    let h = target_window(&s);
    // give the app focus *before* the overlay goes away, so Windows doesn't hand
    // focus (and the controller) to the launcher underneath
    if h != 0 {
        native::window::focus(h);
    }
    hide_overlay(&app);
    if h != 0 {
        std::thread::spawn(move || {
            for _ in 0..6 {
                native::window::focus(h);
                std::thread::sleep(Duration::from_millis(120));
                if native::window::foreground() == h {
                    break;
                }
            }
        });
    }
}

/// A small card over a just-opened app showing the controller's media buttons.
/// The overlay window shows it without taking focus or clicks.
fn show_hint(app: &AppHandle, target: isize) {
    let s = shared(app);
    if s.overlay_open.load(Ordering::SeqCst) {
        return;
    }
    let Some(w) = app.get_webview_window("overlay") else { return };
    let (x, y, wd, ht) = native::window::monitor_rect(target);
    let _ = w.set_position(PhysicalPosition::new(x, y));
    let _ = w.set_size(PhysicalSize::new(wd as u32, ht as u32));
    let _ = w.set_ignore_cursor_events(true);
    native::window::show_no_activate(s.overlay_hwnd.load(Ordering::SeqCst));
    let _ = app.emit_to("overlay", "overlay-hint", ());
}

#[tauri::command]
fn overlay_hint_done(app: AppHandle) {
    let s = shared(&app);
    if !s.overlay_open.load(Ordering::SeqCst) {
        if let Some(w) = app.get_webview_window("overlay") {
            let _ = w.hide();
        }
    }
}

#[tauri::command]
fn overlay_home(app: AppHandle) {
    hide_overlay(&app);
    bring_front(&app);
    let _ = app.emit_to("main", "home", ());
}

#[tauri::command]
fn overlay_desktop(app: AppHandle) {
    run_action(&app, "desktop");
}

#[tauri::command]
fn overlay_quit(app: AppHandle) -> bool {
    let s = shared(&app);
    let h = target_window(&s);
    s.prev_fg.store(0, Ordering::SeqCst);
    s.game_hwnd.store(0, Ordering::SeqCst);
    let ok = native::window::close(h);
    hide_overlay(&app);
    bring_front(&app);
    let _ = app.emit_to("main", "home", ());
    ok
}

fn handle_pad(app: &AppHandle, ev: PadEvent) {
    match ev {
        PadEvent::Guide => {
            let s = shared(app);
            if s.overlay_open.load(Ordering::SeqCst) {
                let _ = app.emit_to("overlay", "guide", ());
                return;
            }
            let fg = native::window::foreground();
            let ours = s.our_hwnd.load(Ordering::SeqCst);
            let over_something = fg != 0
                && fg != ours
                && fg != s.osk_hwnd.load(Ordering::SeqCst)
                && !native::window::is_shell(fg)
                && native::window::is_app_window(fg);
            let session = OV_SESSION.load(Ordering::SeqCst);
            if over_something {
                open_overlay(app, fg);
            } else if (fg == ours || fg == 0 || native::window::is_shell(fg))
                && session != 0
                && native::window::exists(session)
            {
                // the launcher came up by accident over the app: go back to the quick menu
                open_overlay(app, session);
            } else {
                bring_front(app);
                let _ = app.emit_to("main", "guide", ());
            }
        }
        PadEvent::Desktop("home") => {
            bring_front(app);
            let _ = app.emit_to("main", "home", ());
        }
        PadEvent::Desktop(_) => {
            if shared(app).osk_open.load(Ordering::SeqCst) {
                hide_osk(app);
            } else {
                show_osk(app);
            }
        }
        PadEvent::Osk(b) => {
            let _ = app.emit_to("osk", "osk-pad", b);
        }
        PadEvent::Clicked => {
            let app = app.clone();
            let (x, y) = native::window::cursor_pos();
            std::thread::spawn(move || {
                std::thread::sleep(Duration::from_millis(250));
                let s = shared(&app);
                if !s.osk_open.load(Ordering::SeqCst)
                    && s.mode.load(Ordering::SeqCst) == MODE_DESKTOP
                    && native::winrt::focused_is_text(x, y)
                {
                    show_osk(&app);
                }
            });
        }
        PadEvent::Switcher(k) => sw_key(app, k),
        PadEvent::Extra(a) => run_action(app, &a),
        PadEvent::GameEnded => {
            let _ = app.emit_to("main", "game_ended", ());
        }
        PadEvent::Button(b) => {
            if shared(app).overlay_open.load(Ordering::SeqCst) {
                let _ = app.emit_to("overlay", "pad", b);
            } else {
                let _ = app.emit_to("main", "pad", b);
            }
        }
        PadEvent::Status(c) => {
            let _ = app.emit("padstatus", c);
        }
    }
}

fn main() {
    let prev_hook = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        show_taskbar();
        prev_hook(info);
    }));
    let shared_state = Arc::new(Shared::default());
    let setup_shared = shared_state.clone();

    tauri::Builder::default()
        .plugin(tauri_plugin_single_instance::init(|app, _args, _cwd| bring_front(app)))
        .plugin(tauri_plugin_autostart::init(MacosLauncher::LaunchAgent, Some(vec!["--autostart"])))
        .plugin(tauri_plugin_dialog::init())
        .manage(AppState {
            shared: shared_state,
            stats: Mutex::new(native::stats::Stats::new()),
            sw: Mutex::new(Vec::new()),
            sw_sel: AtomicUsize::new(0),
            sw_hwnd: std::sync::atomic::AtomicIsize::new(0),
        })
        .setup(move |app| {
            #[cfg(windows)]
            if let Some(w) = app.get_webview_window("main") {
                if let Ok(h) = w.hwnd() {
                    setup_shared.our_hwnd.store(h.0 as isize, Ordering::SeqCst);
                }
            }

            // The on-screen keyboard lives in its own window that never takes focus,
            // so typed keys go to the app underneath.
            let osk = WebviewWindowBuilder::new(app, "osk", WebviewUrl::App("osk.html".into()))
                .title("Keyboard")
                .additional_browser_args(BROWSER_ARGS)
                .decorations(false)
                .always_on_top(true)
                .skip_taskbar(true)
                .resizable(false)
                .focused(false)
                .visible(false)
                .inner_size(1280.0, 340.0)
                .build()?;
            #[cfg(windows)]
            if let Ok(h) = osk.hwnd() {
                let h = h.0 as isize;
                native::window::make_no_activate(h);
                setup_shared.osk_hwnd.store(h, Ordering::SeqCst);
            }
            let _ = osk;

            // The app switcher: a see-through, never-focused window over everything.
            let sw = WebviewWindowBuilder::new(app, "switcher", WebviewUrl::App("switcher.html".into()))
                .title("Switch apps")
                .additional_browser_args(BROWSER_ARGS)
                .decorations(false)
                .transparent(true)
                .always_on_top(true)
                .skip_taskbar(true)
                .resizable(false)
                .focused(false)
                .visible(false)
                .inner_size(1280.0, 720.0)
                .build()?;
            #[cfg(windows)]
            if let Ok(h) = sw.hwnd() {
                let h = h.0 as isize;
                native::window::make_no_activate(h);
                app.state::<AppState>().sw_hwnd.store(h, Ordering::SeqCst);
            }
            let _ = sw;

            // The quick menu that floats over games and apps: the same page in overlay mode.
            let ov = WebviewWindowBuilder::new(app, "overlay", WebviewUrl::App("index.html".into()))
                .title("Quick menu")
                .additional_browser_args(BROWSER_ARGS)
                .initialization_script("window.__CM_OVERLAY=true;")
                .decorations(false)
                .transparent(true)
                .always_on_top(true)
                .skip_taskbar(true)
                .resizable(false)
                .visible(false)
                .inner_size(1280.0, 720.0)
                .build()?;
            #[cfg(windows)]
            if let Ok(h) = ov.hwnd() {
                setup_shared.overlay_hwnd.store(h.0 as isize, Ordering::SeqCst);
            }
            let _ = ov;
            native::window::set_taskbar(false);

            // Tray icon: reopen the console, or quit completely.
            let open_i = MenuItem::with_id(app, "open", "Open CouchMode", true, None::<&str>)?;
            let quit_i = MenuItem::with_id(app, "quit", "Quit completely", true, None::<&str>)?;
            let tb_i = MenuItem::with_id(app, "taskbar", "Show taskbar", true, None::<&str>)?;
            let menu = Menu::with_items(app, &[&open_i, &tb_i, &quit_i])?;
            let mut tray = TrayIconBuilder::with_id("main")
                .tooltip("CouchMode")
                .menu(&menu)
                .show_menu_on_left_click(false)
                .on_menu_event(|app, e| match e.id.as_ref() {
                    "open" => bring_front(app),
                    "taskbar" => show_taskbar(),
                    "quit" => {
                        show_taskbar();
                        app.exit(0)
                    }
                    _ => {}
                })
                .on_tray_icon_event(|tray, e| {
                    if let TrayIconEvent::Click { button: MouseButton::Left, button_state: MouseButtonState::Up, .. } = e {
                        bring_front(tray.app_handle());
                    }
                });
            if let Some(icon) = app.default_window_icon() {
                tray = tray.icon(icon.clone());
            }
            tray.build(app)?;

            // Startup apps open sooner when Windows' startup delay is off.
            if app.autolaunch().is_enabled().unwrap_or(false) {
                native::reg::remove_startup_delay();
            }

            let handle = app.handle().clone();
            native::input::spawn(setup_shared.clone(), move |ev| handle_pad(&handle, ev));
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            set_game_dirs,
            scan_games,
            scan_apps,
            launch,
            open_url,
            open_folder,
            pick_exe,
            set_mode,
            go_desktop,
            resume_game,
            quit_game,
            record_clip,
            set_cursor,
            media_info,
            media_control,
            get_volume,
            set_volume,
            spotify_listen,
            set_power,
            set_brightness,
            get_brightness,
            display_modes,
            set_display,
            stats,
            autostart_get,
            autostart_set,
            open_keyboard,
            osk_key,
            osk_hide,
            power_action,
            wifi_list,
            wifi_connect,
            wifi_disconnect,
            radio_get,
            radio_set,
            bt_list,
            bt_pair,
            bt_connect,
            bt_disconnect,
            bt_forget,
            art_steam,
            art_steam_find,
            art_steam_search,
            art_epic,
            set_typing,
            file_icon,
            art_sgdb,
            set_home_screen,
            switcher_pick,
            switcher_open,
            controller_debug,
            set_extra_buttons,
            update_check,
            update_install,
            app_build,
            app_icon,
            source_icon,
            open_webapp,
            art_search,
            art_images,
            pick_image,
            hide_to_tray,
            exit_app,
            overlay_close,
            overlay_home,
            overlay_desktop,
            overlay_quit,
            set_fullscreen_apps,
            downloads,
            generic_icon,
            pick_folder,
            backup_save,
            auto_backup,
            auto_backup_read,
            setup_options,
            migrate_old,
            set_taskbar_autohide,
            backup_open,
            pad_battery,
            pc_battery,
            qr_svg,
            list_sounds,
            overlay_hint_done
        ])
        .build(tauri::generate_context!())
        .expect("error while running CouchMode")
        .run(|_app, e| {
            // Never leave the taskbar hidden behind us.
            if let tauri::RunEvent::Exit = e {
                show_taskbar();
            }
        });
}
