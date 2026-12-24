use crate::core::*;
use crate::steam::{self, *};
use chrono::{DateTime, Local, TimeZone};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::path::PathBuf;

const HK: u32 = 367520;
fn at(day: u32, h: u32, m: u32) -> DateTime<Local> { Local.with_ymd_and_hms(2026, 12, day, h, m, 0).unwrap() }

struct Fake { now: DateTime<Local>, toasts: Vec<String>, chimes: usize, jobs: Vec<Job>, defs: Vec<u32>, arts: Vec<u32>, synced: Vec<Value>, shared: Vec<Value>, friend_asks: Vec<(u32, bool)>, marks: Vec<u32>, streamed: Value, view: Value, states: Vec<String>, local: HashMap<String, HashMap<String, i64>>, left: Option<u64> }
impl Host for Fake {
    fn now(&self) -> DateTime<Local> { self.now }
    fn popup(&mut self, text: &str, pop: Value) { assert!(pop["kind"].is_string() && pop["at"].is_string() && pop["url"].is_string()); self.toasts.push(text.into()); }
    fn chime(&mut self, _tone: &str, _volume: u64) { self.chimes += 1; }
    fn ask(&mut self, job: Job) { self.jobs.push(job); }
    fn ask_challenge(&mut self, _: &str) {}
    fn ask_art(&mut self, appid: u32) { self.arts.push(appid); }
    fn sync(&mut self, _: &str, mine: Value) { self.synced.push(mine); }
    fn sign_out(&mut self, _: &str) {}
    fn share_unlock(&mut self, _: &str, unlock: Value) { self.shared.push(unlock); }
    fn ask_friends(&mut self, _: &str, appid: u32, have: bool) { self.friend_asks.push((appid, have)); }
    fn near_done(&self, _: &str) -> Vec<(Game, usize, usize)> { vec![(Game { appid: 620, name: "Portal 2".into() }, 47, 51)] }
    fn ask_defs(&mut self, appid: u32) { self.defs.push(appid); }
    fn ask_marks(&mut self, appid: u32) { self.marks.push(appid); }
    fn stream(&mut self, shown: Value) { self.streamed = shown; }
    fn view(&mut self, view: Value) { self.states.push(view["state"].as_str().unwrap().into()); self.view = view; }
    fn status(&mut self, _: &str, left: Option<u64>) { self.left = left; }
    fn settings_changed(&mut self, _: &str, _: &Settings) {}
    fn identities(&self) -> Vec<Identity> {
        ["1", "2"].map(|n| Identity { steamid: format!("7656119800000000{n}"), accountid: n.into(), persona: format!("P{n}"), stamp: 0 }).into()
    }
    fn local_unlocks(&self, accountid: &str, _: u32) -> Option<HashMap<String, i64>> { self.local.get(accountid).cloned() }
}

fn folder(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join("cheevio-tests").join(name);
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}
fn fake() -> Fake { Fake { now: at(22, 15, 0), toasts: vec![], chimes: 0, jobs: vec![], defs: vec![], arts: vec![], synced: vec![], shared: vec![], friend_asks: vec![], marks: vec![], streamed: Value::Null, view: Value::Null, states: vec![], local: HashMap::new(), left: None } }
fn core(name: &str) -> Core<Fake> { Core::new(fake(), folder(name).join("companion-data.json")) }
fn game() -> Option<Game> { Some(Game { appid: HK, name: "Hollow Knight".into() }) }
fn defs() -> Vec<Def> { (0..63).map(|i| Def { id: format!("A{i}"), name: format!("Ach {i}"), description: format!("Do {i}"), percent: Some(90.0 - i as f64), hidden: i == 60, icon: None, unlocked_icon: None }).collect() }
fn list(n: usize) -> Option<Vec<Ach>> {
    Some((0..63).map(|i| Ach { id: format!("A{i}"), name: format!("Ach {i}"), percent: Some(90.0 - i as f64), achieved: i < n, time: if i < n { 1_600_000_000 } else { 0 } }).collect())
}
fn answer(c: &mut Core<Fake>, list: Option<Vec<Ach>>) { let id = c.host.jobs.last().unwrap().id; c.answered(id, Ok(Answer { list, defs: Some(defs()) })); }
fn local(n: usize, new: DateTime<Local>) -> HashMap<String, i64> {
    (0..n).map(|i| (format!("A{i}"), if i < 21 { 1_600_000_000 } else { new.timestamp() })).collect()
}
fn shown(c: &Core<Fake>) -> String { format!("{} of {}", c.host.view["unlocked"], c.host.view["total"]) }
fn history(c: &mut Core<Fake>) -> usize { c.set_view("history"); let n = c.host.view["entries"].as_array().unwrap().len(); c.set_view("game"); n }

