//! Installed-game scanning: Steam, Epic Games and GOG.

use crate::reg;
use crate::util::created_secs;
use serde::Serialize;
use std::fs;
use std::path::{Path, PathBuf};

#[derive(Serialize, Clone, Debug)]
pub struct Game {
    pub id: String,
    pub name: String,
    pub source: String,
    /// "uri" (ShellExecute a URI) or "exe" (run a program).
    pub launch_kind: String,
    pub launch_target: String,
    pub workdir: Option<String>,
    /// Install folder, when known (for "Open install folder").
    pub folder: Option<String>,
    /// Unix seconds; 0 when unknown.
    pub last_played: u64,
    /// Unix seconds; 0 when unknown.
    pub installed: u64,
    pub size_gb: Option<f64>,
    /// Local artwork paths (portrait cover and wide hero image), when found.
    pub cover: Option<String>,
    pub hero: Option<String>,
    /// The game's title logo, when found locally.
    pub logo: Option<String>,
    /// Steam app id, for fetching Steam's artwork.
    pub steam_appid: Option<String>,
    /// Epic catalog item id, for Epic's own artwork.
    pub epic_item: Option<String>,
}

pub fn scan() -> Vec<Game> {
    let mut v = steam();
    v.extend(epic());
    for g in epic_v2() {
        if !v.iter().any(|x| x.id == g.id) {
            v.push(g);
        }
    }
    v.extend(gog());
    v.sort_by(|a, b| a.name.to_lowercase().cmp(&b.name.to_lowercase()));
    v.dedup_by(|a, b| a.id == b.id);
    v
}

/// Key/value pairs from a Valve KeyValues (.vdf/.acf) file, at any depth.
fn vdf_pairs(text: &str) -> Vec<(String, String)> {
    let mut tokens: Vec<Option<String>> = Vec::new(); // None marks a brace
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '"' => {
                let mut s = String::new();
                while let Some(c) = chars.next() {
                    match c {
                        '\\' => {
                            if let Some(n) = chars.next() {
                                s.push(n);
                            }
                        }
                        '"' => break,
                        _ => s.push(c),
                    }
                }
                tokens.push(Some(s));
            }
            '{' | '}' => tokens.push(None),
            _ => {}
        }
    }
    let mut out = Vec::new();
    let mut i = 0;
    while i + 1 < tokens.len() {
        if let (Some(k), Some(v)) = (&tokens[i], &tokens[i + 1]) {
            out.push((k.clone(), v.clone()));
            i += 2;
        } else {
            i += 1;
        }
    }
    out
}

fn first<'a>(pairs: &'a [(String, String)], key: &str) -> Option<&'a str> {
    pairs.iter().find(|(k, _)| k.eq_ignore_ascii_case(key)).map(|(_, v)| v.as_str())
}

const STEAM_SKIP_IDS: [&str; 6] = ["228980", "1070560", "1391110", "1493710", "1628350", "1826330"];
const STEAM_SKIP_WORDS: [&str; 8] = [
    "redistributable", "steamworks", "proton", "steam linux runtime", "sdk",
    "dedicated server", "soundtrack", "steamvr",
];

/// Steam's install folder and every Steam library folder.
fn steam_libs() -> Option<(PathBuf, Vec<PathBuf>)> {
    let root = reg::read_str(reg::HKEY_CURRENT_USER, "Software\\Valve\\Steam", "SteamPath")
        .or_else(|| reg::read_str(reg::HKEY_LOCAL_MACHINE, "SOFTWARE\\WOW6432Node\\Valve\\Steam", "InstallPath"))?;
    let root = PathBuf::from(root.replace('/', "\\"));
    let mut libs = vec![root.clone()];
    for f in ["steamapps\\libraryfolders.vdf", "config\\libraryfolders.vdf"] {
        if let Ok(t) = fs::read_to_string(root.join(f)) {
            for (k, v) in vdf_pairs(&t) {
                if k.eq_ignore_ascii_case("path") {
                    let p = PathBuf::from(v.replace('/', "\\"));
                    if !libs.contains(&p) {
                        libs.push(p);
                    }
                }
            }
        }
    }
    Some((root, libs))
}

/// A game being downloaded or updated by a launcher.
#[derive(serde::Serialize, Clone, Debug)]
pub struct Download {
    pub name: String,
    pub source: String,
    /// Bytes done and total; 0/0 when the launcher doesn't say.
    pub done: u64,
    pub total: u64,
}

