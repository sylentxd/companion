//! The companion itself: which game is on, what's unlocked, what to say about it, and what to remember.
//! No windows, network or files of Steam here: those are the Host's (main.rs), so the tests below can play it.
//! One message at a time (main.rs: the engine thread). A look at a game is a Job the Host carries out
//! meanwhile; its answer comes back to `answered`, and one that no longer fits is dropped.

use crate::steam::{Game, Identity};
use chrono::{DateTime, Datelike, Local, TimeZone, Timelike};
use serde::{Deserialize, Serialize};
use serde_json::{json, Map, Value};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::PathBuf;

const SITE: &str = "https://cheevio.sylent.eu/";
const NEXT_SHOWN: usize = 5;
const HISTORY_SHOWN: usize = 300; // (searchable in the window)
const CHALLENGE_EVERY_MS: i64 = 30 * 60 * 1000; // the weekly challenge, asked again after this
const KEEP_MS: i64 = 30 * 24 * 3600 * 1000; // sessions and unlocks are kept 30 days
const EARLY_MS: i64 = 10 * 60 * 1000;       // an unlock dated up to this long before the session is still its own (clocks differ)
const FRIENDS_EVERY_MS: i64 = 60 * 1000;    // friends' news in the game running, asked again after this
const FRIENDS_HAVE_EVERY: u32 = 10;         // ...and who of them has which, every this many asks (it changes slowly)
const FRIEND_NEWS_MS: i64 = 10 * 60 * 1000; // a friend's unlock is news this long
const SHARED_MAX: usize = 5;                // unlocks told to the account at once, at most (a game can hand out dozens)
const MARKS_RETRY_MS: i64 = 4 * 60 * 1000;   // hunters' warnings that didn't come, asked again after this (at the next look)
const RECAP_ICONS: usize = 6;               // pictures of what was unlocked, on the session recap

#[derive(Clone, Debug)]
pub struct Ach { pub id: String, pub name: String, pub percent: Option<f64>, pub achieved: bool, pub time: i64 }

/// An achievement as the game has it. (icon: the locked one's.)
#[derive(Clone, Debug)]
/// icon: as it looks locked; unlocked_icon: once you have it.
pub struct Def { pub id: String, pub name: String, pub description: String, pub percent: Option<f64>, pub hidden: bool, pub icon: Option<String>, pub unlocked_icon: Option<String> }

/// One look at one game for one player. renew: have the helper renew its list of their games first.
#[derive(Clone, Debug)]
pub struct Job { pub id: u64, pub who: Identity, pub game: Game, pub renew: bool, pub want_defs: bool }

/// list None: the helper had nothing for this game. defs None: not asked for.
pub struct Answer { pub list: Option<Vec<Ach>>, pub defs: Option<Vec<Def>> }

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum AskError { Human, Busy, Net }

pub trait Host {
    fn now(&self) -> DateTime<Local>;
    /// Cheevio's own popup (ui/unlock.html): new unlocks, or a session's recap. `text` says it in a line (for a
    /// Windows toast when the popup can't be shown); `pop` is what the popup shows.
    fn popup(&mut self, text: &str, pop: Value);
    /// The unlock sound (Settings::tone), at a volume of 0–100.
    fn chime(&mut self, tone: &str, volume: u64);
    /// Look at a game; `answered` gets the outcome.
    fn ask(&mut self, job: Job);
    /// The weekly challenge, for this player (the helper's /challenge); `challenge_came` gets it.
    fn ask_challenge(&mut self, steamid: &str);
    /// The app's part of the Cheevio account, sent (`sync_came` gets the newer one back).
    fn sync(&mut self, token: &str, companion: Value);
    /// That sign-in is to end on the account's side too.
    fn sign_out(&mut self, token: &str);
    /// A game's header picture, from the Cheevio helper (art_came).
    fn ask_art(&mut self, appid: u32);
    /// A new unlock, told to the Cheevio account: the site's "Just unlocked" (Steam's answer still counts it, as ever).
    fn share_unlock(&mut self, token: &str, unlock: Value);
    /// What friends did in this game lately (`have`: and who has which): `friends_came` gets it.
    fn ask_friends(&mut self, token: &str, appid: u32, have: bool);
    /// The installed games this account has started but not finished, closest to 100% first: (game, unlocked, total).
    fn near_done(&self, accountid: &str) -> Vec<(Game, usize, usize)>;
    /// A game's achievements, for the hunt list; `defs_came` gets them.
    fn ask_defs(&mut self, appid: u32);
    /// What hunters said about a game's achievements (the site's warnings): `marks_came` gets it.
    fn ask_marks(&mut self, appid: u32);
    /// What stream mode's card shows (stream.rs).
    fn stream(&mut self, shown: Value);
    fn view(&mut self, view: Value);
    /// The tray's tooltip, and its badge: how many achievements are left in the game running (None: no number).
    fn status(&mut self, text: &str, left: Option<u64>);
    /// A setting changed: the windows follow.
    fn settings_changed(&mut self, key: &str, settings: &Settings);
    fn identities(&self) -> Vec<Identity>;
    fn local_unlocks(&self, accountid: &str, appid: u32) -> Option<HashMap<String, i64>>;
}

// --- What's remembered (companion-data.json) --------------------------------------------------------