#[test] fn failed_answers_make_no_false_unlocks() {
    let mut c = core("failed"); c.game_changed(game());
    answer(&mut c, None); assert_eq!(c.host.view["state"], "error");
    c.refresh(); answer(&mut c, Some(vec![])); assert_eq!(c.host.view["state"], "error");
    c.refresh(); answer(&mut c, list(21)); assert_eq!(shown(&c), "21 of 63");
    assert!(c.host.toasts.is_empty()); assert_eq!(history(&mut c), 0);
}

#[test] fn unlocks_come_from_steam_at_once_and_only_once() {
    let mut c = core("local"); c.game_changed(game()); answer(&mut c, list(21));
    c.host.now = at(22, 15, 20); c.host.local.insert("1".into(), local(22, at(22, 15, 19)));
    let asked = c.host.jobs.len(); c.local_changed();
    assert_eq!((c.host.toasts.clone(), c.host.jobs.len()), (vec!["Ach 21 (69%) — Hollow Knight".to_string()], asked));
    assert_eq!(shown(&c), "22 of 63");
    c.host.states.clear(); c.refresh(); answer(&mut c, list(21)); // the helper is behind
    assert_eq!((shown(&c).as_str(), c.host.toasts.len()), ("22 of 63", 1));
    assert!(!c.host.states.contains(&"loading".into())); // no flash
    c.refresh(); let id = c.host.jobs.last().unwrap().id; c.answered(id, Err(AskError::Net));
    assert_eq!(shown(&c), "22 of 63"); // the list stays when the helper is down
    c.host.local.clear(); c.refresh(); answer(&mut c, list(23)); // an old one the helper only now knows: no news
    assert_eq!((shown(&c).as_str(), c.host.toasts.len()), ("23 of 63", 1));
}

#[test] fn first_look_counts_only_this_session() {
    let mut c = core("first"); c.host.local.insert("1".into(), local(22, at(22, 15, 1)));
    c.game_changed(game()); c.host.now = at(22, 15, 5); answer(&mut c, list(21));
    assert_eq!(c.host.toasts.len(), 1); // unlocked before the first answer came
    let mut c = core("first2"); c.host.local.insert("1".into(), local(22, at(22, 14, 0)));
    c.game_changed(game()); answer(&mut c, list(21)); assert!(c.host.toasts.is_empty());
    let mut c = core("first3"); c.host.local.insert("1".into(), local(22, at(22, 14, 0)));
    c.game_changed(game()); answer(&mut c, None); assert_eq!(shown(&c), "22 of 63"); // Steam's files alone will do
}

#[test] fn switching_accounts_mixes_nothing() {
    let mut c = core("accounts"); c.game_changed(game()); answer(&mut c, list(5)); c.refresh();
    let old = c.host.jobs.last().unwrap().id;
    c.set_identity("76561198000000002"); let new = c.host.jobs.last().unwrap().id;
    c.answered(old, Ok(Answer { list: list(5), defs: None })); assert_eq!(c.host.view["state"], "loading");
    c.answered(new, Ok(Answer { list: list(40), defs: None })); assert_eq!(shown(&c), "40 of 63");
    c.refresh(); answer(&mut c, list(40)); assert!(c.host.toasts.is_empty()); assert_eq!(history(&mut c), 0);
}

#[test] fn the_last_unlock_before_closing_is_kept() {
    let mut c = core("closing"); c.game_changed(game()); answer(&mut c, list(21));
    c.host.now = at(22, 16, 0); c.host.local.insert("1".into(), local(22, at(22, 15, 59)));
    c.game_changed(None); c.host.now = at(22, 16, 1); c.refresh(); // (a refresh meanwhile changes nothing)
    assert_eq!(c.host.jobs.len(), 2); assert!(c.host.jobs[1].renew);
    answer(&mut c, list(21));
    assert_eq!(c.host.toasts, ["Ach 21 (69%) — Hollow Knight", "Hollow Knight: 1h 0m played · 1 achievement unlocked"]);
    assert_eq!(c.host.view["state"], "idle"); assert_eq!(history(&mut c), 1);
    // From one game straight to another.
    let mut c = core("closing2"); c.game_changed(game()); answer(&mut c, list(21)); c.host.now = at(22, 15, 30);
    c.game_changed(Some(Game { appid: 5, name: "Five".into() })); answer(&mut c, list(21)); assert_eq!(c.host.jobs.last().unwrap().game.appid, 5);
    answer(&mut c, list(9)); assert_eq!((shown(&c).as_str(), c.host.toasts.len()), ("9 of 63", 1));
}

#[test] fn quiet_hours_keep_popups_away() {
    let mut c = core("quiet"); c.game_changed(game()); answer(&mut c, list(21)); // (quiet hours: on, 23–8, at first)
    c.host.now = at(22, 23, 10); c.host.local.insert("1".into(), local(22, at(22, 23, 9))); c.local_changed();
    assert!(c.host.toasts.is_empty()); assert_eq!(history(&mut c), 1); // kept, not said
}