/// Downloads in progress: Steam (with progress) and Epic (name only).
pub fn downloads() -> Vec<Download> {
    let mut out = Vec::new();
    if let Some((_, libs)) = steam_libs() {
        for lib in libs {
            let Ok(rd) = fs::read_dir(lib.join("steamapps")) else { continue };
            for e in rd.flatten() {
                let fname = e.file_name().to_string_lossy().to_string();
                if !(fname.starts_with("appmanifest_") && fname.ends_with(".acf")) {
                    continue;
                }
                let Ok(t) = fs::read_to_string(e.path()) else { continue };
                if let Some(d) = steam_download(&t) {
                    out.push(d);
                }
            }
        }
    }
    let base = std::env::var("ProgramData").unwrap_or_else(|_| "C:\\ProgramData".into());
    if let Ok(rd) = fs::read_dir(Path::new(&base).join("Epic\\EpicGamesLauncher\\Data\\Manifests")) {
        for e in rd.flatten() {
            if e.path().extension().and_then(|x| x.to_str()) != Some("item") {
                continue;
            }
            let Ok(t) = fs::read_to_string(e.path()) else { continue };
            let Ok(j) = serde_json::from_str::<serde_json::Value>(&t) else { continue };
            if j.get("bIsIncompleteInstall").and_then(|v| v.as_bool()) == Some(true) {
                let name = j.get("DisplayName").and_then(|v| v.as_str()).unwrap_or("").to_string();
                if !name.is_empty() {
                    out.push(Download { name, source: "Epic".into(), done: 0, total: 0 });
                }
            }
        }
    }
    let cat = epic_v2_catalog();
    for e in epic_v2_entries() {
        if e.get("complete").and_then(|v| v.as_bool()) == Some(false) {
            let (name, _) = epic_v2_name(&e, &cat);
            if !out.iter().any(|d| d.name == name) {
                out.push(Download { name, source: "Epic".into(), done: 0, total: 0 });
            }
        }
    }
    out
}

fn steam_download(acf: &str) -> Option<Download> {
    let p = vdf_pairs(acf);
    let num = |k: &str| first(&p, k).and_then(|v| v.parse::<u64>().ok()).unwrap_or(0);
    let flags = num("StateFlags");
    let (done, total) = (num("BytesDownloaded"), num("BytesToDownload"));
    // 4 = fully installed with nothing to do; anything with work left and bytes pending counts.
    if total == 0 || done >= total || flags == 4 {
        return None;
    }
    let name = first(&p, "name")?.to_string();
    Some(Download { name, source: "Steam".into(), done, total })
}

fn steam() -> Vec<Game> {
    let Some((root, libs)) = steam_libs() else {
        return vec![];
    };
    let cache = root.join("appcache").join("librarycache");
    let mut out = Vec::new();
    for lib in libs {
        let Ok(rd) = fs::read_dir(lib.join("steamapps")) else { continue };
        for e in rd.flatten() {
            let fname = e.file_name().to_string_lossy().to_string();
            if !(fname.starts_with("appmanifest_") && fname.ends_with(".acf")) {
                continue;
            }
            let Ok(t) = fs::read_to_string(e.path()) else { continue };
            let p = vdf_pairs(&t);
            let (Some(appid), Some(name)) = (first(&p, "appid"), first(&p, "name")) else { continue };
            let lname = name.to_lowercase();
            if STEAM_SKIP_IDS.contains(&appid) || STEAM_SKIP_WORDS.iter().any(|w| lname.contains(w)) {
                continue;
            }
            let size_gb = first(&p, "SizeOnDisk")
                .and_then(|s| s.parse::<f64>().ok())
                .map(|b| (b / 1_073_741_824.0 * 10.0).round() / 10.0);
            out.push(Game {
                id: format!("steam:{appid}"),
                name: name.to_string(),
                source: "Steam".into(),
                launch_kind: "uri".into(),
                launch_target: format!("steam://rungameid/{appid}"),
                workdir: None,
                folder: first(&p, "installdir")
                    .map(|d| lib.join("steamapps").join("common").join(d))
                    .filter(|d| d.is_dir())
                    .map(|d| d.to_string_lossy().into_owned()),
                last_played: first(&p, "LastPlayed").and_then(|s| s.parse().ok()).unwrap_or(0),
                installed: created_secs(&e.path()),
                size_gb,
                cover: steam_art(&cache, appid, "library_600x900"),
                hero: steam_art(&cache, appid, "library_hero"),
                logo: steam_art(&cache, appid, "logo"),
                steam_appid: Some(appid.to_string()),
            epic_item: None,
            });
        }
    }
    out
}