#[derive(Clone, Serialize, Deserialize)]
struct Session { appid: u32, name: String, start: i64, #[serde(default)] end: Option<i64> }

#[derive(Clone, Serialize, Deserialize)]
struct Unlock { appid: u32, id: String, name: String, #[serde(default)] game: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")] steamid: Option<String>, #[serde(default)] percent: Option<f64>, time: i64 }

#[derive(Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct Data {
    sessions: Vec<Session>, unlocks: Vec<Unlock>, hunts: BTreeMap<String, Vec<String>>, games: BTreeMap<String, String>,
    goals: BTreeMap<String, String>, // each game's current goal (one of its hunts)
    welcomed: bool, // the first-start tip was closed
    notes: BTreeMap<String, String>, // the player's own notes: "appid:id" -> text
    changed_at: i64, // when the hunts, goals or notes last changed (ms): the newer copy wins a sync
    account: Option<Account>, // the Cheevio account they sync with
    focus_since: BTreeMap<String, i64>, // when each game's goal was set (ms): the focus timer counts play since
    feats: Vec<String>, // the app's cheevos on Cheevio it saw: "called-it", "silent-night", "do-not-disturb", "overtime" (kept with the hunts)
    settings: Settings,
}

/// A Cheevio account's sign-in for this app (it may only sync the app's own part: worker/accounts.js).
#[derive(Clone, Serialize, Deserialize)]
struct Account {
    token: String,
    name: String,
    #[serde(default)] fresh: bool, // just signed in: the first sync joins both sides (nothing of either lost)
}

/// Where the popup can show (main.rs: Desk::popup).
pub const POPUP_AT: [&str; 3] = ["top", "topRight", "bottomRight"];
/// How many games "Play next" shows when none is running.
const PLAY_NEXT_SHOWN: usize = 4;
/// The longest note on an achievement (characters).
const NOTE_MAX: usize = 300;
/// The unlock sounds (main.rs: play).
pub const TONES: [&str; 4] = ["chime", "pluck", "sunrise", "taptap"];

/// A show/hide key the app can take: F1–F12 alone, or a letter, digit or F key with Ctrl, Alt and/or Shift
/// (in that order, as the settings page writes it), so plain typing is never taken.
pub fn hotkey_fits(text: &str) -> bool {
    let mut parts: Vec<&str> = text.split('+').collect();
    let Some(key) = parts.pop() else { return false };
    let mut order = ["Ctrl", "Alt", "Shift"].iter();
    if !parts.iter().all(|part| order.any(|m| m == part)) { return false; }
    let f_key = key.strip_prefix('F').and_then(|n| n.parse::<u8>().ok()).is_some_and(|n| (1..=12).contains(&n));
    let plain = key.len() == 1 && key.chars().all(|c| c.is_ascii_uppercase() || c.is_ascii_digit());
    f_key || (plain && !parts.is_empty())
}

#[derive(Clone, Default, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Settings(Map<String, Value>);

impl Settings {
    pub fn flag(&self, key: &str) -> bool {
        self.0.get(key).and_then(Value::as_bool).unwrap_or(matches!(key, "quietHours" | "autoFade" | "friendAlerts"))
    }
    fn hour(&self, key: &str) -> u32 {
        let usual = if key == "quietFrom" { 23 } else { 8 };
        self.0.get(key).and_then(Value::as_u64).filter(|h| *h < 24).map_or(usual, |h| h as u32)
    }
    pub fn fade_level(&self) -> f64 { self.0.get("fadeLevel").and_then(Value::as_f64).map_or(0.5, |level| level.clamp(0.1, 1.0)) }
    /// Where Cheevio's popup shows: one of POPUP_AT.
    pub fn popup_at(&self) -> &str { self.text("popupAt").filter(|at| POPUP_AT.contains(at)).unwrap_or("top") }
    /// The unlock sound's volume, 0–100.
    pub fn volume(&self) -> u64 { self.0.get("volume").and_then(Value::as_u64).map_or(100, |v| v.min(100)) }
    /// The unlock sound: one of TONES.
    pub fn tone(&self) -> &str { self.text("tone").filter(|t| TONES.contains(t)).unwrap_or("chime") }
    /// The screen for the window and popups: Windows' name for it ("": the main one).
    pub fn screen(&self) -> &str { self.text("screen").unwrap_or("") }
    /// The show/hide key (main.rs: bind).
    pub fn hotkey(&self) -> &str { self.text("hotkey").filter(|k| hotkey_fits(k)).unwrap_or("F8") }
    /// Unlocks to aim for each week (0: no weekly goal).
    pub fn week_goal(&self) -> u64 { self.0.get("weekGoal").and_then(Value::as_u64).map_or(10, |n| n.min(500)) }
    pub fn size(&self) -> &str { self.0.get("size").and_then(Value::as_str).filter(|s| ["small", "large"].contains(s)).unwrap_or("medium") }
    /// Where the window was left (as Windows scales it).
    pub fn pos(&self) -> Option<(f64, f64)> {
        let pos = self.0.get("pos")?.as_array()?;
        Some((pos.first()?.as_f64()?, pos.get(1)?.as_f64()?))
    }
    fn text(&self, key: &str) -> Option<&str> { self.0.get(key).and_then(Value::as_str) }
    /// The exe Windows was told to start (the app before this one kept it; see main.rs).
    pub fn login_path(&self) -> Option<&str> { self.text("loginPath") }
    /// Everything the settings panel shows (Start with Windows: main.rs adds it).
    pub fn panel(&self) -> Value {
        json!({ "quietHours": self.flag("quietHours"), "quietFrom": self.hour("quietFrom"), "quietTo": self.hour("quietTo"),
            "showOnStart": self.flag("showOnStart"), "clickThrough": self.flag("clickThrough"),
            "autoFade": self.flag("autoFade"), "fadeLevel": self.fade_level(), "miniMode": self.flag("miniMode"), "streamMode": self.flag("streamMode"),
            "sound": self.flag("sound"), "tone": self.tone(), "volume": self.volume(), "popupAt": self.popup_at(), "size": self.size(),
            "hotkey": self.hotkey(), "screen": self.screen(), "version": env!("CARGO_PKG_VERSION"), "account": self.text("accountName"),
            "weekGoal": self.week_goal(), "friendAlerts": self.flag("friendAlerts") })
    }
    /// Whether this is a value the setting can have.
    fn fits(key: &str, value: &Value) -> bool {
        match key {
            "quietHours" | "showOnStart" | "clickThrough" | "autoFade" | "miniMode" | "sound" | "friendAlerts" | "streamMode" => value.is_boolean(),
            "weekGoal" => value.as_u64().is_some_and(|n| n <= 500),
            "quietFrom" | "quietTo" => value.as_u64().is_some_and(|h| h < 24),
            "fadeLevel" => value.is_number(),
            "size" => value.is_string(),
            "popupAt" => value.as_str().is_some_and(|at| POPUP_AT.contains(&at)),
            "volume" => value.as_u64().is_some_and(|v| v <= 100),
            "tone" => value.as_str().is_some_and(|t| TONES.contains(&t)),
            "hotkey" => value.as_str().is_some_and(hotkey_fits),
            "screen" => value.as_str().is_some_and(|name| name.len() < 200),
            "loginPath" => value.is_string() || value.is_null(),
            _ => false,
        }
    }
}

/// The data file, never written over when it can't be read: a damaged one is set aside, and the copy of
/// the save before it (.bak) is used.
struct Store { file: PathBuf, set_aside: bool }

impl Store {
    fn with(&self, end: &str) -> PathBuf { let mut name = self.file.clone().into_os_string(); name.push(end); name.into() }

    fn open(file: PathBuf) -> (Store, Data) {
        let mut store = Store { file, set_aside: false };
        let read = |file: PathBuf| std::fs::read(file).and_then(|raw| Ok(serde_json::from_slice::<Data>(&raw)?));
        let data = match read(store.file.clone()) {
            Ok(data) => data,
            Err(error) => {
                store.set_aside = error.kind() != std::io::ErrorKind::NotFound;
                read(store.with(".bak")).unwrap_or_default()
            }
        };
        (store, data)
    }