#[test] fn the_apps_cheevos_go_with_the_sync() {
    let mut c = core("feats"); c.game_changed(game()); answer(&mut c, list(21)); c.signed_in("tok", "Sylent");
    let feats = |c: &Core<Fake>| c.host.synced.last().unwrap()["feats"].clone();
    assert_eq!(feats(&c), json!(["sync-or-swim"])); // signed in: Sync or Swim, every time
    c.toggle_goal(HK, "A21"); c.host.now = at(22, 23, 10); c.host.local.insert("1".into(), local(22, at(22, 23, 9))); c.local_changed();
    assert_eq!(feats(&c), json!(["called-it", "silent-night", "sync-or-swim"])); // the goal, in quiet hours
    c.set_setting("quietFrom", json!(23)); assert!(!feats(&c).as_array().unwrap().contains(&json!("do-not-disturb"))); // the usual hours: not yet
    c.set_setting("quietFrom", json!(22)); assert!(feats(&c).as_array().unwrap().contains(&json!("do-not-disturb")));
    // Seen on another PC: kept here too.
    let last = c.host.synced.last().unwrap()["at"].as_i64().unwrap();
    c.sync_came(Some(json!({ "hunts": {}, "goals": {}, "notes": {}, "feats": ["sync-or-swim", "other"], "at": last + 1 }))); c.sync();
    assert!(feats(&c).as_array().unwrap().contains(&json!("other")) && feats(&c).as_array().unwrap().contains(&json!("called-it")));
    // Overtime: a play session of 3 hours or more, once it ends.
    assert!(!feats(&c).as_array().unwrap().contains(&json!("overtime")));
    c.host.now = at(23, 2, 30); c.game_changed(None); answer(&mut c, list(22)); assert!(feats(&c).as_array().unwrap().contains(&json!("overtime")));
}

#[test] fn a_newer_version_shows_on_every_tab_till_put_off() {
    let mut c = core("update"); c.game_changed(game()); answer(&mut c, list(21)); assert!(c.host.view["update"].is_null());
    c.set_update(json!({ "version": "9.0.0" })); assert_eq!((c.host.view["state"].clone(), c.host.view["update"]["version"].clone()), (json!("ready"), json!("9.0.0")));
    for tab in ["hunts", "history", "game"] { c.set_view(tab); assert_eq!(c.host.view["update"]["version"], "9.0.0"); }
    c.set_view("history"); c.set_update(json!({ "version": "9.0.0", "failed": true })); assert_eq!((c.host.view["state"].clone(), c.host.view["update"]["failed"].clone()), (json!("history"), json!(true)));
    c.set_update(Value::Null); assert!(c.host.view["update"].is_null()); c.set_view("game"); assert!(c.host.view["update"].is_null());
}

#[test] fn stars_settings_and_sound() {
    let mut c = core("stars"); c.game_changed(game()); answer(&mut c, list(21)); assert_eq!(c.host.view["next"][0]["id"], "A62");
    c.toggle_hunt(HK, "A30"); assert_eq!((c.host.view["next"][0]["id"].clone(), c.host.view["next"][0]["hunted"].clone()), (json!("A30"), json!(true)));
    assert_eq!(c.host.view["next"][3]["name"], "Hidden achievement");
    c.set_view("hunts"); assert_eq!(c.host.view["groups"][0]["items"][0]["name"], "Ach 30");
    // How to get it, there too; a hidden one stays a secret.
    let row = c.host.view["groups"][0]["items"][0].clone(); assert_eq!((row["desc"].clone(), row["percent"].clone()), (json!("Do 30"), json!(60.0)));
    assert!(row["guide"].as_str().unwrap().ends_with("?searchText=Ach%2030"));
    c.toggle_hunt(HK, "A60"); let row = c.host.view["groups"][0]["items"][1].clone(); assert_eq!((row["name"].as_str(), row["reveal"].as_str()), (Some("Hidden achievement"), Some("Ach 60: Do 60")));
    assert!(row["desc"].is_null() && row["guide"].as_str().unwrap().ends_with("?searchText=")); c.toggle_hunt(HK, "A60");
    c.toggle_hunt(620, "P"); let row = c.host.view["groups"][1]["items"][0].clone(); assert!(row["name"] == "Achievement P" && row["guide"].as_str().unwrap().ends_with("?searchText=")); c.toggle_hunt(620, "P");
    c.refresh(); answer(&mut c, list(21)); assert_eq!(c.host.view["state"], "hunts"); // not pulled out of the list
    c.toggle_hunt(HK, "A30"); assert!(c.host.view["note"].is_string()); c.set_view("game");
    c.set_setting("sound", json!(true)); c.host.local.insert("1".into(), local(22, at(22, 15, 1))); c.local_changed(); assert_eq!(c.host.chimes, 1);
    c.set_setting("quietFrom", json!(99)); c.set_setting("nonsense", json!(1)); assert_eq!(c.settings().panel()["quietFrom"], 23);
    assert_eq!(c.settings().panel()["tone"], "chime");
    c.set_setting("tone", json!("pluck")); c.set_setting("tone", json!("boom")); assert_eq!(c.settings().panel()["tone"], "pluck");
    assert_eq!(c.host.left, Some(41)); // 22 of 63 unlocked
    c.set_setting("popupAt", json!("bottomRight")); c.set_setting("popupAt", json!("left")); assert_eq!(c.settings().panel()["popupAt"], "bottomRight");
    assert_eq!(c.settings().panel()["volume"], 100); c.set_setting("volume", json!(40)); c.set_setting("volume", json!(400)); assert_eq!(c.settings().panel()["volume"], 40);
    c.set_setting("clickThrough", json!(true)); assert_eq!(c.host.view["fade"], 1.0);
}