/// Finds Steam's cached artwork. Older clients use `<appid>_<kind>.jpg`;
/// newer ones use `<appid>/<kind>.jpg` or `<appid>/<hash>/<kind>.jpg`.
fn steam_art(cache: &Path, appid: &str, kind: &str) -> Option<String> {
    for ext in ["jpg", "png"] {
        let p = cache.join(format!("{appid}_{kind}.{ext}"));
        if p.is_file() {
            return Some(p.to_string_lossy().into_owned());
        }
    }
    let dir = cache.join(appid);
    let mut stack = vec![(dir, 0)];
    while let Some((d, depth)) = stack.pop() {
        let Ok(rd) = fs::read_dir(&d) else { continue };
        for e in rd.flatten() {
            let path = e.path();
            if path.is_dir() {
                if depth < 2 {
                    stack.push((path, depth + 1));
                }
                continue;
            }
            let n = e.file_name().to_string_lossy().to_lowercase();
            if n.starts_with(kind) && !n.contains("blur") && (n.ends_with(".jpg") || n.ends_with(".png")) {
                return Some(path.to_string_lossy().into_owned());
            }
        }
    }
    None
}

fn epic() -> Vec<Game> {
    let base = std::env::var("ProgramData").unwrap_or_else(|_| "C:\\ProgramData".into());
    let dir = Path::new(&base).join("Epic\\EpicGamesLauncher\\Data\\Manifests");
    let Ok(rd) = fs::read_dir(&dir) else { return vec![] };
    let mut out = Vec::new();
    for e in rd.flatten() {
        if e.path().extension().and_then(|x| x.to_str()) != Some("item") {
            continue;
        }
        let Ok(t) = fs::read_to_string(e.path()) else { continue };
        let Ok(j) = serde_json::from_str::<serde_json::Value>(&t) else { continue };
        let s = |k: &str| j.get(k).and_then(|v| v.as_str()).unwrap_or("").to_string();
        let (name, app, ns, item) = (s("DisplayName"), s("AppName"), s("CatalogNamespace"), s("CatalogItemId"));
        if name.is_empty() || app.is_empty() {
            continue;
        }
        if let Some(cats) = j.get("AppCategories").and_then(|v| v.as_array()) {
            if !cats.iter().any(|c| c.as_str() == Some("games")) {
                continue;
            }
        }
        let size_gb = j.get("InstallSize").and_then(|v| v.as_f64()).map(|b| (b / 1_073_741_824.0 * 10.0).round() / 10.0);
        out.push(Game {
            id: format!("epic:{app}"),
            name,
            source: "Epic".into(),
            launch_kind: "uri".into(),
            launch_target: format!("com.epicgames.launcher://apps/{ns}%3A{item}%3A{app}?action=launch&silent=true"),
            workdir: None,
            folder: Some(s("InstallLocation")).filter(|x| !x.is_empty()),
            last_played: 0,
            installed: created_secs(&e.path()),
            size_gb,
            cover: None,
            hero: None,
            logo: None,
            steam_appid: None,
            epic_item: Some(item.clone()).filter(|x| !x.is_empty()),
        });
    }
    out
}

/// Folder of the rebuilt Epic Games Launcher ("eglv2", Early Preview from Oct 2026),
/// which no longer writes the classic Manifests\*.item files.
fn epic_v2_root() -> Option<PathBuf> {
    let from_reg = reg::read_str(reg::HKEY_CURRENT_USER, "Software\\Epic Games\\EpicGamesLauncher", "AppDataPath")
        .map(PathBuf::from)
        .filter(|p| p.join("installations.jsonl").exists());
    from_reg.or_else(|| {
        let p = PathBuf::from(std::env::var("LOCALAPPDATA").ok()?).join("com.epicgames.eglv2");
        p.join("installations.jsonl").exists().then_some(p)
    })
}

/// installations.jsonl is an append-only log: keep the latest line per installationId,
/// and skip DLC and other parts (lines with a parentInstallationId).
fn epic_v2_entries() -> Vec<serde_json::Value> {
    let Some(root) = epic_v2_root() else { return vec![] };
    let Ok(t) = fs::read_to_string(root.join("installations.jsonl")) else { return vec![] };
    parse_v2(&t)
}

fn parse_v2(t: &str) -> Vec<serde_json::Value> {
    let mut order: Vec<String> = Vec::new();
    let mut latest: std::collections::HashMap<String, serde_json::Value> = Default::default();
    for line in t.lines() {
        let Ok(j) = serde_json::from_str::<serde_json::Value>(line.trim()) else { continue };
        let Some(id) = j.get("installationId").and_then(|v| v.as_str()).map(str::to_string) else { continue };
        if !latest.contains_key(&id) {
            order.push(id.clone());
        }
        latest.insert(id, j);
    }
    order
        .into_iter()
        .filter_map(|id| latest.remove(&id))
        .filter(|j| j.get("parentInstallationId").map_or(true, |v| v.is_null() || v.as_str() == Some("")))
        .collect()
}