    fn save(&mut self, data: &Data, now: &DateTime<Local>) -> std::io::Result<()> {
        if let Some(folder) = self.file.parent() { std::fs::create_dir_all(folder)?; }
        if self.set_aside {
            let old = self.file.with_file_name(format!("companion-data-old-{}.json", now.format("%Y-%m-%dT%H-%M-%S-%3f")));
            if self.file.exists() { std::fs::rename(&self.file, old)?; } // (can't be moved: nothing is saved over it)
            self.set_aside = false;
        } else if self.file.exists() {
            std::fs::copy(&self.file, self.with(".bak"))?;
        }
        std::fs::write(self.with(".tmp"), serde_json::to_vec(data)?)?;
        std::fs::rename(self.with(".tmp"), &self.file)
    }
}

// --- The companion ---------------------------------------------------------------------------------

#[derive(Clone, Copy, PartialEq)]
enum Mode { Game, Hunts, History }

pub struct Core<H: Host> {
    pub host: H,
    store: Store,
    data: Data,
    identities: Vec<Identity>,
    identity: Option<Identity>,
    running: Option<Game>,            // the game Steam is running
    session: Option<Session>,         // the play session (end set: it closed, and gets one last look)
    looked_at: Option<u32>,           // the game the looks below are about
    known: Option<HashSet<String>>,   // everything seen unlocked in it (None: not looked yet)
    list: Option<Vec<Ach>>,           // its achievements as last seen
    defs: HashMap<u32, Vec<Def>>,     // each game's own list (the same all run)
    renewed: Option<(String, u32, bool)>, // whose games the helper was last asked to renew, for which game, at its start or end
    pending: Option<Job>,
    jobs: u64,
    mode: Mode,
    game_view: Value,                 // the last game view, for coming back to it
    challenge: Option<Value>,         // the weekly challenge as last heard, for whom
    challenge_asked: Option<i64>,     // when it was asked last (ms)
    // Each game's header picture (None: asked, no answer yet). Newer games keep it under a hashed folder
    // that only the Steam store knows; the helper asks the store.
    arts: HashMap<u32, Option<String>>,
    friends: Option<(u32, Value)>,    // friends' news in a game (the account's app-friends answer), and who has which
    friends_asked: Option<i64>,       // when it was asked last (ms)
    friends_asks: u32,                // asks since the game started (who has which: every FRIENDS_HAVE_EVERY)
    friends_seen: i64,                // friends' news up to here was closed (ms)
    marks: HashMap<u32, Value>,       // hunters' warnings on each game's achievements (the helper's hunt-notes answer)
    marks_asked: Option<(u32, Option<i64>)>, // the game they were asked for (again at each start of a game), and when (ms; None: they came)
    recap: Option<Value>,             // the last session's recap, till it's closed or another game starts
    update: Value,                    // the newer version of this app: { version, busy, failed } (null: none, or put off)
}

/// Steam's guides for a game, searched for an achievement's name (none: the game's guides).
fn guide(appid: u32, name: &str) -> String {
    let query: String = name.bytes().map(|b| if b.is_ascii_alphanumeric() { (b as char).to_string() } else { format!("%{b:02X}") }).collect();
    format!("https://steamcommunity.com/app/{appid}/guides/?searchText={query}")
}
/// Stream mode's card from a game view (ui/stream.html): nothing but the game, its progress and the goal ({}: no game).
fn stream_view(view: &Value) -> Value {
    if view["state"] != "ready" || view["total"].as_u64().unwrap_or(0) == 0 { return json!({}); }
    let goal = Some(&view["goal"]).filter(|goal| goal.is_object()).map(|goal| json!({ "name": goal["name"], "desc": goal["desc"],
        "icon": if goal["icon"].is_string() { &goal["icon"] } else { &goal["unlockedIcon"] }, "percent": goal["percent"], "focusMs": goal["focusMs"] }));
    json!({ "game": view["gameName"], "unlocked": view["unlocked"], "total": view["total"], "goal": goal, "at": view["at"] })
}
fn pct(percent: Option<f64>) -> String { percent.map_or(String::new(), |p| format!(" ({p}%)")) }
fn plural(n: usize, one: &str) -> String { format!("{n} {one}{}", if n == 1 { "" } else { "s" }) }
fn duration(ms: i64) -> String {
    let mins = (ms as f64 / 60000.0).round() as i64;
    if mins < 60 { format!("{mins}m") } else { format!("{}h {}m", mins / 60, mins % 60) }
}

impl<H: Host> Core<H> {
    pub fn new(host: H, file: PathBuf) -> Self {
        let (store, data) = Store::open(file);
        let mut core = Core { host, store, data, identities: vec![], identity: None, running: None, session: None, looked_at: None,
            known: None, list: None, defs: HashMap::new(), renewed: None, pending: None, jobs: 0, mode: Mode::Game, game_view: Value::Null, challenge: None, challenge_asked: None, arts: HashMap::new(),
            friends: None, friends_asked: None, friends_asks: 0, friends_seen: 0, marks: HashMap::new(), marks_asked: None, recap: None, update: Value::Null };
        core.find_identity();
        core
    }

    /// Whose achievements are shown (Steam names its files by this).
    pub fn accountid(&self) -> Option<String> { self.identity.as_ref().map(|who| who.accountid.clone()) }
    pub fn settings(&self) -> &Settings { &self.data.settings }
    fn ms(&self) -> i64 { self.host.now().timestamp_millis() }

    fn find_identity(&mut self) {
        self.identities = self.host.identities();
        let saved = self.data.settings.text("steamid");
        self.identity = self.identities.iter().find(|who| Some(who.steamid.as_str()) == saved).or(self.identities.first()).cloned();
    }

    fn save(&mut self) {
        let from = self.ms() - KEEP_MS;
        self.data.sessions.retain(|s| s.end.unwrap_or(s.start) > from);
        self.data.unlocks.retain(|u| u.time > from);
        let now = self.host.now();
        if let Err(error) = self.store.save(&self.data, &now) { crate::log(&format!("companion data: {error}")); }
    }

    // --- From outside: Steam, the clock, the windows ---

    pub fn game_changed(&mut self, game: Option<Game>) {
        (self.friends_asked, self.friends_asks) = (None, 0); // (another game: its friends' news at once)
        self.marks_asked = None;
        self.running = game;
        self.refresh();
    }

    /// Look at things now: a game that closed first gets its last look, for what was unlocked right before.
    pub fn refresh(&mut self) {
        if self.identity.is_none() { self.find_identity(); } // (Steam installed, or signed in to, since)
        let running = self.running.as_ref().map(|g| g.appid);
        match &mut self.session {
            Some(s) if s.end.is_some() => { if self.pending.is_none() { self.closed(); } }
            Some(s) if Some(s.appid) != running => {
                s.end = Some(self.host.now().timestamp_millis());
                let game = Game { appid: s.appid, name: s.name.clone() };
                self.take_local(&game);
                if self.identity.is_some() { self.start_job(game); } else { self.closed(); }
            }
            _ => self.look(),
        }
    }

    /// Steam noted something: its unlocks on top of what's shown, at once and without the helper.
    pub fn local_changed(&mut self) {
        let Some(game) = self.running.clone() else { return };
        if self.session.as_ref().is_some_and(|s| s.end.is_some()) { return; } // (its last look is under way)
        if self.take_local(&game) { self.show_game(&game); } else { self.refresh(); }
    }

    pub fn answered(&mut self, id: u64, outcome: Result<Answer, AskError>) {
        let Some(job) = self.pending.take_if(|job| job.id == id) else { return };
        let taken = match outcome {
            Ok(answer) => self.take_answer(&job, answer),
            Err(error) => Err(Some(error)),
        };
        if self.session.as_ref().is_some_and(|s| s.end.is_some()) { return self.closed(); }
        match taken {
            Ok(()) => self.show_game(&job.game),
            // What's known stays, with Steam's own latest.
            Err(_) if self.take_local(&job.game) => self.show_game(&job.game),
            Err(error) => {
                let note = match error {
                    Some(AskError::Human) => "Open cheevio.sylent.eu once to pass the human check.",
                    Some(AskError::Busy) => "The helper is busy — trying again later.",
                    Some(AskError::Net) => "Couldn't reach the helper. Check your connection.",
                    None => "Couldn't get your achievements for this game. Trying again in a few minutes.",
                };
                self.show(json!({ "state": "error", "persona": job.who.persona, "gameName": job.game.name, "note": note }));
            }
        }
    }

