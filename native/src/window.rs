//! Window helpers: foreground, focus, closing, full-screen checks.

use crate::util::from_wide;
use std::mem::{size_of, zeroed};
use windows_sys::Win32::Foundation::{CloseHandle, HWND, POINT, RECT};
use windows_sys::Win32::Graphics::Gdi::{GetMonitorInfoW, MonitorFromWindow, MONITORINFO, MONITOR_DEFAULTTONEAREST};
use windows_sys::Win32::System::Threading::{
    OpenProcess, QueryFullProcessImageNameW, PROCESS_QUERY_LIMITED_INFORMATION,
};
use windows_sys::Win32::UI::WindowsAndMessaging::*;

fn hwnd(h: isize) -> HWND {
    h as HWND
}

pub fn foreground() -> isize {
    unsafe { GetForegroundWindow() as isize }
}

pub fn exists(h: isize) -> bool {
    h != 0 && unsafe { IsWindow(hwnd(h)) != 0 }
}

/// Brings a window to the front, restoring it if minimised.
pub fn focus(h: isize) {
    if !exists(h) {
        return;
    }
    unsafe {
        if IsIconic(hwnd(h)) != 0 {
            ShowWindow(hwnd(h), SW_RESTORE);
        }
        crate::keys::alt_nudge();
        SetForegroundWindow(hwnd(h));
    }
}

/// Politely asks a window to close (same as clicking its X).
pub fn close(h: isize) -> bool {
    if !exists(h) {
        return false;
    }
    unsafe { PostMessageW(hwnd(h), WM_CLOSE, 0, 0) != 0 }
}

/// Shows a window without taking focus away from the current app.
pub fn show_no_activate(h: isize) {
    if exists(h) {
        unsafe {
            ShowWindow(hwnd(h), SW_SHOWNOACTIVATE);
            SetWindowPos(hwnd(h), HWND_TOPMOST, 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE);
        }
    }
}

pub fn hide(h: isize) {
    if exists(h) {
        unsafe {
            ShowWindow(hwnd(h), SW_HIDE);
        }
    }
}

pub fn is_visible(h: isize) -> bool {
    exists(h) && unsafe { IsWindowVisible(hwnd(h)) != 0 }
}

/// Makes a window never take focus when shown or clicked (for the on-screen keyboard).
pub fn make_no_activate(h: isize) {
    if exists(h) {
        unsafe {
            let ex = GetWindowLongPtrW(hwnd(h), GWL_EXSTYLE);
            SetWindowLongPtrW(
                hwnd(h),
                GWL_EXSTYLE,
                ex | (WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW | WS_EX_TOPMOST) as isize,
            );
        }
    }
}

/// Lets a no-activate window take focus (true) or go back to never taking it (false).
pub fn set_activatable(h: isize, on: bool) {
    if exists(h) {
        unsafe {
            let ex = GetWindowLongPtrW(hwnd(h), GWL_EXSTYLE);
            let ex = if on { ex & !(WS_EX_NOACTIVATE as isize) } else { ex | WS_EX_NOACTIVATE as isize };
            SetWindowLongPtrW(hwnd(h), GWL_EXSTYLE, ex);
        }
    }
}

/// Programs that read the controller themselves even outside a game (the Rockstar
/// Games Launcher moves its own pointer with the left stick). While the keyboard is
/// open over one of these, the keyboard takes focus so the program stops listening.
pub fn reads_controller(h: isize) -> bool {
    process_path(h).map(|p| p.to_lowercase().contains("\\rockstar games\\")).unwrap_or(false)
}

/// Lower-case file name of the process that owns a window, e.g. "chrome.exe".
pub fn process_name(h: isize) -> String {
    if !exists(h) {
        return String::new();
    }
    unsafe {
        let mut pid = 0u32;
        GetWindowThreadProcessId(hwnd(h), &mut pid);
        process_name_of(pid)
    }
}

/// Full path of the program that owns a window.
pub fn process_path(h: isize) -> Option<String> {
    if !exists(h) {
        return None;
    }
    unsafe {
        let mut pid = 0u32;
        GetWindowThreadProcessId(hwnd(h), &mut pid);
        let ph = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
        if ph.is_null() {
            return None;
        }
        let mut buf = [0u16; 1024];
        let mut len = buf.len() as u32;
        let ok = QueryFullProcessImageNameW(ph, 0, buf.as_mut_ptr(), &mut len) != 0;
        CloseHandle(ph);
        ok.then(|| from_wide(&buf[..len as usize]))
    }
}