#[test] fn a_damaged_file_loses_nothing() {
    let file = folder("damaged").join("companion-data.json");
    // As the app before this one wrote it.
    std::fs::write(&file, format!(r#"{{"sessions":[{{"appid":1,"name":"x","start":{0},"end":{0}}}],"unlocks":[{{"appid":{HK},"id":"A1","name":"Ach 1","game":"HK","percent":4,"time":{0}}}],"hunts":{{"{HK}":["A50"]}},"games":{{}},"summaryShown":null,"weeklyShown":null,"settings":{{"pos":[10,20],"size":"small"}}}}"#, at(22, 14, 0).timestamp_millis())).unwrap();
    let mut c = Core::new(fake(), file.clone()); assert_eq!((c.settings().pos(), c.settings().size()), (Some((10.0, 20.0)), "small")); assert_eq!(history(&mut c), 1);
    c.set_setting("sound", json!(true)); std::fs::write(&file, "{broken").unwrap();
    let mut c = Core::new(fake(), file.clone()); c.set_setting("sound", json!(false)); assert_eq!(history(&mut c), 1);
    let aside = |f: &PathBuf| std::fs::read_dir(f.parent().unwrap()).unwrap().flatten().filter(|e| e.file_name().to_string_lossy().contains("-old-")).count();
    assert_eq!(aside(&file), 1); let c = Core::new(fake(), file.clone()); drop(c);
    std::fs::write(&file, "null").unwrap(); std::fs::write(file.with_file_name("companion-data.json.bak"), "x").unwrap();
    let mut c = Core::new(fake(), file.clone()); c.host.now = at(22, 15, 1); c.set_setting("sound", json!(false)); assert_eq!(aside(&file), 2);
}

fn kv(value: &Value) -> Vec<u8> {
    let mut out = vec![];
    for (k, v) in value.as_object().unwrap() {
        let mut item = |kind: u8, body: Vec<u8>| { out.push(kind); out.extend(k.bytes()); out.push(0); out.extend(body); };
        match v { Value::Object(_) => item(0, kv(v)), Value::String(s) => item(1, [s.as_bytes(), &[0]].concat()), v => item(2, (v.as_i64().unwrap() as i32).to_le_bytes().to_vec()) }
    }
    out.push(8); out
}

#[test] fn reads_steams_own_files() {
    let root = folder("steam"); let stats = root.join("appcache/stats"); std::fs::create_dir_all(&stats).unwrap(); std::fs::create_dir_all(root.join("config")).unwrap();
    let lib = root.join("More games"); for dir in [&root, &lib] { std::fs::create_dir_all(dir.join("steamapps")).unwrap(); }
    std::fs::write(stats.join("UserGameStatsSchema_5.bin"), kv(&json!({ "5": { "stats": { "1": { "type": "4", "bits": { "0": { "name": "ONE", "bit": 0 }, "31": { "name": "LAST", "bit": 31 }, "2": { "name": "NOT", "bit": 2 } } }, "9": { "type": "1" } } } }))).unwrap();
    std::fs::write(stats.join("UserGameStats_7_5.bin"), kv(&json!({ "cache": { "crc": 1, "1": { "data": 0x8000_0001u32 as i32, "AchievementTimes": { "0": 1_700_000_000 } } } }))).unwrap();
    assert_eq!(local_unlocks(&root, "7", 5), Some(HashMap::from([("ONE".into(), 1_700_000_000), ("LAST".into(), 0)])));
    // (Steam names the type these days.)
    std::fs::write(stats.join("UserGameStatsSchema_6.bin"), kv(&json!({ "6": { "stats": { "1": { "type": "ACHIEVEMENTS", "bits": { "0": { "name": "NO" }, "6": { "name": "YES" } } }, "2": { "type": "INT" } } } }))).unwrap();
    std::fs::write(stats.join("UserGameStats_7_6.bin"), kv(&json!({ "cache": { "1": { "data": 64, "AchievementTimes": { "6": 1_798_098_490 } } } }))).unwrap();
    assert_eq!(local_unlocks(&root, "7", 6), Some(HashMap::from([("YES".into(), 1_798_098_490)]))); assert_eq!(steam::local_total(&root, 6), Some(2));
    std::fs::write(stats.join("UserGameStats_7_5.bin"), b"\0junk").unwrap(); assert_eq!(local_unlocks(&root, "7", 5), None);
    std::fs::write(root.join("config/loginusers.vdf"), "\"users\"\n{\n\t\"76561198000000001\"\n\t{\n\t\t\"PersonaName\"\t\t\"A \\\"q\\\" {x}\"\n\t\t\"Timestamp\"\t\t\"5\"\n\t}\n\t\"76561198000000002\"\n\t{\n\t\t\"PersonaName\"\t\t\"Newer\"\n\t\t\"Timestamp\"\t\t\"9\"\n\t}\n}\n").unwrap();
    let who = identities(&root); assert_eq!((who[0].persona.as_str(), who[1].persona.as_str(), who[1].accountid.as_str()), ("Newer", "A \"q\" {x}", "39734273"));
    std::fs::write(root.join("steamapps/libraryfolders.vdf"), format!("\"libraryfolders\" {{ \"0\" {{ \"path\" \"{}\" }} }}", lib.to_string_lossy().replace('\\', "\\\\"))).unwrap();
    let acf = |id: u32, dir: &str| format!("\"AppState\" {{ \"appid\" \"{id}\" \"name\" \"Game {id}\" \"installdir\" \"{dir}\" }}");
    std::fs::write(root.join("steamapps/appmanifest_5.acf"), acf(5, "Fivé")).unwrap(); std::fs::write(lib.join("steamapps/appmanifest_6.acf"), acf(6, "Six")).unwrap(); std::fs::write(lib.join("steamapps/appmanifest_431960.acf"), acf(431960, "wallpaper_engine")).unwrap();
    let games = installed(&root); assert_eq!(games.len(), 2);
    let run = |dir: &str, start| Program { path: format!("{dir}\\bin\\x.exe"), start };
    assert_eq!(find_running(&games, &[run(&games[0].dir, 5), run(&games[0].dir, 99), run(&games[1].dir, 50)]).unwrap().appid, games[1].game.appid);
    assert!(find_running(&games, &[Program { path: format!("{}2\\x.exe", games[1].dir), start: 1 }]).is_none());
    let me = std::env::current_exe().unwrap().to_string_lossy().to_lowercase(); assert!(steam::programs().iter().any(|p| p.path == me && p.start > 0));
}