    pub fn defs_came(&mut self, appid: u32, defs: Vec<Def>) {
        self.defs.insert(appid, defs);
        if self.mode == Mode::Hunts { self.show_hunts(false); }
    }

    pub fn set_identity(&mut self, steamid: &str) {
        let Some(found) = self.identities.iter().find(|who| who.steamid == steamid).cloned() else { return };
        if self.identity.as_ref() == Some(&found) { return; }
        self.data.settings.0.insert("steamid".into(), json!(found.steamid));
        self.identity = Some(found);
        self.mode = Mode::Game;
        self.pending = None; // (an answer about the other account isn't for this one)
        self.forget();
        self.save();
        self.refresh();
    }

    pub fn toggle_hunt(&mut self, appid: u32, id: &str) {
        let hunts = self.data.hunts.entry(appid.to_string()).or_default();
        if let Some(at) = hunts.iter().position(|item| item == id) { hunts.remove(at); } else { hunts.push(id.to_string()); }
        if hunts.is_empty() { self.data.hunts.remove(&appid.to_string()); }
        // (No longer hunted: no longer the goal.)
        if self.data.goals.get(&appid.to_string()).is_some_and(|goal| goal == id) && !self.hunted(appid, id) {
            self.data.goals.remove(&appid.to_string());
            self.data.focus_since.remove(&appid.to_string());
        }
        self.saved_and_redrawn(appid);
    }

    /// The game's current goal: this one (hunted too), or none when it already was.
    pub fn toggle_goal(&mut self, appid: u32, id: &str) {
        let key = appid.to_string();
        if self.data.goals.get(&key).is_some_and(|goal| goal == id) { self.data.goals.remove(&key); self.data.focus_since.remove(&key); } else {
            self.data.goals.insert(key.clone(), id.to_string());
            self.data.focus_since.insert(key.clone(), self.ms());
            if !self.hunted(appid, id) { self.data.hunts.entry(key).or_default().push(id.to_string()); }
        }
        self.saved_and_redrawn(appid);
    }

    fn hunted(&self, appid: u32, id: &str) -> bool { self.data.hunts.get(&appid.to_string()).is_some_and(|ids| ids.iter().any(|i| i == id)) }

    fn saved_and_redrawn(&mut self, appid: u32) {
        // (Hunts, goals and notes: what the account keeps in step.)
        self.data.changed_at = self.ms();
        self.sync();
        self.save();
        if self.mode == Mode::Hunts { return self.show_hunts(false); }
        if let Some(game) = self.running.clone().filter(|g| g.appid == appid && self.list.is_some()) { self.show_game(&game); }
    }

    pub fn set_view(&mut self, mode: &str) {
        self.mode = match mode { "game" => Mode::Game, "hunts" => Mode::Hunts, "history" => Mode::History, _ => return };
        self.redraw();
    }

    /// Send what's on show again (a window just opened, or changed views).
    /// The player's note on an achievement (empty: none).
    pub fn set_note(&mut self, appid: u32, id: &str, text: &str) {
        let key = format!("{appid}:{id}");
        let text: String = text.trim().chars().take(NOTE_MAX).collect();
        if text.is_empty() { self.data.notes.remove(&key); } else { self.data.notes.insert(key, text); }
        self.saved_and_redrawn(appid);
    }

    // --- The Cheevio account ---

    /// Signed in (main.rs: the site allowed this app): its name shown, and a first sync.
    pub fn signed_in(&mut self, token: &str, name: &str) {
        self.data.account = Some(Account { token: token.into(), name: name.into(), fresh: true });
        self.data.settings.0.insert("accountName".into(), json!(name));
        self.save();
        self.host.settings_changed("account", &self.data.settings);
        self.sync();
    }

    pub fn sign_out(&mut self) {
        if let Some(account) = self.data.account.take() { self.host.sign_out(&account.token); }
        self.data.settings.0.remove("accountName");
        self.save();
        self.host.settings_changed("account", &self.data.settings);
    }

    /// Send the app's part (when signed in).
    pub fn sync(&mut self) {
        let Some(token) = self.data.account.as_ref().map(|a| a.token.clone()) else { return };
        // (Signed in here: Sync or Swim, every time.)
        let feats: Vec<&str> = self.data.feats.iter().map(String::as_str).chain(["sync-or-swim"]).collect();
        let mine = json!({ "hunts": self.data.hunts, "goals": self.data.goals, "notes": self.data.notes, "feats": feats, "at": self.data.changed_at });
        self.host.sync(&token, mine);
    }

    /// The account's answer: its copy (None: the sign-in has ended). Newer than ours: ours becomes it.
    /// Just signed in: both joined, ours first where they differ, and sent back.
    pub fn sync_came(&mut self, theirs: Option<Value>) {
        let Some(account) = self.data.account.clone() else { return };
        let Some(theirs) = theirs else {
            self.data.account = None;
            self.data.settings.0.remove("accountName");
            self.save();
            return self.host.settings_changed("account", &self.data.settings);
        };
        let hunts: Option<BTreeMap<String, Vec<String>>> = serde_json::from_value(theirs["hunts"].clone()).ok();
        let goals: Option<BTreeMap<String, String>> = serde_json::from_value(theirs["goals"].clone()).ok();
        let notes: Option<BTreeMap<String, String>> = serde_json::from_value(theirs["notes"].clone()).ok();
        let at = theirs["at"].as_i64().unwrap_or(0);
        // (Cheevos seen on another PC: kept here too, never lost.)
        for feat in serde_json::from_value::<Vec<String>>(theirs["feats"].clone()).unwrap_or_default() {
            if feat != "sync-or-swim" && !self.data.feats.contains(&feat) { self.data.feats.push(feat); }
        }
        if account.fresh {
            for (game, ids) in hunts.unwrap_or_default() {
                let mine = self.data.hunts.entry(game).or_default();
                for id in ids { if !mine.contains(&id) { mine.push(id); } }
            }
            for (game, id) in goals.unwrap_or_default() { self.data.goals.entry(game).or_insert(id); }
            for (key, note) in notes.unwrap_or_default() { self.data.notes.entry(key).or_insert(note); }
            if let Some(account) = self.data.account.as_mut() { account.fresh = false; }
            self.data.changed_at = self.ms();
            self.save();
            self.redraw_lists();
            return self.sync();
        }
        if at <= self.data.changed_at { return; }
        (self.data.hunts, self.data.goals, self.data.notes) = (hunts.unwrap_or_default(), goals.unwrap_or_default(), notes.unwrap_or_default());
        self.data.changed_at = at;
        self.save();
        self.redraw_lists();
    }

    /// Every second (main.rs): friends' news in the game running, asked again when due (signed in, Friend alerts on).
    pub fn tick(&mut self) {
        let (Some(token), Some(appid)) = (self.data.account.as_ref().map(|a| a.token.clone()), self.running.as_ref().map(|g| g.appid)) else { return };
        let now = self.ms();
        if !self.data.settings.flag("friendAlerts") || self.friends_asked.is_some_and(|at| now - at < FRIENDS_EVERY_MS) { return; }
        self.friends_asked = Some(now);
        let have = self.friends_asks % FRIENDS_HAVE_EVERY == 0;
        self.friends_asks += 1;
        self.host.ask_friends(&token, appid, have);
    }