pub fn process_name_of(pid: u32) -> String {
    if pid == 0 {
        return String::new();
    }
    unsafe {
        let ph = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
        if ph.is_null() {
            return String::new();
        }
        let mut buf = [0u16; 1024];
        let mut len = buf.len() as u32;
        let ok = QueryFullProcessImageNameW(ph, 0, buf.as_mut_ptr(), &mut len) != 0;
        CloseHandle(ph);
        if !ok {
            return String::new();
        }
        let full = from_wide(&buf[..len as usize]);
        full.rsplit('\\').next().unwrap_or("").to_lowercase()
    }
}

/// True when the window covers its whole monitor (full-screen or borderless games).
pub fn is_fullscreen(h: isize) -> bool {
    if !exists(h) {
        return false;
    }
    unsafe {
        let mut r: RECT = zeroed();
        if GetWindowRect(hwnd(h), &mut r) == 0 {
            return false;
        }
        let mon = MonitorFromWindow(hwnd(h), MONITOR_DEFAULTTONEAREST);
        let mut mi: MONITORINFO = zeroed();
        mi.cbSize = size_of::<MONITORINFO>() as u32;
        if GetMonitorInfoW(mon, &mut mi) == 0 {
            return false;
        }
        let m = mi.rcMonitor;
        r.left <= m.left && r.top <= m.top && r.right >= m.right && r.bottom >= m.bottom
    }
}

/// A window with no title bar that fills most of its monitor: a borderless game
/// running at a lower resolution than the screen (common on 4K TVs).
pub fn is_borderless_large(h: isize) -> bool {
    if !exists(h) {
        return false;
    }
    unsafe {
        let style = GetWindowLongPtrW(hwnd(h), GWL_STYLE) as u32;
        if style & WS_CAPTION == WS_CAPTION || style & WS_THICKFRAME != 0 {
            return false;
        }
        let mut r: RECT = zeroed();
        if GetWindowRect(hwnd(h), &mut r) == 0 {
            return false;
        }
        let (_, _, mw, mh) = monitor_rect(h);
        let (w, hgt) = (r.right - r.left, r.bottom - r.top);
        mw > 0 && mh > 0 && w * 100 >= mw * 70 && hgt * 100 >= mh * 70
    }
}

/// Size and position of the monitor that holds the given window (or the primary one).
pub fn monitor_rect(h: isize) -> (i32, i32, i32, i32) {
    unsafe {
        let mon = MonitorFromWindow(hwnd(h), MONITOR_DEFAULTTONEAREST);
        let mut mi: MONITORINFO = zeroed();
        mi.cbSize = size_of::<MONITORINFO>() as u32;
        if GetMonitorInfoW(mon, &mut mi) == 0 {
            return (0, 0, 1920, 1080);
        }
        let m = mi.rcMonitor;
        (m.left, m.top, m.right - m.left, m.bottom - m.top)
    }
}

/// The desktop itself, the taskbar and other shell windows.
pub fn is_shell(h: isize) -> bool {
    if h == 0 {
        return true;
    }
    unsafe {
        let shell = GetShellWindow() as isize;
        let desk = GetDesktopWindow() as isize;
        if h == shell || h == desk {
            return true;
        }
        let mut cls = [0u16; 128];
        let n = GetClassNameW(hwnd(h), cls.as_mut_ptr(), cls.len() as i32);
        let c = from_wide(&cls[..n.max(0) as usize]);
        matches!(c.as_str(), "Progman" | "WorkerW" | "Shell_TrayWnd" | "Shell_SecondaryTrayWnd")
    }
}

/// Mouse pointer position in screen pixels.
pub fn cursor_pos() -> (i32, i32) {
    let mut p = POINT { x: 0, y: 0 };
    unsafe {
        GetCursorPos(&mut p);
    }
    (p.x, p.y)
}

/// Home-screen mode: hide from Alt+Tab and the taskbar, like a desktop rather than an app window.
pub fn set_home_screen(h: isize, on: bool) {
    if !exists(h) {
        return;
    }
    unsafe {
        let ex = GetWindowLongPtrW(hwnd(h), GWL_EXSTYLE);
        let tool = WS_EX_TOOLWINDOW as isize;
        let app = WS_EX_APPWINDOW as isize;
        let new = if on { (ex | tool) & !app } else { (ex & !tool) | app };
        if new != ex {
            SetWindowLongPtrW(hwnd(h), GWL_EXSTYLE, new);
            SetWindowPos(hwnd(h), 0 as HWND, 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE | SWP_FRAMECHANGED);
        }
    }
}

