//! The companion itself: which game is on, what's unlocked, what to say about it, and what to remember.
//! No windows, network or files of Steam here: those are the Host's (main.rs), so the tests below can play it.
//! One message at a time (main.rs: the engine thread). A look at a game is a Job the Host carries out
//! meanwhile; its answer comes back to `answered`, and one that no longer fits is dropped.

use crate::steam::{Game, Identity};
use chrono::{DateTime, Datelike, Duration, Local, TimeZone, Timelike};
use serde::{Deserialize, Serialize};
use serde_json::{json, Map, Value};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::PathBuf;

const SITE: &str = "https://cheevio.sylent.eu/";
const NEXT_SHOWN: usize = 5;
const HISTORY_SHOWN: usize = 30;
const KEEP_MS: i64 = 30 * 24 * 3600 * 1000; // sessions and unlocks are kept 30 days
const EARLY_MS: i64 = 10 * 60 * 1000;       // an unlock dated up to this long before the session is still its own (clocks differ)
const TITLE: &str = "Cheevio companion";

#[derive(Clone, Debug)]
pub struct Ach { pub id: String, pub name: String, pub percent: Option<f64>, pub achieved: bool, pub time: i64 }

/// An achievement as the game has it. (icon: the locked one's.)
#[derive(Clone, Debug)]
pub struct Def { pub id: String, pub name: String, pub percent: Option<f64>, pub hidden: bool, pub icon: Option<String> }

/// One look at one game for one player. renew: have the helper renew its list of their games first.
#[derive(Clone, Debug)]
pub struct Job { pub id: u64, pub who: Identity, pub game: Game, pub renew: bool, pub want_defs: bool }

/// list None: the helper had nothing for this game. defs None: not asked for.
pub struct Answer { pub list: Option<Vec<Ach>>, pub defs: Option<Vec<Def>> }

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum AskError { Human, Busy, Net }

pub trait Host {
    fn now(&self) -> DateTime<Local>;
    fn toast(&mut self, title: &str, body: &str);
    fn chime(&mut self);
    /// Look at a game; `answered` gets the outcome.
    fn ask(&mut self, job: Job);
    /// A game's achievements, for the hunt list; `defs_came` gets them.
    fn ask_defs(&mut self, appid: u32);
    fn view(&mut self, view: Value);
    fn status(&mut self, text: &str);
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
    summary_shown: Option<String>, weekly_shown: Option<String>, settings: Settings,
}

#[derive(Clone, Default, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Settings(Map<String, Value>);