    /// The account's app-friends answer for a game: { unlocks: [{ name, ach, achName, icon, at }], have? }. (Without
    /// `have`: who has which stays as last heard.)
    pub fn friends_came(&mut self, appid: u32, mut answer: Value) {
        if let Some((_, old)) = self.friends.as_ref().filter(|(id, _)| *id == appid) {
            if answer["have"].is_null() { answer["have"] = old["have"].clone(); }
        }
        self.friends = Some((appid, answer));
        self.redraw_game();
    }

    /// A game's warnings came (worker/social.js: huntNotes).
    pub fn marks_came(&mut self, appid: u32, answer: Value) {
        self.marks.insert(appid, answer);
        if self.marks_asked.is_some_and(|(id, _)| id == appid) { self.marks_asked = Some((appid, None)); }
        self.redraw_game();
    }

    /// What hunters say about an achievement, the worst first (the site's MARK_KINDS).
    fn warnings(&self, appid: u32, id: &str) -> Vec<&'static str> {
        let Some(said) = self.marks.get(&appid) else { return vec![] };
        [("gone", &said["marks"]["gone"]), ("miss", &said["missable"]), ("online", &said["marks"]["online"])].into_iter()
            .filter(|(_, marks)| marks[id]["count"].as_i64().unwrap_or(0) > 0).map(|(kind, _)| kind).collect()
    }

    /// Friends' news closed: only newer news shows.
    pub fn friends_seen(&mut self) { self.friends_seen = self.ms(); self.redraw_game(); }

    /// The session recap closed.
    pub fn close_recap(&mut self) { self.recap = None; if self.mode == Mode::Game { self.refresh(); } }

    /// The game view drawn anew, when that's what shows.
    fn redraw_game(&mut self) {
        if self.mode != Mode::Game { return; }
        if let Some(game) = self.running.clone().filter(|_| self.list.is_some()) { self.show_game(&game); }
    }

    /// Hunts, goals or notes came from elsewhere: whatever shows them, drawn anew.
    fn redraw_lists(&mut self) {
        match (&self.mode, self.running.clone().filter(|_| self.list.is_some())) {
            (Mode::Hunts, _) => self.show_hunts(false),
            (Mode::Game, Some(game)) => self.show_game(&game),
            _ => {}
        }
    }

    /// Whether the first-start tip is still to be seen.
    pub fn welcome_due(&self) -> bool { !self.data.welcomed }

    /// The first-start tip was closed: never shown again.
    pub fn welcomed(&mut self) {
        self.data.welcomed = true;
        self.save();
        self.redraw();
    }

    /// A newer version of this app, for the bar on every tab (null: put off till the next start).
    pub fn set_update(&mut self, update: Value) {
        self.update = update;
        self.redraw();
    }

    pub fn redraw(&mut self) {
        match self.mode {
            Mode::Game if self.game_view.is_null() => self.refresh(),
            Mode::Game => { let view = self.game_view.clone(); self.show(view); }
            Mode::Hunts => self.show_hunts(true),
            Mode::History => self.show_history(),
        }
    }

    pub fn set_setting(&mut self, key: &str, value: Value) {
        if !Settings::fits(key, &value) { return; }
        self.data.settings.0.insert(key.into(), value);
        // Quiet hours of their own (not the usual 23 to 8): Do Not Disturb, on Cheevio.
        if matches!(key, "quietFrom" | "quietTo") && (self.data.settings.hour("quietFrom"), self.data.settings.hour("quietTo")) != (23, 8) { self.earn("do-not-disturb"); }
        self.save();
        if key == "miniMode" { self.mode = Mode::Game; }
        self.host.settings_changed(key, &self.data.settings);
        if matches!(key, "miniMode" | "autoFade" | "fadeLevel" | "clickThrough") { self.redraw(); }
    }

    pub fn moved(&mut self, x: f64, y: f64) {
        if self.data.settings.pos() == Some((x, y)) { return; }
        self.data.settings.0.insert("pos".into(), json!([x, y]));
        self.save();
    }

    /// The app is quitting: the session under way is kept, without a toast.
    pub fn stop(&mut self) { self.pending = None; if self.end_session().is_some() { self.save(); } }

    // --- Looking ---

    fn forget(&mut self) { self.looked_at = None; self.known = None; self.list = None; self.renewed = None; }

    fn start_job(&mut self, game: Game) {
        let Some(who) = self.identity.clone() else { return };
        self.jobs += 1;
        let turn = (who.steamid.clone(), game.appid, self.session.as_ref().is_some_and(|s| s.end.is_some()));
        let renew = self.renewed.as_ref() != Some(&turn);
        self.renewed = Some(turn);
        let job = Job { id: self.jobs, who, renew, want_defs: !self.defs.contains_key(&game.appid), game };
        self.pending = Some(job.clone());
        self.host.ask(job);
    }

    fn look(&mut self) {
        self.track_session();
        let (Some(game), Some(who)) = (self.running.clone(), self.identity.clone()) else {
            self.forget();
            self.pending = None;
            let (persona, note) = match &self.identity {
                Some(who) => (Some(who.persona.clone()), "No game running."),
                None => (None, "Steam was not found on this PC."),
            };
            // What to play next: the installed games closest to 100% (their pictures asked for, as the game view's).
            let near = self.identity.as_ref().map(|who| self.host.near_done(&who.accountid)).unwrap_or_default();
            let mut play = Vec::new();
            for (game, unlocked, total) in near.into_iter().take(PLAY_NEXT_SHOWN) {
                if !self.arts.contains_key(&game.appid) { self.arts.insert(game.appid, None); self.host.ask_art(game.appid); }
                play.push(json!({ "appid": game.appid, "name": game.name, "unlocked": unlocked, "total": total,
                    "header": self.arts.get(&game.appid).cloned().flatten() }));
            }
            return self.show(json!({ "state": "idle", "persona": persona, "note": note, "play": play, "recap": self.recap, "week": self.week() }));
        };
        if self.looked_at != Some(game.appid) { self.known = None; self.list = None; self.looked_at = Some(game.appid); }
        // (Only before there's something to show: a later look changes the numbers in place.)
        if self.list.is_none() { self.show(json!({ "state": "loading", "persona": who.persona, "gameName": game.name })); }
        if self.pending.as_ref().is_some_and(|job| job.who == who && job.game.appid == game.appid) { return; } // (already asking)
        self.start_job(game);
    }

    /// The closed game had its last look: its session ends, and the look goes on to what runs now.
    fn closed(&mut self) { self.pending = None; self.look(); }