/// Puts a window behind every other window without minimising it.
pub fn send_to_back(h: isize) {
    if exists(h) {
        unsafe {
            SetWindowPos(hwnd(h), HWND_BOTTOM, 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE);
        }
    }
}

/// Window title text.
pub fn title(h: isize) -> String {
    if !exists(h) {
        return String::new();
    }
    unsafe {
        let mut buf = [0u16; 512];
        let n = GetWindowTextW(hwnd(h), buf.as_mut_ptr(), buf.len() as i32);
        from_wide(&buf[..n.max(0) as usize])
    }
}

/// Process id that owns a window.
pub fn pid(h: isize) -> u32 {
    let mut p = 0u32;
    if exists(h) {
        unsafe {
            GetWindowThreadProcessId(hwnd(h), &mut p);
        }
    }
    p
}

fn class_name(h: isize) -> String {
    unsafe {
        let mut cls = [0u16; 128];
        let n = GetClassNameW(hwnd(h), cls.as_mut_ptr(), cls.len() as i32);
        from_wide(&cls[..n.max(0) as usize])
    }
}

/// A normal app window: visible, top-level, has a title, isn't a tool or shell window.
pub fn is_app_window(h: isize) -> bool {
    if !exists(h) || is_shell(h) {
        return false;
    }
    unsafe {
        if IsWindowVisible(hwnd(h)) == 0 || !GetWindow(hwnd(h), GW_OWNER).is_null() {
            return false;
        }
        let ex = GetWindowLongPtrW(hwnd(h), GWL_EXSTYLE);
        if ex & WS_EX_TOOLWINDOW as isize != 0 {
            return false;
        }
    }
    !title(h).is_empty()
}

/// Makes an app fill its whole screen with no title bar, borders or minimise/close buttons.
/// Store apps (hosted in ApplicationFrameWindow) don't allow restyling; they are maximised and
/// asked to go full screen with their own shortcut (Win+Shift+Enter) instead.
pub fn make_borderless_fullscreen(h: isize) -> bool {
    if !exists(h) {
        return false;
    }
    unsafe {
        if IsIconic(hwnd(h)) != 0 {
            ShowWindow(hwnd(h), SW_RESTORE);
        }
        let (x, y, w, ht) = monitor_rect(h);
        // Chrome, Edge and Brave draw their own frame: use their real full screen (F11).
        let proc = process_name(h).to_lowercase();
        if ["chrome.exe", "msedge.exe", "brave.exe", "vivaldi.exe", "opera.exe"].contains(&proc.as_str()) {
            if !is_fullscreen(h) {
                crate::keys::tap(crate::keys::VK_F11);
            }
            return true;
        }
        if class_name(h) == "ApplicationFrameWindow" {
            ShowWindow(hwnd(h), SW_MAXIMIZE);
            if !is_fullscreen(h) {
                crate::keys::combo(&[crate::keys::VK_WIN, crate::keys::VK_SHIFT, crate::keys::VK_RETURN]);
            }
            return true;
        }
        let style = GetWindowLongPtrW(hwnd(h), GWL_STYLE);
        let strip = (WS_CAPTION | WS_THICKFRAME | WS_MINIMIZEBOX | WS_MAXIMIZEBOX | WS_SYSMENU | WS_BORDER | WS_DLGFRAME) as isize;
        let new = (style & !strip) | WS_POPUP as isize | WS_VISIBLE as isize;
        if new != style {
            if style & WS_MAXIMIZE as isize != 0 {
                ShowWindow(hwnd(h), SW_RESTORE);
            }
            SetWindowLongPtrW(hwnd(h), GWL_STYLE, new);
        }
        let ex = GetWindowLongPtrW(hwnd(h), GWL_EXSTYLE);
        let exs = (WS_EX_DLGMODALFRAME | WS_EX_CLIENTEDGE | WS_EX_STATICEDGE | WS_EX_WINDOWEDGE) as isize;
        if ex & exs != 0 {
            SetWindowLongPtrW(hwnd(h), GWL_EXSTYLE, ex & !exs);
        }
        SetWindowPos(hwnd(h), HWND_TOP, x, y, w, ht, SWP_FRAMECHANGED | SWP_SHOWWINDOW);
        true
    }
}