#[test] fn puzzle() { let n = crate::helper::solve_puzzle("salt", 12); use sha2::Digest; let h = sha2::Sha256::digest(format!("salt{n}")); assert!(h[0] == 0 && h[1] < 16); }

/// The real helper: run by hand (cargo test -- --ignored).
#[test] #[ignore] fn the_real_helper_answers() { assert_eq!(crate::helper::defs(HK).unwrap().len(), 63); }

#[test] fn tray_badge() {
    let icon = crate::badged(7);
    let px = |x: usize, y: usize| { let i = (y * 64 + x) * 4; icon.rgba()[i..i + 4].to_vec() };
    assert_eq!((icon.width(), icon.height()), (64, 64));
    assert_eq!(px(36, 48), [255, 92, 134, 255]); // the pink pill, left of the 7
    assert_eq!(px(45, 39), [0, 0, 0, 255]);      // the 7's top row
    assert_eq!(crate::badged(1234).width(), 64);  // 99+
}

#[test] fn goals_guides_and_the_challenge() {
    let mut c = core("goals"); c.game_changed(game()); answer(&mut c, list(21));
    c.toggle_goal(HK, "A40"); let v = c.host.view.clone();
    assert_eq!(v["goal"]["id"], "A40"); assert!(v["next"].as_array().unwrap().iter().all(|a| a["id"] != "A40")); // on top, not twice
    assert_eq!(v["next"][0]["guide"].as_str().unwrap(), format!("https://steamcommunity.com/app/{HK}/guides/?searchText=Ach%2062"));
    c.toggle_hunt(HK, "A40"); assert!(c.host.view["goal"].is_null()); // unstarred: no longer the goal
    let me = c.host.view["steamid"].as_str().unwrap().to_string();
    c.challenge_came(&me, json!({ "week": { "end": 1 }, "challenge": { "name": "Biggest gains", "unit": ["point", "points"], "plus": true },
        "players": [{ "steamid": "1" }, { "steamid": me }], "me": { "value": 1240, "member": true } }));
    assert_eq!((c.host.view["challenge"]["rank"].clone(), c.host.view["challenge"]["unit"].clone()), (json!(2), json!("points")));
}