    /// Err(None): the answer says nothing about what's unlocked.
    fn take_answer(&mut self, job: &Job, answer: Answer) -> Result<(), Option<AskError>> {
        if let Some(defs) = answer.defs { self.defs.insert(job.game.appid, defs); }
        let defs = self.defs.get(&job.game.appid).map(Vec::as_slice).unwrap_or(&[]);
        let before = self.list.as_ref().filter(|_| self.looked_at == Some(job.game.appid));
        let list = match answer.list {
            Some(list) if !list.is_empty() || defs.is_empty() => list.into_iter().map(|a| {
                // (What this run already saw unlocked stays so, if the helper's answer is behind.)
                let seen = before.and_then(|list| list.iter().find(|b| b.id == a.id && b.achieved));
                match seen { Some(b) if !a.achieved => Ach { achieved: true, time: b.time, ..a }, _ => a }
            }).collect(),
            // No answer for this game, or an empty one though it has achievements (private, or Steam failed): Steam's
            // own files can still tell; else it's an error, not "none unlocked".
            _ if !defs.is_empty() && self.host.local_unlocks(&job.who.accountid, job.game.appid).is_some() =>
                before.cloned().unwrap_or_else(|| defs.iter().map(|d| Ach { id: d.id.clone(), name: d.name.clone(),
                    percent: d.percent, achieved: false, time: 0 }).collect()),
            _ => return Err(None),
        };
        self.take_in(&job.game, list);
        Ok(())
    }

    /// Steam's own latest on top of the list as last seen. false: there is no list of this game yet.
    fn take_local(&mut self, game: &Game) -> bool {
        if self.looked_at != Some(game.appid) { return false; }
        let Some(list) = self.list.clone() else { return false };
        self.take_in(game, list);
        true
    }

    /**
     * What a look found: new unlocks get a toast that names them, and a record for the summaries. New is what
     * wasn't there at the last look; at the first look of a game, only what Steam dates to this session. One
     * dated before the session is old news (the helper was behind), whenever it turns up.
     */
    fn take_in(&mut self, game: &Game, mut list: Vec<Ach>) {
        let Some(who) = self.identity.clone() else { return };
        if let Some(local) = self.host.local_unlocks(&who.accountid, game.appid) {
            for a in list.iter_mut().filter(|a| !a.achieved) {
                if let Some(time) = local.get(&a.id) { a.achieved = true; a.time = *time; }
            }
        }
        let now = self.ms();
        let start = self.session.as_ref().filter(|s| s.appid == game.appid).map_or(now, |s| s.start);
        let mut fresh = Vec::new();
        for a in list.iter().filter(|a| a.achieved) {
            let at = a.time * 1000;
            let new = match &self.known {
                Some(known) => !known.contains(&a.id) && (at == 0 || at >= start - EARLY_MS),
                None => at >= start,
            };
            let had = |u: &Unlock| u.appid == game.appid && u.id == a.id && u.steamid.as_ref().is_none_or(|id| *id == who.steamid);
            if new && !self.data.unlocks.iter().any(had) {
                fresh.push(Unlock { appid: game.appid, id: a.id.clone(), name: a.name.clone(), game: Some(game.name.clone()),
                    steamid: Some(who.steamid.clone()), percent: a.percent, time: if at > 0 { at } else { now } });
            }
        }
        // (Added to, never taken from: an older answer after a newer one mustn't make anything new again.)
        self.known.get_or_insert_default().extend(list.iter().filter(|a| a.achieved).map(|a| a.id.clone()));
        self.list = Some(list);
        self.looked_at = Some(game.appid);
        if fresh.is_empty() { return; }
        // The app's cheevos on Cheevio: the game's goal unlocked (Called It), an unlock in quiet hours (Silent Night).
        if fresh.iter().any(|u| self.data.goals.get(&u.appid.to_string()).is_some_and(|goal| *goal == u.id)) { self.earn("called-it"); }
        if self.quiet() { self.earn("silent-night"); }
        let names: Vec<String> = fresh.iter().take(3).map(|u| {
            let hidden = self.def(game.appid, &u.id).is_some_and(|d| d.hidden);
            format!("{}{}", if hidden { "Hidden achievement" } else { &u.name }, pct(u.percent))
        }).collect();
        let more = if fresh.len() > 3 { format!(" and {} more", fresh.len() - 3) } else { String::new() };
        if !self.quiet() {
            let first = &fresh[0];
            let def = self.def(game.appid, &first.id);
            let pop = json!({ "kind": "unlock", "at": self.data.settings.popup_at(), "screen": self.data.settings.screen(), "name": if def.is_some_and(|d| d.hidden) { "Hidden achievement" } else { &first.name }, "percent": first.percent,
                "icon": def.and_then(|d| d.unlocked_icon.as_ref().or(d.icon.as_ref())), "game": game.name, "more": fresh.len() - 1,
                "url": self.url(game.appid) });
            self.host.popup(&format!("{}{more} — {}", names.join(", "), game.name), pop);
        }
        if self.data.settings.flag("sound") && !self.quiet() { let tone = self.data.settings.tone().to_string(); self.host.chime(&tone, self.data.settings.volume()); }
        if let Some(token) = self.data.account.as_ref().map(|a| a.token.clone()) {
            for u in fresh.iter().take(SHARED_MAX) { self.host.share_unlock(&token, json!({ "appid": u.appid, "id": u.id, "time": u.time / 1000 })); }
        }
        self.data.unlocks.append(&mut fresh);
        self.save();
    }

    /// One of the app's cheevos on Cheevio seen (kept with the hunts, and sent: js/app.js syncAccount unlocks it).
    fn earn(&mut self, feat: &str) {
        if self.data.feats.iter().any(|f| f == feat) { return; }
        self.data.feats.push(feat.into());
        self.data.changed_at = self.ms();
        self.sync();
    }

    fn def(&self, appid: u32, id: &str) -> Option<&Def> { self.defs.get(&appid)?.iter().find(|d| d.id == id) }

    // --- Playtime and the summaries ---

    fn end_session(&mut self) -> Option<Session> {
        let mut ended = self.session.take()?;
        ended.end.get_or_insert(self.host.now().timestamp_millis());
        self.data.sessions.push(ended.clone());
        Some(ended)
    }

    /// Open or close the play session to match the game running now, and say what a closed one brought.
    fn track_session(&mut self) {
        let same = match (&self.session, &self.running) {
            (Some(s), Some(g)) => s.end.is_none() && s.appid == g.appid, (None, None) => true, _ => false };
        if same { return; }
        if let Some(ended) = self.end_session() {
            let played = ended.end.unwrap_or(ended.start) - ended.start;
            if played >= 3 * 3600 * 1000 { self.earn("overtime"); } // 3 hours in one go: Overtime, on Cheevio
            if played >= 60000 { // (not for blinks under a minute)
                let count = self.data.unlocks.iter().filter(|u| u.appid == ended.appid && u.time >= ended.start - EARLY_MS).count();
                let got = if count > 0 { format!(" · {} unlocked", plural(count, "achievement")) } else { String::new() };
                // The recap card (the idle view): progress before and after, from the game's list as last seen.
                let list = self.list.as_ref().filter(|_| self.looked_at == Some(ended.appid));
                let (after, total) = list.map_or((0, 0), |l| (l.iter().filter(|a| a.achieved).count(), l.len()));
                let icons: Vec<Value> = self.data.unlocks.iter().filter(|u| u.appid == ended.appid && u.time >= ended.start - EARLY_MS).take(RECAP_ICONS)
                    .filter_map(|u| self.def(ended.appid, &u.id).and_then(|d| d.unlocked_icon.clone().or(d.icon.clone()))).map(Value::from).collect();
                self.recap = Some(json!({ "appid": ended.appid, "game": ended.name, "played": duration(played), "got": count,
                    "before": after.saturating_sub(count), "after": after, "total": total, "icons": icons,
                    "header": self.arts.get(&ended.appid).cloned().flatten() }));
                if !self.quiet() {
                    let pop = json!({ "kind": "session", "at": self.data.settings.popup_at(), "screen": self.data.settings.screen(), "game": ended.name, "played": duration(played),
                        "got": count, "url": self.url(ended.appid) });
                    self.host.popup(&format!("{}: {} played{got}", ended.name, duration(played)), pop);
                }
            }
        }
        if let Some(game) = self.running.clone() {
            self.recap = None; // (another game on: the last one's recap is done)
            self.data.games.insert(game.appid.to_string(), game.name.clone()); // (for the hunt list and history)
            self.session = Some(Session { appid: game.appid, name: game.name, start: self.ms(), end: None });
        }
        self.save();
    }

