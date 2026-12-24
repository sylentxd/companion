//! What Steam keeps on this PC: who is signed in, which games are installed, which one is running,
//! and which achievements it has noted. Only read, never written.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

#[derive(Clone, Debug, PartialEq)]
pub struct Game { pub appid: u32, pub name: String }

#[derive(Clone, Debug, PartialEq)]
pub struct Identity { pub steamid: String, pub accountid: String, pub persona: String, pub stamp: i64 }

/// An installed game and its folder (lower case).
pub struct Installed { pub game: Game, pub dir: String }

/// A running program: its path (lower case), and when it was started.
pub struct Program { pub path: String, pub start: u64 }

/// Tools sold on Steam that run beside games (Steam calls them games too): never the game you're playing.
const TOOLS: [u32; 10] = [
    228980,  // Steamworks Common Redistributables
    431960,  // Wallpaper Engine
    250820,  // SteamVR
    629520,  // Soundpad
    993090,  // Lossless Scaling
    388080,  // Borderless Gaming
    1905180, // OBS Studio
    227260,  // DisplayFusion
    365670,  // Blender
    223850,  // 3DMark
];

const STEAM_ID_BASE: u64 = 76561197960265728; // steamid64 -> account id: subtract this

// --- Valve's KeyValues, as text (.vdf, .acf) and binary (.bin) ---------------------------------------

#[derive(Debug)]
pub enum Node { Text(String), Number(i64), Map(Vec<(String, Node)>) }

impl Node {
    pub fn get(&self, key: &str) -> Option<&Node> {
        match self { Node::Map(items) => items.iter().find(|(k, _)| k.eq_ignore_ascii_case(key)).map(|(_, v)| v), _ => None }
    }
    fn items(&self) -> &[(String, Node)] { if let Node::Map(items) = self { items } else { &[] } }
    fn text(&self) -> Option<&str> { if let Node::Text(text) = self { Some(text) } else { None } }
    fn number(&self) -> Option<i64> {
        match self { Node::Number(n) => Some(*n), Node::Text(text) => text.trim().parse().ok(), Node::Map(_) => None }
    }
}

/// Text KeyValues. Lenient: whatever can be read of a cut-off file.
pub fn parse_text(source: &str) -> Node {
    fn map(chars: &mut std::iter::Peekable<std::str::Chars>, depth: usize) -> Node {
        let mut items = Vec::new();
        let mut key: Option<String> = None;
        while let Some(c) = chars.next() {
            match c {
                '"' => {
                    let mut text = String::new();
                    while let Some(c) = chars.next() {
                        match c {
                            '"' => break,
                            '\\' => if let Some(c) = chars.next() { text.push(match c { 'n' => '\n', 't' => '\t', c => c }) },
                            c => text.push(c),
                        }
                    }
                    match key.take() { Some(k) => items.push((k, Node::Text(text))), None => key = Some(text) }
                }
                '{' if depth < 32 => { let inner = map(chars, depth + 1); if let Some(k) = key.take() { items.push((k, inner)); } }
                '}' => break,
                '/' if chars.peek() == Some(&'/') => { for c in chars.by_ref() { if c == '\n' { break; } } }
                _ => {}
            }
        }
        Node::Map(items)
    }
    map(&mut source.chars().peekable(), 0)
}

/// Binary KeyValues; None on anything unexpected.
pub fn parse_binary(buf: &[u8]) -> Option<Node> {
    fn text(buf: &[u8], at: &mut usize) -> Option<String> {
        let len = buf.get(*at..)?.iter().position(|&b| b == 0)?;
        let out = String::from_utf8_lossy(&buf[*at..*at + len]).into_owned();
        *at += len + 1;
        Some(out)
    }
    fn map(buf: &[u8], at: &mut usize, depth: usize) -> Option<Node> {
        if depth > 32 { return None; }
        let mut items = Vec::new();
        while let Some(&kind) = buf.get(*at) {
            *at += 1;
            if kind == 8 || kind == 11 { return Some(Node::Map(items)); }
            let key = text(buf, at)?;
            let value = match kind {
                0 => map(buf, at, depth + 1)?,
                1 => Node::Text(text(buf, at)?),
                2 | 3 | 4 | 6 => { let raw = buf.get(*at..*at + 4)?; *at += 4; Node::Number(i32::from_le_bytes(raw.try_into().ok()?) as i64) }
                7 | 10 => { let raw = buf.get(*at..*at + 8)?; *at += 8; Node::Number(i64::from_le_bytes(raw.try_into().ok()?)) }
                _ => return None,
            };
            items.push((key, value));
        }
        if depth == 0 { Some(Node::Map(items)) } else { None } // (cut off)
    }
    map(buf, &mut 0, 0)
}

