//! CouchMode Setup: a branded installer window around the standard NSIS installer,
//! which it carries inside itself and runs silently.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use std::path::{Path, PathBuf};
use std::process::Command;
use tauri::{AppHandle, Manager};
use tauri_plugin_dialog::DialogExt;

static PAYLOAD: &[u8] = include_bytes!(env!("CM_PAYLOAD_PATH"));
const EXE: &str = "CouchMode.exe";

#[cfg(windows)]
fn hidden(cmd: &mut Command) -> &mut Command {
    use std::os::windows::process::CommandExt;
    cmd.creation_flags(0x0800_0000)
}
#[cfg(not(windows))]
fn hidden(cmd: &mut Command) -> &mut Command {
    cmd
}

fn default_dir_path() -> PathBuf {
    std::env::var_os("LOCALAPPDATA").map(PathBuf::from).unwrap_or_else(std::env::temp_dir).join("CouchMode")
}

fn write_payload() -> Result<PathBuf, String> {
    if PAYLOAD.is_empty() {
        return Err("This setup was built without the CouchMode installer inside it.".into());
    }
    let p = std::env::temp_dir().join("CouchMode-installer.exe");
    std::fs::write(&p, PAYLOAD).map_err(|e| format!("Couldn't unpack the installer ({e})"))?;
    Ok(p)
}

/// Runs the NSIS installer silently into `dir` and waits for it.
fn run_payload(dir: &Path, extra: &[String]) -> Result<i32, String> {
    let inst = write_payload()?;
    let mut cmd = Command::new(&inst);
    cmd.args(extra);
    cmd.arg("/S");
    // NSIS wants /D last and unquoted
    cmd.arg(format!("/D={}", dir.display()));
    let status = cmd.status().map_err(|e| format!("Couldn't start the installer ({e})"))?;
    let _ = std::fs::remove_file(&inst);
    Ok(status.code().unwrap_or(-1))
}

fn reg_dword(name: &str, v: bool) {
    let _ = hidden(Command::new("reg.exe").args([
        "add", "HKCU\\Software\\CouchMode\\Setup", "/v", name, "/t", "REG_DWORD", "/d", if v { "1" } else { "0" }, "/f",
    ]))
    .status();
}

fn desktop_shortcut(exe: &Path, want: bool) {
    let exe = exe.display().to_string().replace('\'', "''");
    let ps = format!(
        "$d=[Environment]::GetFolderPath('Desktop');$l=Join-Path $d 'CouchMode.lnk';\
         if({want}){{if(-not(Test-Path $l)){{$s=(New-Object -ComObject WScript.Shell).CreateShortcut($l);$s.TargetPath='{exe}';$s.WorkingDirectory=(Split-Path '{exe}');$s.Save()}}}}\
         else{{Remove-Item $l -ErrorAction SilentlyContinue;Remove-Item (Join-Path ([Environment]::GetFolderPath('CommonDesktopDirectory')) 'CouchMode.lnk') -ErrorAction SilentlyContinue}}",
        want = if want { "$true" } else { "$false" },
    );
    let _ = hidden(Command::new("powershell.exe").args(["-NoProfile", "-ExecutionPolicy", "Bypass", "-Command", &ps])).status();
}

#[tauri::command]
fn default_dir() -> String {
    default_dir_path().display().to_string()
}

#[tauri::command]
async fn pick_folder(app: AppHandle) -> Option<String> {
    let p = app.dialog().file().set_title("Choose where to install CouchMode").blocking_pick_folder()?;
    let mut path = p.into_path().ok()?;
    if path.file_name().map(|n| n != "CouchMode").unwrap_or(true) {
        path = path.join("CouchMode");
    }
    Some(path.display().to_string())
}

/// Installs, applies the choices from the options screen, and returns the app's path.
#[tauri::command]
async fn install(dir: String, startup: bool, desktop: bool, pinpad: bool) -> Result<String, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let dir = if dir.trim().is_empty() { default_dir_path() } else { PathBuf::from(dir.trim()) };
        reg_dword("Startup", startup);
        reg_dword("PinPad", pinpad);
        let code = run_payload(&dir, &[])?;
        let exe = dir.join(EXE);
        if !exe.exists() {
            return Err(if code == 0 {
                "The installer finished but CouchMode wasn't found. Try another folder.".into()
            } else {
                format!("The installer stopped with code {code}. Try again, or pick another folder.")
            });
        }
        desktop_shortcut(&exe, desktop);
        Ok(exe.display().to_string())
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
fn launch(app: AppHandle, exe: String) -> bool {
    let ok = Command::new(&exe).current_dir(Path::new(&exe).parent().unwrap_or(Path::new("."))).spawn().is_ok();
    if ok {
        app.exit(0);
    }
    ok
}

/// Updates (and old builds' updaters) run this setup with /S: install quietly, no window.
fn silent(args: &[String]) -> i32 {
    let dir = args
        .iter()
        .find_map(|a| a.strip_prefix("/D=").map(PathBuf::from))
        .unwrap_or_else(default_dir_path);
    let existing = dir.join(EXE).exists();
    let relaunch = args.iter().any(|a| a.eq_ignore_ascii_case("/R"));
    // keep NSIS flags, but a first install (e.g. moving from Console Mode) is a real install, not an update
    let extra: Vec<String> = args
        .iter()
        .filter(|a| !a.eq_ignore_ascii_case("/S") && !a.starts_with("/D=") && !a.eq_ignore_ascii_case("/R"))
        .filter(|a| existing || !a.eq_ignore_ascii_case("/UPDATE"))
        .cloned()
        .collect();
    let code = run_payload(&dir, &extra).unwrap_or(1);
    let exe = dir.join(EXE);
    if relaunch && exe.exists() {
        let _ = Command::new(&exe).current_dir(&dir).spawn();
    }
    code
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.iter().any(|a| a.eq_ignore_ascii_case("/S")) {
        std::process::exit(silent(&args));
    }
    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .invoke_handler(tauri::generate_handler![default_dir, pick_folder, install, launch])
        .setup(|app| {
            if let Some(w) = app.get_webview_window("main") {
                let _ = w.set_focus();
            }
            Ok(())
        })
        .run(tauri::generate_context!())
        .expect("error while running CouchMode Setup");
}