impl Settings {
    pub fn flag(&self, key: &str) -> bool {
        self.0.get(key).and_then(Value::as_bool).unwrap_or(matches!(key, "quietHours" | "autoFade"))
    }
    fn hour(&self, key: &str) -> u32 {
        let usual = match key { "quietFrom" => 23, "quietTo" => 8, _ => 21 };
        self.0.get(key).and_then(Value::as_u64).filter(|h| *h < 24).map_or(usual, |h| h as u32)
    }
    pub fn fade_level(&self) -> f64 { self.0.get("fadeLevel").and_then(Value::as_f64).map_or(0.5, |level| level.clamp(0.1, 1.0)) }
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
            "summaryHour": self.hour("summaryHour"), "showOnStart": self.flag("showOnStart"), "clickThrough": self.flag("clickThrough"),
            "autoFade": self.flag("autoFade"), "fadeLevel": self.fade_level(), "miniMode": self.flag("miniMode"),
            "sound": self.flag("sound"), "size": self.size() })
    }
    /// Whether this is a value the setting can have.
    fn fits(key: &str, value: &Value) -> bool {
        match key {
            "quietHours" | "showOnStart" | "clickThrough" | "autoFade" | "miniMode" | "sound" => value.is_boolean(),
            "quietFrom" | "quietTo" | "summaryHour" => value.as_u64().is_some_and(|h| h < 24),
            "fadeLevel" => value.is_number(),
            "size" => value.is_string(),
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
}

fn pct(percent: Option<f64>) -> String { percent.map_or(String::new(), |p| format!(" ({p}%)")) }
fn plural(n: usize, one: &str) -> String { format!("{n} {one}{}", if n == 1 { "" } else { "s" }) }
fn duration(ms: i64) -> String {
    let mins = (ms as f64 / 60000.0).round() as i64;
    if mins < 60 { format!("{mins}m") } else { format!("{}h {}m", mins / 60, mins % 60) }
}
fn day(at: &DateTime<Local>) -> String { at.format("%a %b %d %Y").to_string() }

impl<H: Host> Core<H> {
    pub fn new(host: H, file: PathBuf) -> Self {
        let (store, data) = Store::open(file);
        let mut core = Core { host, store, data, identities: vec![], identity: None, running: None, session: None, looked_at: None,
            known: None, list: None, defs: HashMap::new(), renewed: None, pending: None, jobs: 0, mode: Mode::Game, game_view: Value::Null };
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
        if let Err(error) = self.store.save(&self.data, &now) { eprintln!("companion data: {error}"); }
    }

    // --- From outside: Steam, the clock, the windows ---

    pub fn game_changed(&mut self, game: Option<Game>) { self.running = game; self.refresh(); }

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
            Ok(()) => { self.show_game(&job.game); self.summaries(); }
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
        self.save();
        if self.mode == Mode::Hunts { return self.show_hunts(false); }
        if let Some(game) = self.running.clone().filter(|g| g.appid == appid && self.list.is_some()) { self.show_game(&game); }
    }

    pub fn set_view(&mut self, mode: &str) {
        self.mode = match mode { "game" => Mode::Game, "hunts" => Mode::Hunts, "history" => Mode::History, _ => return };
        self.redraw();
    }

    /// Send what's on show again (a window just opened, or changed views).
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
            self.show(json!({ "state": "idle", "persona": persona, "note": note }));
            return self.summaries();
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
        let names: Vec<String> = fresh.iter().take(3).map(|u| {
            let hidden = self.def(game.appid, &u.id).is_some_and(|d| d.hidden);
            format!("{}{}", if hidden { "Hidden achievement" } else { &u.name }, pct(u.percent))
        }).collect();
        let more = if fresh.len() > 3 { format!(" and {} more", fresh.len() - 3) } else { String::new() };
        self.toast(&format!("{}{more} — {}", names.join(", "), game.name));
        if self.data.settings.flag("sound") && !self.quiet() { self.host.chime(); }
        self.data.unlocks.append(&mut fresh);
        self.save();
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
            if played >= 60000 { // (not for blinks under a minute)
                let got = self.data.unlocks.iter().filter(|u| u.appid == ended.appid && u.time >= ended.start - EARLY_MS).count();
                let got = if got > 0 { format!(" · {} unlocked", plural(got, "achievement")) } else { String::new() };
                self.toast(&format!("{}: {} played{got}", ended.name, duration(played)));
            }
        }
        if let Some(game) = self.running.clone() {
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

    fn quiet_at(&self, hour: u32) -> bool {
        let (from, to) = (self.data.settings.hour("quietFrom"), self.data.settings.hour("quietTo"));
        // (The same hour at both ends: no quiet hours. From > to: over midnight.)
        self.data.settings.flag("quietHours") && from != to && if from < to { hour >= from && hour < to } else { hour >= from || hour < to }
    }
    fn quiet(&self) -> bool { self.quiet_at(self.host.now().hour()) }
    fn toast(&mut self, body: &str) { if !self.quiet() { self.host.toast(TITLE, body); } }

    /// The hour the summaries come at: the chosen one, or when that falls in the quiet hours, the last one before them.
    fn summary_hour(&self) -> u32 {
        let chosen = self.data.settings.hour("summaryHour");
        (0..24).map(|back| (chosen + 24 - back) % 24).find(|hour| !self.quiet_at(*hour)).unwrap_or(chosen)
    }

    /// One toast an evening (what today brought), and one on Sundays (the last 7 days). None in the quiet hours.
    fn summaries(&mut self) {
        let now = self.host.now();
        if self.quiet() || now.hour() < self.summary_hour() { return; }
        let today = day(&now);
        if self.data.summary_shown.as_ref() != Some(&today) {
            if let Some(text) = self.summary("Today", self.day_start(), false) {
                self.data.summary_shown = Some(today.clone());
                self.save();
                self.toast(&text);
            }
        }
        if now.weekday() == chrono::Weekday::Sun && self.data.weekly_shown.as_ref() != Some(&today) {
            if let Some(text) = self.summary("This week", (now - Duration::days(7)).timestamp_millis(), true) {
                self.data.weekly_shown = Some(today);
                self.save();
                self.toast(&text);
            }
        }
    }

    fn summary(&self, when: &str, from: i64, with_games: bool) -> Option<String> {
        let (played, games) = self.played(from, None);
        let got: Vec<&Unlock> = self.data.unlocks.iter().filter(|u| u.time >= from).collect();
        if played == 0 && got.is_empty() { return None; } // (nothing happened: stay quiet)
        let mut parts = vec![format!("{when}: {} played", duration(played))];
        if with_games { parts.push(plural(games, "game")); }
        if !got.is_empty() { parts.push(format!("{} unlocked", plural(got.len(), "achievement"))); }
        let rarest = got.iter().filter(|u| u.percent.is_some()).min_by(|a, b| a.percent.partial_cmp(&b.percent).unwrap_or(std::cmp::Ordering::Equal));
        if let Some(u) = rarest { parts.push(format!("rarest: {}{}", u.name, pct(u.percent))); }
        Some(parts.join(" · "))
    }

    // --- The views (ui/companion.html draws them) ---

    fn url(&self, appid: u32) -> String {
        format!("{SITE}?u={}&app={appid}", self.identity.as_ref().map_or("", |who| &who.steamid))
    }

    fn game_name(&self, appid: u32) -> String {
        self.data.games.get(&appid.to_string()).cloned().unwrap_or_else(|| format!("App {appid}"))
    }

    /// Game views are kept always, but reach the window only in game mode: a look mustn't pull anyone out of a list.
    fn show(&mut self, view: Value) {
        self.game_view = view.clone();
        if self.mode == Mode::Game { self.deliver(view.clone()); }
        let text = match view["state"].as_str() {
            Some("ready") => {
                let next = view["next"].get(0).map_or(String::new(), |a| format!(" · next: {}{}", a["name"].as_str().unwrap_or(""), pct(a["percent"].as_f64())));
                format!("{}: {}/{}{next}", view["gameName"].as_str().unwrap_or(""), view["unlocked"], view["total"])
            }
            Some("loading") => format!("{}…", view["gameName"].as_str().unwrap_or("")),
            _ => view["note"].as_str().unwrap_or("").to_string(),
        };
        self.host.status(&format!("Cheevio — {text}"));
    }

    fn deliver(&mut self, mut view: Value) {
        let set = &self.data.settings;
        let solid = !set.flag("autoFade") || set.flag("clickThrough"); // (click-through: no mouse to wake it, so it stays solid)
        view["mini"] = json!(set.flag("miniMode"));
        view["fade"] = json!(if solid { 1.0 } else { set.fade_level() });
        view["steamid"] = json!(self.identity.as_ref().map(|who| &who.steamid));
        view["identities"] = self.identities.iter().map(|who| json!({ "steamid": who.steamid, "persona": who.persona })).collect();
        self.host.view(view);
    }

    fn show_game(&mut self, game: &Game) {
        let (Some(list), Some(who)) = (&self.list, &self.identity) else { return };
        let hunts = self.data.hunts.get(&game.appid.to_string()).cloned().unwrap_or_default();
        let mut next: Vec<&Ach> = list.iter().filter(|a| !a.achieved).collect();
        // Hunted first, then rarest first.
        next.sort_by(|a, b| hunts.contains(&b.id).cmp(&hunts.contains(&a.id))
            .then(a.percent.unwrap_or(100.0).total_cmp(&b.percent.unwrap_or(100.0))));
        let next: Vec<Value> = next.into_iter().take(NEXT_SHOWN).map(|a| {
            let def = self.def(game.appid, &a.id);
            json!({ "id": a.id, "percent": a.percent, "hunted": hunts.contains(&a.id), "icon": def.and_then(|d| d.icon.as_ref()),
                "name": if def.is_some_and(|d| d.hidden) { "Hidden achievement" } else { &a.name } })
        }).collect();
        let view = json!({ "state": "ready", "persona": who.persona, "gameName": game.name, "appid": game.appid, "url": self.url(game.appid),
            "unlocked": list.iter().filter(|a| a.achieved).count(), "total": list.len(), "next": next,
            "playedToday": duration(self.played(self.day_start(), Some(game.appid)).0),
            "note": if list.is_empty() { Some("No achievement data for this game yet.") } else { None } });
        self.show(view);
    }

    /// Every starred achievement, by game. (ask: have the missing names fetched; they're drawn in when they come.)
    fn show_hunts(&mut self, ask: bool) {
        let mut groups = Vec::new();
        for (key, ids) in &self.data.hunts {
            let Ok(appid) = key.parse::<u32>() else { continue };
            if ask && !self.defs.contains_key(&appid) { self.host.ask_defs(appid); }
            let items: Vec<Value> = ids.iter().map(|id| {
                let name = match self.def(appid, id) {
                    Some(d) if d.hidden => "Hidden achievement".to_string(), Some(d) => d.name.clone(), None => format!("Achievement {id}") };
                json!({ "id": id, "appid": appid, "url": self.url(appid), "name": name })
            }).collect();
            groups.push(json!({ "appid": appid, "name": self.game_name(appid), "url": self.url(appid), "items": items }));
        }
        let note = groups.is_empty().then_some("No hunted achievements yet. Star one with ★ in the game view.");
        self.deliver(json!({ "state": "hunts", "groups": groups, "note": note }));
    }

    fn show_history(&mut self) {
        let mut latest: Vec<&Unlock> = self.data.unlocks.iter().collect();
        latest.sort_by_key(|u| -u.time);
        let entries: Vec<Value> = latest.into_iter().take(HISTORY_SHOWN).map(|u| json!({ "id": u.id, "appid": u.appid, "name": u.name,
            "percent": u.percent, "game": u.game.clone().unwrap_or_else(|| self.game_name(u.appid)), "time": u.time, "url": self.url(u.appid) })).collect();
        let note = entries.is_empty().then_some("No unlocks recorded yet.");
        self.deliver(json!({ "state": "history", "entries": entries, "note": note }));
    }
}