// --- Steam itself ----------------------------------------------------------------------------------

/// Where Steam lives on this PC (CHEEVIO_STEAM_DIR: somewhere else, for testing).
pub fn root() -> Option<PathBuf> {
    if let Some(dir) = std::env::var_os("CHEEVIO_STEAM_DIR") { return Some(dir.into()); }
    let key = winreg::RegKey::predef(winreg::enums::HKEY_CURRENT_USER).open_subkey("Software\\Valve\\Steam").ok()?;
    let path: String = key.get_value("SteamPath").ok()?;
    (!path.trim().is_empty()).then(|| PathBuf::from(path.trim().replace('/', "\\")))
}

fn read_text(file: &Path) -> Option<Node> {
    Some(parse_text(&String::from_utf8_lossy(&std::fs::read(file).ok()?)))
}

/// Everyone who signed in to Steam on this PC, the latest first.
pub fn identities(root: &Path) -> Vec<Identity> {
    let Some(file) = read_text(&root.join("config").join("loginusers.vdf")) else { return Vec::new() };
    let mut out: Vec<Identity> = file.get("users").map(Node::items).unwrap_or(&[]).iter().filter_map(|(steamid, user)| {
        let id: u64 = steamid.parse().ok().filter(|_| steamid.len() == 17)?;
        let persona = user.get("PersonaName")?.text().filter(|name| !name.is_empty())?.to_string();
        Some(Identity { steamid: steamid.clone(), accountid: id.checked_sub(STEAM_ID_BASE)?.to_string(), persona,
            stamp: user.get("Timestamp").and_then(Node::number).unwrap_or(0) })
    }).collect();
    out.sort_by_key(|who| -who.stamp);
    out
}

/// Every game installed, in every Steam library (the tools left out).
pub fn installed(root: &Path) -> Vec<Installed> {
    let mut libraries = vec![root.to_path_buf()];
    if let Some(file) = read_text(&root.join("steamapps").join("libraryfolders.vdf")) {
        for (_, library) in file.get("libraryfolders").map(Node::items).unwrap_or(&[]) {
            // (An older file has the path itself in place of the map.)
            if let Some(path) = library.get("path").unwrap_or(library).text() { libraries.push(PathBuf::from(path)); }
        }
    }
    let mut out: Vec<Installed> = Vec::new();
    for library in libraries {
        let apps = library.join("steamapps");
        for entry in std::fs::read_dir(&apps).into_iter().flatten().flatten() {
            let name = entry.file_name().to_string_lossy().to_lowercase();
            if !name.starts_with("appmanifest_") || !name.ends_with(".acf") { continue; }
            let Some(file) = read_text(&entry.path()) else { continue };
            let Some(state) = file.get("AppState") else { continue };
            let (Some(appid), Some(name), Some(dir)) = (state.get("appid").and_then(Node::number).and_then(|n| u32::try_from(n).ok()),
                state.get("name").and_then(Node::text), state.get("installdir").and_then(Node::text)) else { continue };
            if dir.is_empty() || TOOLS.contains(&appid) || out.iter().any(|item| item.game.appid == appid) { continue; }
            out.push(Installed { game: Game { appid, name: name.to_string() },
                dir: apps.join("common").join(dir).to_string_lossy().replace('/', "\\").to_lowercase() });
        }
    }
    out
}

/// The game among the running programs: with several, the one started last (by its first program).
pub fn find_running(installed: &[Installed], programs: &[Program]) -> Option<Game> {
    installed.iter().filter_map(|item| {
        let inside = |p: &&Program| p.path.strip_prefix(item.dir.as_str()).is_some_and(|rest| rest.starts_with('\\'));
        programs.iter().filter(inside).map(|p| p.start).min().map(|start| (start, &item.game))
    }).max_by_key(|(start, _)| *start).map(|(_, game)| game.clone())
}