#[test] fn the_key_and_the_first_start_tip() {
    for good in ["F8", "F12", "Ctrl+K", "Ctrl+Alt+Shift+C", "Alt+F4", "Shift+1"] { assert!(hotkey_fits(good), "{good}"); }
    for bad in ["", "K", "F13", "F0", "Alt+Ctrl+K", "Ctrl+Ctrl+K", "Ctrl+", "Win+K", "ctrl+k", "Ctrl+Space"] { assert!(!hotkey_fits(bad), "{bad}"); }
    let mut c = core("welcome");
    assert_eq!(c.settings().panel()["hotkey"], "F8");
    c.set_setting("hotkey", json!("K")); assert_eq!(c.settings().hotkey(), "F8");
    c.set_setting("hotkey", json!("Ctrl+Alt+K")); assert_eq!(c.settings().hotkey(), "Ctrl+Alt+K");
    assert!(c.welcome_due()); c.refresh(); assert_eq!(c.host.view["welcome"], "Ctrl+Alt+K");
    c.welcomed(); assert!(!c.welcome_due()); assert!(c.host.view["welcome"].is_null());
    let again = Core::new(fake(), std::env::temp_dir().join("cheevio-tests/welcome/companion-data.json"));
    assert!(!again.welcome_due()); // kept
}

#[test] fn the_game_banner_from_the_helper() {
    let mut c = core("art"); c.game_changed(game()); answer(&mut c, list(21));
    assert_eq!(c.host.arts, vec![HK]); assert!(c.host.view["header"].is_null());
    c.art_came(HK, "javascript:no"); assert!(c.host.view["header"].is_null());
    let url = "https://shared.akamai.steamstatic.com/store_item_assets/steam/apps/367520/abc/header.jpg";
    c.art_came(HK, url); assert_eq!(c.host.view["header"], url);
    c.refresh(); answer(&mut c, list(21)); assert_eq!(c.host.view["header"], url); assert_eq!(c.host.arts, vec![HK]); // asked once
}

#[test] fn descriptions_notes_and_play_next() {
    let mut c = core("notes"); c.refresh();
    assert_eq!(c.host.view["state"], "idle"); assert_eq!(c.host.view["play"][0]["name"], "Portal 2"); assert_eq!(c.host.arts, vec![620]);
    c.game_changed(game()); answer(&mut c, list(21));
    let first = c.host.view["next"][0].clone(); assert_eq!(first["desc"], format!("Do {}", &first["id"].as_str().unwrap()[1..]));
    let hidden = c.host.view["next"].as_array().unwrap().iter().find(|a| a["name"] == "Hidden achievement").cloned().unwrap();
    assert!(hidden["desc"].is_null()); assert_eq!(hidden["reveal"], "Ach 60: Do 60");
    let id = first["id"].as_str().unwrap().to_string();
    c.set_note(HK, &id, "  on the bridge  "); assert_eq!(c.host.view["next"][0]["memo"], "on the bridge");
    c.set_note(HK, &id, &"x".repeat(500)); assert_eq!(c.host.view["next"][0]["memo"].as_str().unwrap().len(), 300);
    c.set_note(HK, &id, " "); assert!(c.host.view["next"][0]["memo"].is_null());
    c.set_setting("screen", json!("\\\\.\\DISPLAY2")); assert_eq!(c.settings().panel()["screen"], "\\\\.\\DISPLAY2");
}

#[test] fn the_account_keeps_hunts_goals_and_notes_in_step() {
    let mut c = core("sync");
    c.toggle_hunt(HK, "A1"); assert!(c.host.synced.is_empty()); // signed out: nothing sent
    c.signed_in("tok", "Sylent"); assert_eq!(c.settings().panel()["account"], "Sylent");
    assert_eq!(c.host.synced.last().unwrap()["hunts"]["367520"], json!(["A1"]));
    // The first answer: joined (theirs added, ours kept), and sent back.
    c.sync_came(Some(json!({ "hunts": { "367520": ["A2"], "620": ["P"] }, "goals": { "620": "P" }, "notes": { "620:P": "hi" }, "at": 5 })));
    let sent = c.host.synced.last().unwrap().clone();
    assert_eq!(sent["hunts"]["367520"], json!(["A1", "A2"])); assert_eq!(sent["notes"]["620:P"], "hi");
    // Later: an older copy changes nothing; a newer one replaces ours.
    let at = sent["at"].as_i64().unwrap();
    c.sync_came(Some(json!({ "hunts": {}, "goals": {}, "notes": {}, "at": at - 1 }))); assert_eq!(c.host.synced.last().unwrap()["hunts"]["620"], json!(["P"]));
    c.sync_came(Some(json!({ "hunts": { "1": ["X"] }, "goals": {}, "notes": {}, "at": at + 1 })));
    c.sync(); assert_eq!(c.host.synced.last().unwrap()["hunts"], json!({ "1": ["X"] }));
    // Signed out on the site: signed out here.
    c.sync_came(None); assert!(c.settings().panel()["account"].is_null());
    let n = c.host.synced.len(); c.toggle_hunt(HK, "A3"); assert_eq!(c.host.synced.len(), n);
}