/// Shows or hides the Windows taskbar on every screen. While hidden it is also set to
/// auto-hide, so the space it normally keeps free goes back to apps (no empty strip).
/// The user's own auto-hide setting is remembered and put back.
pub fn set_taskbar(visible: bool) {
    // auto-hide is opt-in: switching it on and off makes Windows re-lay-out every window.
    // When it's off we only put back a setting an earlier build changed.
    taskbar_autohide(!visible && TB_AUTOHIDE.load(std::sync::atomic::Ordering::SeqCst));
    unsafe {
        let cmd = if visible { SW_SHOW } else { SW_HIDE };
        for cls in ["Shell_TrayWnd", "Shell_SecondaryTrayWnd"] {
            let name = crate::util::wide(cls);
            let mut h = FindWindowExW(0 as HWND, 0 as HWND, name.as_ptr(), std::ptr::null());
            while !h.is_null() {
                ShowWindow(h, cmd);
                h = FindWindowExW(0 as HWND, h, name.as_ptr(), std::ptr::null());
            }
        }
    }
}

/// Top-level app windows belonging to a process.
pub fn windows_of(pid: u32) -> Vec<isize> {
    let mut out: Vec<isize> = Vec::new();
    unsafe {
        let mut h = GetTopWindow(0 as HWND);
        while !h.is_null() {
            let hh = h as isize;
            if self::pid(hh) == pid && is_app_window(hh) {
                out.push(hh);
            }
            h = GetWindow(h, GW_HWNDNEXT);
        }
    }
    out
}

/// Settings › "Auto-hide the taskbar while apps are open". Off by default.
pub static TB_AUTOHIDE: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

const TB_KEY: &str = "Software\\ConsoleMode";

fn taskbar_autohide(on: bool) {
    use windows_sys::Win32::UI::Shell::{SHAppBarMessage, ABM_GETSTATE, ABM_SETSTATE, APPBARDATA};
    const ABS_AUTOHIDE: u32 = 1;
    unsafe {
        let name = crate::util::wide("Shell_TrayWnd");
        let tray = FindWindowW(name.as_ptr(), std::ptr::null());
        if tray.is_null() {
            return;
        }
        let mut abd: APPBARDATA = std::mem::zeroed();
        abd.cbSize = std::mem::size_of::<APPBARDATA>() as u32;
        abd.hWnd = tray;
        let cur = SHAppBarMessage(ABM_GETSTATE, &mut abd) as u32;
        let root = crate::reg::HKEY_CURRENT_USER;
        if on {
            // remember the user's setting once (survives a crash), then auto-hide
            if crate::reg::read_dword(root, TB_KEY, "TaskbarState").is_none() {
                crate::reg::write_dword(root, TB_KEY, "TaskbarState", cur);
            }
            if cur & ABS_AUTOHIDE == 0 {
                abd.lParam = (cur | ABS_AUTOHIDE) as isize;
                SHAppBarMessage(ABM_SETSTATE, &mut abd);
            }
        } else if let Some(saved) = crate::reg::read_dword(root, TB_KEY, "TaskbarState") {
            if saved != cur {
                abd.lParam = saved as isize;
                SHAppBarMessage(ABM_SETSTATE, &mut abd);
            }
            crate::reg::delete_value(root, TB_KEY, "TaskbarState");
        }
    }
}

/// PC battery (laptops). None when there is no battery.
#[derive(serde::Serialize, Clone, Debug)]
pub struct PcBattery {
    pub percent: u8,
    pub plugged: bool,
    pub charging: bool,
    /// seconds left on battery, when Windows knows
    pub secs_left: Option<u32>,
    pub saver: bool,
}

pub fn pc_battery() -> Option<PcBattery> {
    use windows_sys::Win32::System::Power::{GetSystemPowerStatus, SYSTEM_POWER_STATUS};
    unsafe {
        let mut st: SYSTEM_POWER_STATUS = std::mem::zeroed();
        if GetSystemPowerStatus(&mut st) == 0 {
            return None;
        }
        // 128 = no system battery, 255 = unknown
        if st.BatteryFlag & 128 != 0 || st.BatteryFlag == 255 || st.BatteryLifePercent > 100 {
            return None;
        }
        Some(PcBattery {
            percent: st.BatteryLifePercent,
            plugged: st.ACLineStatus == 1,
            charging: st.BatteryFlag & 8 != 0,
            secs_left: (st.BatteryLifeTime != u32::MAX).then_some(st.BatteryLifeTime),
            saver: st.SystemStatusFlag == 1,
        })
    }
}