    /// Milliseconds played since `from` (of one game, or of all), and how many games.
    fn played(&self, from: i64, appid: Option<u32>) -> (i64, usize) {
        let now = self.ms();
        let mut games = HashSet::new();
        let mut total = 0;
        for s in self.data.sessions.iter().chain(&self.session).filter(|s| appid.is_none_or(|id| id == s.appid)) {
            let ms = s.end.unwrap_or(now).min(now) - s.start.max(from);
            if ms > 0 { total += ms; games.insert(s.appid); }
        }
        (total, games.len())
    }

    fn day_start(&self) -> i64 {
        let now = self.host.now();
        now.date_naive().and_hms_opt(0, 0, 0).and_then(|at| Local.from_local_datetime(&at).earliest())
            .map_or(now.timestamp_millis() - now.num_seconds_from_midnight() as i64 * 1000, |at| at.timestamp_millis())
    }

    /// This week's start (Monday 00:00).
    // shortcut: a week with a clock change starts an hour off; count calendar days if that ever matters.
    fn week_start(&self) -> i64 { self.day_start() - self.host.now().weekday().num_days_from_monday() as i64 * 24 * 3600 * 1000 }

    /// The weekly goal: unlocks this week (this Steam user's) of how many (null: no goal), and days left.
    fn week(&self) -> Value {
        let goal = self.data.settings.week_goal();
        if goal == 0 { return Value::Null; }
        let (from, me) = (self.week_start(), self.identity.as_ref().map(|who| who.steamid.as_str()));
        let done = self.data.unlocks.iter().filter(|u| u.time >= from && u.steamid.as_deref().is_none_or(|id| Some(id) == me)).count();
        json!({ "done": done, "goal": goal, "daysLeft": 7 - self.host.now().weekday().num_days_from_monday() })
    }

    fn quiet_at(&self, hour: u32) -> bool {
        let (from, to) = (self.data.settings.hour("quietFrom"), self.data.settings.hour("quietTo"));
        // (The same hour at both ends: no quiet hours. From > to: over midnight.)
        self.data.settings.flag("quietHours") && from != to && if from < to { hour >= from && hour < to } else { hour >= from || hour < to }
    }
    fn quiet(&self) -> bool { self.quiet_at(self.host.now().hour()) }

    // --- The views (ui/companion.html draws them) ---

    fn url(&self, appid: u32) -> String {
        format!("{SITE}?u={}&app={appid}&from=app", self.identity.as_ref().map_or("", |who| &who.steamid))
    }

    fn game_name(&self, appid: u32) -> String {
        self.data.games.get(&appid.to_string()).cloned().unwrap_or_else(|| format!("App {appid}"))
    }

    /// Game views are kept always, but reach the window only in game mode: a look mustn't pull anyone out of a list.
    fn show(&mut self, view: Value) {
        self.game_view = view.clone();
        self.host.stream(stream_view(&view));
        if self.mode == Mode::Game { self.deliver(view.clone()); }
        let text = match view["state"].as_str() {
            Some("ready") => {
                let next = view["next"].get(0).map_or(String::new(), |a| format!(" · next: {}{}", a["name"].as_str().unwrap_or(""), pct(a["percent"].as_f64())));
                format!("{}: {}/{}{next}", view["gameName"].as_str().unwrap_or(""), view["unlocked"], view["total"])
            }
            Some("loading") => format!("{}…", view["gameName"].as_str().unwrap_or("")),
            _ => view["note"].as_str().unwrap_or("").to_string(),
        };
        let left = (view["state"] == "ready").then(|| view["total"].as_u64().unwrap_or(0).saturating_sub(view["unlocked"].as_u64().unwrap_or(0)));
        self.host.status(&format!("Cheevio Companion — {text}"), left);
    }

    fn deliver(&mut self, mut view: Value) {
        let set = &self.data.settings;
        let solid = !set.flag("autoFade") || set.flag("clickThrough"); // (click-through: no mouse to wake it, so it stays solid)
        view["mini"] = json!(set.flag("miniMode"));
        view["fade"] = json!(if solid { 1.0 } else { set.fade_level() });
        view["steamid"] = json!(self.identity.as_ref().map(|who| &who.steamid));
        view["identities"] = self.identities.iter().map(|who| json!({ "steamid": who.steamid, "persona": who.persona })).collect();
        if !self.update.is_null() { view["update"] = self.update.clone(); }
        if !self.data.welcomed { view["welcome"] = json!(set.hotkey()); }
        self.host.view(view);
    }