#[test] fn live_unlocks_friends_focus_the_week_and_the_recap() {
    let mut c = core("live"); c.game_changed(game()); answer(&mut c, list(21));
    c.host.local.insert("1".into(), local(22, at(22, 15, 1))); c.local_changed();
    c.tick(); assert!(c.host.shared.is_empty() && c.host.friend_asks.is_empty()); // signed out: nothing told or asked
    c.signed_in("tok", "Sylent");
    c.host.now = at(22, 15, 10); c.host.local.insert("1".into(), local(23, at(22, 15, 9))); c.local_changed();
    assert_eq!(c.host.shared, [json!({ "appid": HK, "id": "A22", "time": at(22, 15, 9).timestamp() })]);
    // Friends: asked once a minute (who has which: the first time, then every tenth).
    c.tick(); c.tick(); assert_eq!(c.host.friend_asks, [(HK, true)]);
    c.host.now = at(22, 15, 12); c.tick(); assert_eq!(c.host.friend_asks, [(HK, true), (HK, false)]);
    let now = c.host.now.timestamp_millis();
    c.friends_came(HK, json!({ "unlocks": [{ "name": "Lukaz", "ach": "A62", "achName": "Ach 62", "icon": "https://x", "at": now }], "have": { "A62": ["Lukaz"] } }));
    assert_eq!((c.host.view["friendNews"]["name"].clone(), c.host.view["next"][0]["friends"].clone()), (json!("Lukaz"), json!(["Lukaz"])));
    c.friends_came(HK, json!({ "unlocks": [{ "name": "Lukaz", "ach": "A60", "achName": "Secret", "icon": "https://x", "at": now }] }));
    assert_eq!(c.host.view["friendNews"]["achName"], "a hidden achievement"); // not spoiled
    assert_eq!(c.host.view["next"][0]["friends"], json!(["Lukaz"])); // (who has which: kept from before)
    c.friends_seen(); assert!(c.host.view["friendNews"].is_null());
    c.set_setting("friendAlerts", json!(false)); c.friends_came(HK, json!({ "unlocks": [], "have": { "A62": ["Z"] } }));
    assert!(c.host.view["next"][0]["friends"].is_null());
    // Focus: the goal's time played since it was set.
    c.toggle_goal(HK, "A40"); assert_eq!(c.host.view["goal"]["focusMs"], 0);
    c.host.now = at(22, 15, 40); c.toggle_hunt(HK, "A50"); assert_eq!(c.host.view["goal"]["focusMs"], 28 * 60000);
    // The week (Tuesday): 2 unlocks of 10, 6 days to go.
    assert_eq!(c.host.view["week"], json!({ "done": 2, "goal": 10, "daysLeft": 6 }));
    // The recap, once the game closes.
    c.game_changed(None); answer(&mut c, list(21));
    let r = c.host.view["recap"].clone();
    assert_eq!((c.host.view["state"].clone(), r["got"].clone(), r["before"].clone(), r["after"].clone(), r["total"].clone(), r["played"].clone()),
        (json!("idle"), json!(2), json!(21), json!(23), json!(63), json!("40m")));
    c.close_recap(); assert!(c.host.view["recap"].is_null());
    c.set_setting("weekGoal", json!(0)); c.refresh(); assert!(c.host.view["week"].is_null());
}

