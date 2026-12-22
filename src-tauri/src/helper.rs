//! Cheevio's helper (the site's worker): asks it about one game, and solves its daily puzzle when asked to,
//! with the same algorithm as the site's pages (js/app.js: solvePuzzle).
//! It only answers Cheevio's own pages, so requests carry the site's Origin: this is Cheevio's own app.

use crate::core::{Ach, Answer, AskError, Def, Job};
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::sync::Mutex;
use std::time::Duration;

const HELPER: &str = "https://cheevio.marttinjx.workers.dev";
const ORIGIN: &str = "https://cheevio.sylent.eu";
const WAIT: Duration = Duration::from_secs(20);

/// One connection setup for every request (kept between them).
pub fn agent() -> ureq::Agent {
    static AGENT: std::sync::LazyLock<ureq::Agent> = std::sync::LazyLock::new(|| {
        use ureq::tls::{RootCerts, TlsConfig, TlsProvider};
        ureq::Agent::config_builder()
            .timeout_global(Some(WAIT))
            .http_status_as_error(false)
            .user_agent(concat!("CheevioCompanion/", env!("CARGO_PKG_VERSION")))
            .tls_config(TlsConfig::builder().provider(TlsProvider::NativeTls).root_certs(RootCerts::PlatformVerifier).build())
        .build().into()
    });
    AGENT.clone()
}

fn get(path: &str, params: &[(&str, String)]) -> Result<(u16, Value), AskError> {
    let mut request = agent().get(format!("{HELPER}{path}")).header("Origin", ORIGIN);
    for (key, value) in params { request = request.query(*key, value); }
    let mut response = request.call().map_err(|_| AskError::Net)?;
    let status = response.status().as_u16();
    // (A big library's profile is a few MB.)
    let body = response.body_mut().with_config().limit(64 * 1024 * 1024).read_json().unwrap_or(Value::Null);
    Ok((status, body))
}

/// A Cheevio account action (POST /account/<action>, worker/accounts.js): its status and answer.
pub fn account(action: &str, body: &Value, session: Option<&str>) -> Result<(u16, Value), AskError> {
    let mut request = agent().post(format!("{HELPER}/account/{action}")).header("Origin", ORIGIN);
    if let Some(token) = session { request = request.header("X-Cheevio-Session", token); }
    let mut response = request.send_json(body).map_err(|_| AskError::Net)?;
    let status = response.status().as_u16();
    Ok((status, response.body_mut().read_json().unwrap_or(Value::Null)))
}

/// The first `bits` bits of SHA-256(salt + n) must be zero. Returns n.
pub fn solve_puzzle(salt: &str, bits: u32) -> u64 {
    (0u64..).find(|n| {
        let hash = Sha256::digest(format!("{salt}{n}"));
        u32::from_be_bytes([hash[0], hash[1], hash[2], hash[3]]).leading_zeros() >= bits.min(32)
    }).unwrap_or(0)
}

fn plain(value: &Value) -> String { value.as_str().map(str::to_string).unwrap_or_else(|| value.to_string()) }

pub fn ask(path: &str, params: &[(&str, String)]) -> Result<Value, AskError> {
    static PUZZLE: Mutex<()> = Mutex::new(());
    let (mut status, mut data) = get(path, params)?;
    if status == 403 && data["puzzle"] == true {
        let _one = PUZZLE.lock();
        let (_, given) = get("/puzzle", &[])?;
        let salt = given["salt"].as_str().ok_or(AskError::Busy)?;
        if given["solved"] != true {
            // (Real puzzles are far below this; more would never end.)
            let bits = given["bits"].as_u64().filter(|bits| *bits <= 28).ok_or(AskError::Busy)? as u32;
            let n = solve_puzzle(salt, bits);
            get("/puzzle", &[("salt", salt.into()), ("bits", bits.to_string()), ("expires", plain(&given["expires"])),
                ("signature", plain(&given["signature"])), ("n", n.to_string())])?;
        }
        (status, data) = get(path, params)?;
    }
    match status {
        200 if !data.is_null() => Ok(data),
        403 if data["human"] == true => Err(AskError::Human),
        429 | 503 => Err(AskError::Busy),
        _ => Err(AskError::Net),
    }
}

/// A game's achievements (the same for everyone).
pub fn defs(appid: u32) -> Result<Vec<Def>, AskError> {
    let data = ask("/game", &[("appid", appid.to_string())])?;
    Ok(data["achievements"].as_array().into_iter().flatten().filter_map(|a| Some(Def {
        id: a["id"].as_str()?.to_string(), name: a["name"].as_str().unwrap_or("").to_string(), percent: a["percent"].as_f64(),
        description: a["description"].as_str().unwrap_or("").to_string(), hidden: a["hidden"] == true, icon: a["iconGray"].as_str().or(a["icon"].as_str()).filter(|url| !url.is_empty()).map(str::to_string),
        unlocked_icon: a["icon"].as_str().filter(|url| !url.is_empty()).map(str::to_string),
    })).collect())
}

/// One look at one game for one player.
pub fn look(job: &Job) -> Result<Answer, AskError> {
    // The helper looks at a game again only once its list of this player's games says it was played since: that
    // list is made anew by /profile (kept a while there; opening your own again is free).
    if job.renew { let _ = ask("/profile", &[("profile", job.who.steamid.clone())]); }
    let data = ask("/progress", &[("steamid", job.who.steamid.clone()), ("appids", job.game.appid.to_string())])?;
    let defs = if job.want_defs { Some(defs(job.game.appid)?) } else { None };
    let list = data["games"].as_array().into_iter().flatten().find(|g| g["appid"].as_u64() == Some(job.game.appid as u64))
        .and_then(|g| g["achievements"].as_array()).map(|list| list.iter().filter_map(|a| Some(Ach {
            id: a["id"].as_str()?.to_string(), name: a["name"].as_str().unwrap_or("").to_string(), percent: a["percent"].as_f64(),
            achieved: a["achieved"] == true || a["achieved"] == 1, time: a["time"].as_i64().unwrap_or(0),
        })).collect());
    Ok(Answer { list, defs })
}