    fn show_game(&mut self, game: &Game) {
        let due = self.challenge_asked.is_none_or(|at| self.ms() - at >= CHALLENGE_EVERY_MS);
        if let Some(steamid) = self.identity.as_ref().map(|who| who.steamid.clone()).filter(|_| due) {
            self.challenge_asked = Some(self.ms());
            self.host.ask_challenge(&steamid);
        }
        if !self.arts.contains_key(&game.appid) {
            self.arts.insert(game.appid, None);
            self.host.ask_art(game.appid);
        }
        let now = self.ms();
        if self.marks_asked.is_none_or(|(id, at)| id != game.appid || at.is_some_and(|at| now - at >= MARKS_RETRY_MS)) {
            self.marks_asked = Some((game.appid, Some(now)));
            self.host.ask_marks(game.appid);
        }
        let (Some(list), Some(who)) = (&self.list, &self.identity) else { return };
        let hunts = self.data.hunts.get(&game.appid.to_string()).cloned().unwrap_or_default();
        // Friends (Friend alerts on): who has which, and their latest unlock here, while it's news and not closed.
        let friends = self.friends.as_ref().filter(|(id, _)| *id == game.appid && self.data.settings.flag("friendAlerts")).map(|(_, f)| f);
        let news = friends.and_then(|f| f["unlocks"].as_array()).and_then(|all| all.iter()
            .find(|u| u["at"].as_i64().is_some_and(|at| at > self.friends_seen && at > now - FRIEND_NEWS_MS)))
            .map(|u| {
                let ach = u["ach"].as_str().unwrap_or("");
                // (One that's hidden to this player: not spoiled.)
                let hidden = self.def(game.appid, ach).is_some_and(|d| d.hidden) && !list.iter().any(|a| a.id == ach && a.achieved);
                json!({ "name": u["name"], "achName": if hidden { json!("a hidden achievement") } else { u["achName"].clone() },
                    "icon": if hidden { Value::Null } else { u["icon"].clone() }, "at": u["at"] })
            });
        let mut next: Vec<&Ach> = list.iter().filter(|a| !a.achieved).collect();
        // Hunted first, then rarest first; what can't be unlocked anymore last (not hunted).
        let gone: HashSet<&str> = next.iter().filter(|a| !hunts.contains(&a.id) && self.warnings(game.appid, &a.id).contains(&"gone")).map(|a| a.id.as_str()).collect();
        next.sort_by(|a, b| hunts.contains(&b.id).cmp(&hunts.contains(&a.id))
            .then(gone.contains(a.id.as_str()).cmp(&gone.contains(b.id.as_str())))
            .then(a.percent.unwrap_or(100.0).total_cmp(&b.percent.unwrap_or(100.0))));
        let item = |a: &Ach| {
            let mut item = self.about(game.appid, &a.id, &a.name, a.percent);
            item["hunted"] = json!(hunts.contains(&a.id));
            item["friends"] = friends.map_or(Value::Null, |f| f["have"][&a.id].clone());
            item
        };
        // The goal (still locked) on top; not again in the list.
        let goal = self.data.goals.get(&game.appid.to_string()).and_then(|id| next.iter().find(|a| a.id == *id)).map(|a| {
            // Focus: the time played since it became the goal (the page counts on from "at" while the game runs).
            let since = self.data.focus_since.get(&game.appid.to_string()).copied().unwrap_or(now);
            let mut goal = item(a);
            goal["focusMs"] = json!(self.played(since, Some(game.appid)).0);
            goal["unlockedIcon"] = json!(self.def(game.appid, &a.id).and_then(|d| d.unlocked_icon.as_ref()));
            goal
        });
        let next: Vec<Value> = next.iter().filter(|a| goal.as_ref().is_none_or(|g| g["id"] != a.id)).take(NEXT_SHOWN).map(|a| item(a)).collect();
        let challenge = self.challenge.as_ref().filter(|c| c["steamid"] == who.steamid.as_str()).cloned();
        let view = json!({ "state": "ready", "persona": who.persona, "gameName": game.name, "appid": game.appid, "url": self.url(game.appid),
            "unlocked": list.iter().filter(|a| a.achieved).count(), "total": list.len(), "next": next, "goal": goal, "challenge": challenge,
            "header": self.arts.get(&game.appid).cloned().flatten(), "friendNews": news, "week": self.week(), "at": now,
            "playedToday": duration(self.played(self.day_start(), Some(game.appid)).0),
            "note": if list.is_empty() { Some("No achievement data for this game yet.") } else { None } });
        self.show(view);
    }

    /// One achievement as a row shows it: what it is, how to get it, and the player's note.
    fn about(&self, appid: u32, id: &str, name: &str, percent: Option<f64>) -> Value {
        let def = self.def(appid, id);
        let hidden = def.is_some_and(|d| d.hidden);
        let desc = def.map_or("", |d| d.description.as_str());
        // A hidden one's name and description: only shown while the mouse is on it.
        let reveal = (hidden && !desc.is_empty()).then(|| format!("{name}: {desc}"));
        json!({ "id": id, "percent": percent, "icon": def.and_then(|d| d.icon.as_ref()),
            "name": if hidden { "Hidden achievement" } else { name }, "guide": guide(appid, if hidden { "" } else { name }),
            "desc": if hidden { None } else { Some(desc).filter(|d| !d.is_empty()) }, "reveal": reveal,
            "memo": self.data.notes.get(&format!("{appid}:{id}")),
            // (A hidden one's: they could give it away.)
            "warn": if hidden { vec![] } else { self.warnings(appid, id) } })
    }

    /// Every starred achievement, by game. (ask: have the missing names fetched; they're drawn in when they come.)
    fn show_hunts(&mut self, ask: bool) {
        let mut groups = Vec::new();
        for (key, ids) in &self.data.hunts {
            let Ok(appid) = key.parse::<u32>() else { continue };
            if ask && !self.defs.contains_key(&appid) { self.host.ask_defs(appid); }
            let items: Vec<Value> = ids.iter().map(|id| {
                let mut item = match self.def(appid, id) {
                    Some(d) => self.about(appid, id, &d.name, d.percent),
                    // (Not known yet: its id is no name to search guides for.)
                    None => { let mut item = self.about(appid, id, &format!("Achievement {id}"), None); item["guide"] = json!(guide(appid, "")); item }
                };
                item["appid"] = json!(appid); item["url"] = json!(self.url(appid));
                item["goal"] = json!(self.data.goals.get(key).is_some_and(|g| g == id));
                item
            }).collect();
            groups.push(json!({ "appid": appid, "name": self.game_name(appid), "url": self.url(appid), "items": items }));
        }
        let note = groups.is_empty().then_some("No hunted achievements yet. Star one with ★ in the game view.");
        self.deliver(json!({ "state": "hunts", "groups": groups, "note": note }));
    }

    /// A game's header picture came: drawn in if that game is on show.
    pub fn art_came(&mut self, appid: u32, header: &str) {
        if !header.starts_with("https://") { return; }
        self.arts.insert(appid, Some(header.to_string()));
        if self.game_view["appid"] == appid {
            self.game_view["header"] = json!(header);
            if self.mode == Mode::Game { let view = self.game_view.clone(); self.show(view); }
        }
    }

    /// The helper's /challenge answer for `steamid`: what the window shows of it (the player's place among the
    /// group's members, when they're one).
    pub fn challenge_came(&mut self, steamid: &str, answer: Value) {
        let (c, me) = (&answer["challenge"], &answer["me"]);
        if !c["name"].is_string() { return; }
        let players = answer["players"].as_array().map_or(&[][..], Vec::as_slice);
        let rank = players.iter().position(|p| p["steamid"] == steamid).map(|at| at + 1);
        let value = me["value"].as_f64().unwrap_or(0.0);
        let unit = &c["unit"][if value == 1.0 { 0 } else { 1 }];
        self.challenge = Some(json!({ "steamid": steamid, "name": c["name"], "emblem": c["emblem"], "end": answer["week"]["end"],
            "value": value, "unit": unit, "plus": c["plus"] == true, "rank": rank, "member": me["member"] == true }));
        if self.mode == Mode::Game { if let Some(game) = self.running.clone().filter(|_| self.list.is_some()) { self.show_game(&game); } }
    }

    fn show_history(&mut self) {
        let mut latest: Vec<&Unlock> = self.data.unlocks.iter().collect();
        latest.sort_by_key(|u| -u.time);
        let entries: Vec<Value> = latest.into_iter().take(HISTORY_SHOWN).map(|u| json!({ "id": u.id, "appid": u.appid, "name": u.name,
            "percent": u.percent, "game": u.game.clone().unwrap_or_else(|| self.game_name(u.appid)), "time": u.time, "url": self.url(u.appid) })).collect();
        let note = entries.is_empty().then_some("No unlocks recorded yet.");
        let current = self.running.as_ref().map(|g| g.appid);
        self.deliver(json!({ "state": "history", "entries": entries, "note": note, "current": current }));
    }
}