#[test] fn hunters_warnings() {
    let mut c = core("marks"); c.game_changed(game()); answer(&mut c, list(21));
    assert_eq!(c.host.marks, [HK]);
    let warn = |c: &Core<Fake>, id: &str| c.host.view["next"].as_array().unwrap().iter().find(|a| a["id"] == id).unwrap()["warn"].clone();
    assert_eq!(warn(&c, "A62"), json!([]));
    c.marks_came(HK, json!({ "missable": { "A62": { "count": 2 }, "A59": { "count": 1 }, "A60": { "count": 3 } }, "marks": { "gone": { "A59": { "count": 5 }, "A61": { "count": 0, "mine": true } }, "online": { "A61": { "count": 1 } } } }));
    assert_eq!((warn(&c, "A62"), warn(&c, "A61")), (json!(["miss"]), json!(["online"])));
    let ids = |c: &Core<Fake>| c.host.view["next"].as_array().unwrap().iter().map(|a| a["id"].as_str().unwrap().to_string()).collect::<Vec<_>>();
    assert_eq!(ids(&c), ["A62", "A61", "A60", "A58", "A57"]); // gone: no longer suggested
    c.toggle_hunt(HK, "A59"); assert_eq!((ids(&c)[0].as_str(), warn(&c, "A59")), ("A59", json!(["gone", "miss"]))); // starred: on top all the same
    c.toggle_hunt(HK, "A59");
    assert_eq!(warn(&c, "A60"), json!([])); // hidden: not given away
    c.toggle_goal(HK, "A62"); assert_eq!(c.host.view["goal"]["warn"], json!(["miss"]));
    c.refresh(); answer(&mut c, list(21)); c.host.now = at(22, 15, 30); c.refresh(); answer(&mut c, list(21)); assert_eq!(c.host.marks.len(), 1); // once a start, not every look
    c.marks_came(HK, json!({ "missable": {} })); assert_eq!(c.host.view["goal"]["warn"], json!([])); // (an older helper's answer)
    // No answer came: asked again, but not at once.
    let mut c = core("marks2"); c.game_changed(game()); answer(&mut c, list(21));
    c.host.now = at(22, 15, 1); c.refresh(); answer(&mut c, list(21)); assert_eq!(c.host.marks.len(), 1);
    c.host.now = at(22, 15, 5); c.refresh(); answer(&mut c, list(21)); assert_eq!(c.host.marks.len(), 2);
}

#[test] fn the_stream_card_shows_the_game_and_nothing_personal() {
    let mut c = core("stream"); c.game_changed(game()); assert_eq!(c.host.streamed, json!({})); // loading
    answer(&mut c, list(21)); c.toggle_goal(HK, "A40"); c.set_note(HK, "A40", "my note");
    let s = c.host.streamed.clone();
    assert_eq!((&s["game"], &s["unlocked"], &s["total"], &s["goal"]["name"]), (&json!("Hollow Knight"), &json!(21), &json!(63), &json!("Ach 40")));
    assert!(!s.to_string().contains("7656119") && !s.to_string().contains("my note") && !s.to_string().contains("P1"));
    c.toggle_goal(HK, "A40"); assert!(c.host.streamed["goal"].is_null());
    c.set_view("history"); assert_eq!(c.host.streamed["game"], "Hollow Knight"); // a list open: the card stays
    c.game_changed(None); answer(&mut c, list(21)); assert_eq!(c.host.streamed, json!({}));
}

#[test] fn the_stream_card_is_served_to_this_pc_only() {
    use std::io::{Read, Write};
    use crate::stream::{State, Stream};
    let files = |name: &str| ["stream.html", "fonts/geom.css"].contains(&name).then(|| (name.as_bytes().to_vec(), "text/html".to_string()));
    let state: State = std::sync::Arc::new(std::sync::Mutex::new("{\"game\":\"é\"}".into()));
    let stream = Stream::start(0, state.clone(), files).unwrap();
    let port: u16 = stream.link().trim_end_matches('/').rsplit(':').next().unwrap().parse().unwrap();
    let ask = |line: &str, host: &str| {
        let mut to = std::net::TcpStream::connect(("127.0.0.1", port)).unwrap();
        write!(to, "{line} HTTP/1.1\r\nHost: {host}\r\n\r\n").unwrap();
        let mut all = String::new(); to.read_to_string(&mut all).unwrap(); all
    };
    let ours = format!("127.0.0.1:{port}");
    assert!(ask("GET /", &ours).ends_with("stream.html"));
    assert!(ask("GET /fonts/geom.css", &format!("localhost:{port}")).ends_with("fonts/geom.css"));
    assert!(ask("GET /state?x", &ours).ends_with("{\"game\":\"é\"}") && !ask("GET /state", &ours).contains("Access-Control"));
    for (line, host) in [("GET /state", "evil.example"), ("GET /companion.html", &ours), ("GET /fonts/../settings.html", &ours), ("POST /state", &ours)] {
        assert!(ask(line, host).starts_with("HTTP/1.1 404"), "{line} {host}");
    }
    drop(stream); // off: gone at once, and on again under the same link
    assert!(std::net::TcpStream::connect(("127.0.0.1", port)).is_err());
    assert!(Stream::start(port, state, files).is_ok());
}

#[test] fn base64_pictures() {
    assert_eq!(crate::base64("aGk="), Some(b"hi".to_vec())); assert_eq!(crate::base64("aGVsbG8"), Some(b"hello".to_vec()));
    assert_eq!(crate::base64("YWJj"), Some(b"abc".to_vec())); assert_eq!(crate::base64("a$"), None);
}