/// The new launcher's catalog cache: { items: { "<itemId>": { item: {...} } } }.
fn epic_v2_catalog() -> serde_json::Value {
    epic_v2_root()
        .and_then(|r| fs::read_to_string(r.join("cache\\prod\\catalog-cache.json")).ok())
        .and_then(|t| serde_json::from_str(&t).ok())
        .unwrap_or(serde_json::Value::Null)
}

/// Catalog entry of the rebuilt launcher, for artwork.
pub fn epic_v2_catalog_item_pub(item_id: &str) -> Option<serde_json::Value> {
    epic_v2_catalog_item(&epic_v2_catalog(), item_id)
}

pub(crate) fn epic_v2_catalog_item(cat: &serde_json::Value, item_id: &str) -> Option<serde_json::Value> {
    let it = cat.get("items")?.get(item_id)?;
    Some(it.get("item").cloned().unwrap_or_else(|| it.clone()))
}

/// "ManifoldGarden" -> "Manifold Garden"
fn folder_title(dir: &str) -> String {
    let base = dir.trim_end_matches(['\\', '/']).rsplit(['\\', '/']).next().unwrap_or(dir);
    let mut out = String::new();
    let chars: Vec<char> = base.chars().collect();
    for (i, &c) in chars.iter().enumerate() {
        if c == '_' || c == '-' {
            out.push(' ');
            continue;
        }
        if i > 0 && c.is_uppercase() && (chars[i - 1].is_lowercase() || chars.get(i + 1).is_some_and(|n| n.is_lowercase()) && chars[i - 1].is_uppercase()) {
            out.push(' ');
        }
        out.push(c);
    }
    out.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// (display name, is it a game). The log has no names; the catalog cache does.
fn epic_v2_name(e: &serde_json::Value, cat: &serde_json::Value) -> (String, bool) {
    let g = |k: &str| e.get(k).and_then(|v| v.as_str()).unwrap_or("");
    let item = epic_v2_catalog_item(cat, g("itemId"));
    let title = item
        .as_ref()
        .and_then(|i| i.get("title").or_else(|| i.get("name")).and_then(|v| v.as_str()))
        .map(str::to_string)
        .filter(|t| !t.trim().is_empty());
    let mut is_game = true;
    if let Some(cats) = item.as_ref().and_then(|i| i.get("categories")).and_then(|v| v.as_array()) {
        let paths: Vec<String> = cats
            .iter()
            .filter_map(|c| c.get("path").and_then(|p| p.as_str()).or_else(|| c.as_str()))
            .map(|p| p.to_ascii_lowercase())
            .collect();
        if !paths.is_empty() && !paths.iter().any(|p| p.starts_with("games")) && paths.iter().any(|p| p.starts_with("addons") || p.contains("dlc") || p.starts_with("engines") || p.contains("plugins")) {
            is_game = false;
        }
    }
    (title.unwrap_or_else(|| folder_title(g("dir"))), is_game)
}

fn epic_v2() -> Vec<Game> {
    let cat = epic_v2_catalog();
    let mut out = Vec::new();
    for e in epic_v2_entries() {
        if e.get("complete").and_then(|v| v.as_bool()) != Some(true) {
            continue;
        }
        let g = |k: &str| e.get(k).and_then(|v| v.as_str()).unwrap_or("").to_string();
        let (dir, ns, item, app) = (g("dir"), g("namespace"), g("itemId"), g("artifactId"));
        if dir.is_empty() || app.is_empty() || !Path::new(&dir).exists() {
            continue;
        }
        let (name, is_game) = epic_v2_name(&e, &cat);
        if !is_game || name.is_empty() {
            continue;
        }
        out.push(Game {
            id: format!("epic:{app}"),
            name,
            source: "Epic".into(),
            launch_kind: "uri".into(),
            launch_target: format!("com.epicgames.launcher://apps/{ns}%3A{item}%3A{app}?action=launch&silent=true"),
            workdir: None,
            folder: Some(dir.clone()),
            last_played: 0,
            installed: created_secs(Path::new(&dir)),
            size_gb: None,
            cover: None,
            hero: None,
            logo: None,
            steam_appid: None,
            epic_item: Some(item).filter(|x| !x.is_empty()),
        });
    }
    out
}

fn gog() -> Vec<Game> {
    let key = "SOFTWARE\\WOW6432Node\\GOG.com\\Games";
    let mut out = Vec::new();
    for id in reg::subkeys(reg::HKEY_LOCAL_MACHINE, key) {
        let sub = format!("{key}\\{id}");
        let name = reg::read_str(reg::HKEY_LOCAL_MACHINE, &sub, "gameName");
        let exe = reg::read_str(reg::HKEY_LOCAL_MACHINE, &sub, "exe");
        let (Some(name), Some(exe)) = (name, exe) else { continue };
        let workdir = reg::read_str(reg::HKEY_LOCAL_MACHINE, &sub, "workingDir")
            .or_else(|| reg::read_str(reg::HKEY_LOCAL_MACHINE, &sub, "path"));
        out.push(Game {
            id: format!("gog:{id}"),
            name,
            source: "GOG".into(),
            launch_kind: "exe".into(),
            installed: created_secs(Path::new(&exe)),
            launch_target: exe,
            folder: workdir.clone(),
            workdir,
            last_played: 0,
            size_gb: None,
            cover: None,
            hero: None,
            logo: None,
            steam_appid: None,
            epic_item: None,
        });
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn parses_acf() {
        let t = r#""AppState" { "appid" "1091500" "name" "Cyberpunk 2077" "LastPlayed" "1700000000" "InstalledDepots" { "1" { "manifest" "2" } } }"#;
        let p = vdf_pairs(t);
        assert_eq!(first(&p, "appid"), Some("1091500"));
        assert_eq!(first(&p, "name"), Some("Cyberpunk 2077"));
        assert_eq!(first(&p, "LastPlayed"), Some("1700000000"));
    }
    #[test]
    fn parses_library_paths() {
        let t = r#""libraryfolders" { "0" { "path" "C:\\Program Files (x86)\\Steam" } "1" { "path" "D:\\SteamLibrary" } }"#;
        let paths: Vec<_> = vdf_pairs(t).into_iter().filter(|(k, _)| k == "path").map(|(_, v)| v).collect();
        assert_eq!(paths, vec!["C:\\Program Files (x86)\\Steam", "D:\\SteamLibrary"]);
    }
}

#[cfg(test)]
mod download_tests {
    use super::*;
    #[test]
    fn steam_progress() {
        let acf = "\"AppState\"\n{\n\t\"appid\"\t\t\"10\"\n\t\"name\"\t\t\"Half Game\"\n\t\"StateFlags\"\t\t\"1026\"\n\t\"BytesToDownload\"\t\t\"1000\"\n\t\"BytesDownloaded\"\t\t\"250\"\n}";
        let d = steam_download(acf).unwrap();
        assert_eq!((d.name.as_str(), d.done, d.total), ("Half Game", 250, 1000));
        assert!(steam_download(&acf.replace("\"250\"", "\"1000\"")).is_none());
    }
}

#[cfg(test)]
mod tests_epic_v2 {
    #[test]
    fn folder_titles() {
        assert_eq!(super::folder_title("C:\\Users\\a\\Epic Games\\ManifoldGarden"), "Manifold Garden");
        assert_eq!(super::folder_title("GTAViceCity"), "GTA Vice City");
        assert_eq!(super::folder_title("TWDTTDS"), "TWDTTDS");
        assert_eq!(super::folder_title("rocket_league"), "rocket league");
    }

    #[test]
    fn latest_line_per_install() {
        let log = r#"{"version":1,"writtenAt":"2026-11-14T16:25:27Z","entries":0}
{"installationId":"a","complete":false,"dir":"C:\\Epic Games\\ManifoldGarden","namespace":"ns","itemId":"it","artifactId":"Lorikeet","pendingVersion":"1"}
{"installationId":"b","parentInstallationId":"a","complete":true,"dir":"x","artifactId":"Dlc"}
{"installationId":"a","complete":true,"dir":"C:\\Epic Games\\ManifoldGarden","namespace":"ns","itemId":"it","artifactId":"Lorikeet","version":"1"}
not json
"#;
        let v = super::parse_v2(log);
        assert_eq!(v.len(), 1);
        assert_eq!(v[0]["complete"], true);
        let (name, game) = super::epic_v2_name(&v[0], &serde_json::Value::Null);
        assert_eq!(name, "Manifold Garden");
        assert!(game);
        let cat = serde_json::json!({"items":{"it":{"item":{"title":"Manifold Garden","categories":[{"path":"games"}]}}}});
        assert_eq!(super::epic_v2_name(&v[0], &cat).0, "Manifold Garden");
        let dlc = serde_json::json!({"items":{"it":{"item":{"title":"Pack","categories":[{"path":"addons"}]}}}});
        assert!(!super::epic_v2_name(&v[0], &dlc).1);
    }
}