/// Every running program Windows lets us see.
pub fn programs() -> Vec<Program> {
    use windows_sys::Win32::Foundation::{CloseHandle, FILETIME, INVALID_HANDLE_VALUE};
    use windows_sys::Win32::System::Diagnostics::ToolHelp::*;
    use windows_sys::Win32::System::Threading::*;
    let mut out = Vec::new();
    // SAFETY: plain Win32 calls on buffers of the sizes given; every handle opened is closed.
    unsafe {
        let snapshot = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
        if snapshot == INVALID_HANDLE_VALUE { return out; }
        let mut entry: PROCESSENTRY32W = std::mem::zeroed();
        entry.dwSize = std::mem::size_of::<PROCESSENTRY32W>() as u32;
        let mut more = Process32FirstW(snapshot, &mut entry);
        while more != 0 {
            let process = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, entry.th32ProcessID);
            if !process.is_null() {
                let mut name = [0u16; 2048];
                let mut len = name.len() as u32;
                if QueryFullProcessImageNameW(process, PROCESS_NAME_WIN32, name.as_mut_ptr(), &mut len) != 0 {
                    let mut times: [FILETIME; 4] = std::mem::zeroed();
                    let [start, end, kernel, user] = &mut times;
                    let known = GetProcessTimes(process, start, end, kernel, user) != 0;
                    let start = if known { (start.dwHighDateTime as u64) << 32 | start.dwLowDateTime as u64 } else { 0 };
                    out.push(Program { path: String::from_utf16_lossy(&name[..len as usize]).to_lowercase(), start });
                }
                CloseHandle(process);
            }
            more = Process32NextW(snapshot, &mut entry);
        }
        CloseHandle(snapshot);
    }
    out
}

// --- Achievements ----------------------------------------------------------------------------------
// Steam notes every unlock in <Steam>/appcache/stats at once, so the companion sees it without waiting for
// the helper, whose answers can be kept a long time:
//   UserGameStats_<accountid>_<appid>.bin   which achievement bits you have, and when you got them
//   UserGameStatsSchema_<appid>.bin         which bit is which achievement

/// The file Steam notes this account's unlocks in.
pub fn stats_file(root: &Path, accountid: &str, appid: u32) -> PathBuf {
    root.join("appcache").join("stats").join(format!("UserGameStats_{accountid}_{appid}.bin"))
}

/// Whether this stat of a schema holds achievement bits: Steam writes its type as a number (4), or by name.
fn holds_achievements(def: &Node) -> bool {
    def.get("type_int").or(def.get("type")).is_some_and(|kind| kind.number() == Some(4) || kind.text().is_some_and(|name| name.eq_ignore_ascii_case("ACHIEVEMENTS")))
}

/// How many achievements this game has, by its schema on this PC (None: Steam keeps none here).
pub fn local_total(root: &Path, appid: u32) -> Option<usize> {
    let schema = root.join("appcache").join("stats").join(format!("UserGameStatsSchema_{appid}.bin"));
    let schema = parse_binary(&std::fs::read(schema).ok()?)?;
    let stats = schema.items().first()?.1.get("stats")?;
    Some(stats.items().iter().filter(|(_, def)| holds_achievements(def))
        .map(|(_, def)| def.get("bits").map_or(0, |bits| bits.items().iter().filter(|(_, b)| b.get("name").is_some()).count())).sum())
}

/// The achievements this account has in this game: id -> when (Unix seconds, 0 when unknown).
/// None when Steam keeps nothing here for it, or it can't be read: the helper's answer is used alone.
pub fn local_unlocks(root: &Path, accountid: &str, appid: u32) -> Option<HashMap<String, i64>> {
    let mine = parse_binary(&std::fs::read(stats_file(root, accountid, appid)).ok()?)?;
    let schema = root.join("appcache").join("stats").join(format!("UserGameStatsSchema_{appid}.bin"));
    let schema = parse_binary(&std::fs::read(schema).ok()?)?;
    let mine = &mine.items().first()?.1;
    let stats = schema.items().first()?.1.get("stats")?;
    let mut out = HashMap::new();
    for (stat, def) in stats.items() {
        if !holds_achievements(def) { continue; }
        let (Some(bits), Some(have)) = (def.get("bits"), mine.get(stat)) else { continue };
        let Some(data) = have.get("data").and_then(Node::number) else { continue };
        for (key, bit_def) in bits.items() {
            let Some(bit) = bit_def.get("bit").and_then(Node::number).or_else(|| key.parse().ok()) else { continue };
            let Some(name) = bit_def.get("name").and_then(Node::text) else { continue };
            if !(0..32).contains(&bit) || (data as u32) >> bit & 1 == 0 { continue; }
            let time = have.get("AchievementTimes").and_then(|times| times.get(&bit.to_string())).and_then(Node::number);
            out.insert(name.to_string(), time.unwrap_or(0));
        }
    }
    Some(out)
}
