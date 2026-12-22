/* Cheevio companion (companion.js) — a small window that stays out of the way. Wired up in
   main.js. It knows who you are on Steam (config/loginusers.vdf), watches the running game
   (main.js: pollHunting), and asks Cheevio's helper about that one game: your unlocked
   achievements and the locked ones with their rarity. It solves the helper's proof-of-work
   puzzle itself when asked — the same algorithm the site's pages use (js/app.js: solvePuzzle).
   The helper only answers Cheevio's own pages, so requests carry the site's Origin: this is
   Cheevio's own app asking its own helper.
   Extras, all fed by one small local file (companion-data.json in the profile folder):
   play sessions (playtime counter, a toast when a game closes, daily and weekly
   summaries at a chosen hour), the unlock history (with an optional chime, browsable
   in the window via the History button), the hunt list (starred achievements across
   games, browsable via the ★ button), and the settings (quiet hours with a chosen
   clock, start hidden, click-through, chosen account, sound, window size, fade level,
   window position) — all editable in one settings panel (settings.html, opened from
   the tray's Settings… item or a right-click on the window).
   New unlocks come from Steam's own files on this PC (steam-stats.js), watched while a game runs:
   the helper keeps its answers, so alone it could miss them until long after.
   Nothing leaves the PC except the helper questions. */

const { app, BrowserWindow, Notification, shell, ipcMain, screen } = require("electron");
const path = require("path");
const fs = require("fs");
const crypto = require("crypto");
const { execFile, execFileSync } = require("child_process");
const { readLocalUnlocks, statsDir, statsFile } = require("./steam-stats.js");

const HELPER = "https://cheevio.marttinjx.workers.dev";
const ORIGIN = "https://cheevio.sylent.eu";
const SITE = "https://cheevio.sylent.eu/";
const UA = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36";
const POLL_MS = 5 * 60 * 1000;   // gentle: answers are cached and the Steam allowance is shared
const NEXT_SHOWN = 5;
const SIZES = { small: { w: 300, h: 440 }, medium: { w: 340, h: 520 }, large: { w: 400, h: 640 } };
const SUMMARY_HOUR = 21;         // daily + weekly summary: the first look after 9 pm
const QUIET_FROM = 23, QUIET_TO = 8;   // quiet hours: no toasts between 23:00 and 8:00
const DATA_KEEP_MS = 30 * 24 * 3600 * 1000;   // sessions and unlocks are kept 30 days
const ASK_MS = 20 * 1000;        // the helper not answering for this long: given up until the next look
const EARLY_MS = 10 * 60 * 1000; // an unlock dated up to this long before the session still counts as its own (clocks differ)
const STEAM_ID_BASE = 76561197960265728n;   // steamid64 → accountid: subtract this

// The exe Windows starts at sign-in: the portable one itself, not the temp folder it unpacks to.
const EXE = process.env.PORTABLE_EXECUTABLE_FILE || process.execPath;

/** Where Steam lives on this PC (the same registry read main.js uses). */
function steamPath() {
  try {
    const reg = execFileSync("reg", ["query", "HKCU\\Software\\Valve\\Steam", "/v", "SteamPath"], { encoding: "utf8", timeout: 5000, windowsHide: true, stdio: ["ignore", "pipe", "ignore"] });
    return reg.split(/\r?\n/).find((l) => l.includes("SteamPath"))?.split("REG_SZ")[1]?.trim() || null;
  } catch { return null; }
}

/** Everyone logged into Steam on this PC: [{ steamid, accountid, persona, stamp }]. */
function readIdentities() {
  const root = steamPath();
  if (!root) return [];
  try {
    const vdf = fs.readFileSync(path.join(root, "config", "loginusers.vdf"), "utf8");
    const out = [];
    for (const m of vdf.matchAll(/"(\d{17})"\s*\{([^}]*)\}/g)) {
      const persona = m[2].match(/"PersonaName"\s+"([^"]*)"/)?.[1];
      const stamp = Number(m[2].match(/"timestamp"\s+"(\d+)"/i)?.[1]) || 0;
      if (!persona) continue;
      // The userdata folder is named by the account id. Newer loginusers.vdf files don't
      // carry an AccountID field, so derive it: accountid = steamid64 - STEAM_ID_BASE.
      let accountid = m[2].match(/"AccountID"\s+"(\d+)"/)?.[1];
      if (!accountid) {
        try { accountid = String(BigInt(m[1]) - STEAM_ID_BASE); } catch { continue; }
      }
      out.push({ steamid: m[1], accountid, persona, stamp });
    }
    return out;
  } catch { return []; }
}

/** Who is logged into Steam: the most recent user — { steamid, accountid, persona }. */
function readIdentity() {
  const all = readIdentities();
  if (!all.length) return null;
  const best = [...all].sort((a, b) => b.stamp - a.stamp)[0];
  return { steamid: best.steamid, accountid: best.accountid, persona: best.persona };
}

/** The helper's puzzle: the first `bits` bits of SHA-256(salt + n) must be zero. Returns n. */
function solvePuzzle(salt, bits) {
  const shift = 32 - bits;
  for (let n = 0; ; n++) {
    const first = crypto.createHash("sha256").update(salt + n).digest().readUInt32BE(0);
    if ((first >>> shift) === 0) return n;
  }
}

/** A short two-tone chime as a wav buffer (mono 16-bit 22050 Hz): E6, then B6. */
function makeChimeWav() {
  const rate = 22050;
  const tone = (freq, ms) => {
    const n = Math.floor((rate * ms) / 1000);
    const out = [];
    for (let i = 0; i < n; i++) {
      const env = Math.min(1, i / (rate * 0.01)) * Math.min(1, (n - i) / (rate * 0.04));
      out.push(Math.sin((2 * Math.PI * freq * i) / rate) * 0.4 * env);
    }
    return out;
  };
  const samples = [...tone(1318.5, 110), ...tone(1975.5, 230)];
  const buf = Buffer.alloc(44 + samples.length * 2);
  buf.write("RIFF", 0); buf.writeUInt32LE(36 + samples.length * 2, 4); buf.write("WAVE", 8);
  buf.write("fmt ", 12); buf.writeUInt32LE(16, 16); buf.writeUInt16LE(1, 20); buf.writeUInt16LE(1, 22);
  buf.writeUInt32LE(rate, 24); buf.writeUInt32LE(rate * 2, 28); buf.writeUInt16LE(2, 32); buf.writeUInt16LE(16, 34);
  buf.write("data", 36); buf.writeUInt32LE(samples.length * 2, 40);
  samples.forEach((s, i) => buf.writeInt16LE(Math.round(Math.max(-1, Math.min(1, s)) * 32767), 44 + i * 2));
  return buf;
}

function createCompanion(options = {}) {
  const getGame = options.getGame ?? (() => null);
  const now = options.now ?? (() => new Date());   // injectable clock (the test harness uses it)
  const notify = options.notify ?? ((title, body) => {
    if (!Notification.isSupported()) return;
    new Notification({ title, body, icon: path.join(__dirname, "icon.png") }).show();
  });
  let steamRoot = options.steamRoot ?? steamPath();   // injectable (the test harness uses it)
  const playChimeSound = options.chime ?? playChime;     // the player, injectable (the harness records it)

  /* --- The local data file ------------------------------------------------------ */
  const DATA_FILE = path.join(app.getPath("userData"), "companion-data.json");
  let setAside = false;   // the file there couldn't be read: moved out of the way before the next save, never written over
  let data = loadData();

  /** A data file's contents; throws when it can't be read or isn't one (error.code "ENOENT": there is none). */
  function readData(file) {
    const kept = JSON.parse(fs.readFileSync(file, "utf8"));
    const isMap = (value) => value !== null && typeof value === "object" && !Array.isArray(value);
    if (!isMap(kept)) throw new Error("not the companion's data");
    const out = { sessions: [], unlocks: [], hunts: {}, games: {}, summaryShown: null, weeklyShown: null, settings: {}, ...kept };
    if (!Array.isArray(out.sessions) || !Array.isArray(out.unlocks) || ![out.hunts, out.games, out.settings].every(isMap)) {
      throw new Error("not the companion's data");
    }
    return out;
  }
  function loadData() {
    try { return readData(DATA_FILE); } catch (error) {
      if (error.code !== "ENOENT") {
        setAside = true;
        console.error("companion data:", error.message);
      }
    }
    // Damaged (or gone): the copy from the save before.
    try { return readData(DATA_FILE + ".bak"); } catch {
      return { sessions: [], unlocks: [], hunts: {}, games: {}, summaryShown: null, weeklyShown: null, settings: {} };
    }
  }
  function saveData() {
    try {
      const cutoff = now().getTime() - DATA_KEEP_MS;
      data.sessions = data.sessions.filter((s) => (s.end ?? s.start) > cutoff);
      data.unlocks = data.unlocks.filter((u) => u.time > cutoff);
      fs.mkdirSync(path.dirname(DATA_FILE), { recursive: true });
      if (setAside) {
        const stamp = new Date().toISOString().replace(/[:.]/g, "-");
        if (fs.existsSync(DATA_FILE)) fs.renameSync(DATA_FILE, path.join(path.dirname(DATA_FILE), `companion-data-old-${stamp}.json`));
        setAside = false;   // (couldn't be moved: it threw, and nothing is saved over it)
      } else if (fs.existsSync(DATA_FILE)) {
        fs.copyFileSync(DATA_FILE, DATA_FILE + ".bak");
      }
      fs.writeFileSync(DATA_FILE + ".tmp", JSON.stringify(data));
      fs.renameSync(DATA_FILE + ".tmp", DATA_FILE);
    } catch (error) { console.error("companion data:", error.message); }
  }

  const getSetting = (key, fallback) => data.settings[key] ?? fallback;
  function setSetting(key, value) {
    data.settings[key] = value;
    saveData();
    if (key === "clickThrough") applyClickThrough();
    if (key === "miniMode") { viewMode = "game"; applyMini(); if (lastView) send(lastView); }
    if (key === "size") applyMini();
    if (key === "autoFade" && !value) fadeTo(1);
    if (key === "fadeLevel" && win && !win.isDestroyed() && win.getOpacity() < 0.99) {
      fadeTo(getSetting("fadeLevel", 0.5));
    }
    pushSettings();   // keep an open settings panel in sync (hotkey, toggle, …)
  }

  /* --- Who we are ---------------------------------------------------------------- */
  let identities = options.identities ?? readIdentities();
  let identity = options.identity !== undefined ? options.identity : pickIdentity();

  function pickIdentity() {
    if (!identities.length) return null;
    const saved = data.settings.steamid;
    return identities.find((i) => i.steamid === saved)
      ?? [...identities].sort((a, b) => b.stamp - a.stamp)[0];
  }

  let win = null;
  let settingsWin = null;
  let appid = null;        // the game the last refresh was about
  let prevUnlocked = null; // Set of unlocked achievement ids at the last look (null: first look)
  let session = null;      // { appid, name, start } while a game runs (end: once it was seen to have closed)
  let lastList = null;     // the current game's achievements, kept for instant re-renders
  let lastGame = null;
  let lastHidden = null;   // Map of achievement id → hidden flag
  let lastDefs = null;     // Map of achievement id → /game definition (icons)
  let lastView = null;     // the last game view sent, re-sent when a setting changes it
  let profileFor = null;   // whose list of games the helper was last asked to renew, and for which game
  let puzzleKey = null;    // salt:expires of the daily puzzle already solved this run
  let viewMode = "game";   // "game" | "hunts" | "history" — what the window shows
  const gameCache = new Map();   // appid → /game answer (static per game)

  /* --- The helper -------------------------------------------------------------- */
  async function rawGet(pathname, params = {}) {
    const response = await fetch(`${HELPER}${pathname}?${new URLSearchParams(params)}`,
      { headers: { Origin: ORIGIN, "User-Agent": UA }, signal: AbortSignal.timeout(ASK_MS) });
    const data = await response.json().catch(() => null);
    return { status: response.status, data };
  }
  const ask = options.rawGet ?? rawGet;   // (the test harness answers instead of the helper)

  async function helperGet(pathname, params = {}) {
    let { status, data } = await ask(pathname, params);
    if (status === 403 && data?.puzzle) {
      // The daily proof-of-work: solve it like the site's pages do, then retry.
      // Solved once per puzzle — a new day brings a new puzzle, solved again (the old
      // code solved only the first puzzle of a run, then broke when the day turned).
      const given = await ask("/puzzle");
      if (!given.data?.salt) throw new Error("busy");
      const key = `${given.data.salt}:${given.data.expires}`;
      if (!given.data.solved && key !== puzzleKey) {
        const n = solvePuzzle(given.data.salt, given.data.bits);
        await ask("/puzzle", { salt: given.data.salt, bits: given.data.bits,
          expires: given.data.expires, signature: given.data.signature, n });
      }
      puzzleKey = key;
      ({ status, data } = await ask(pathname, params));
    }
    if (status === 403 && data?.human) throw new Error("human");   // Turnstile: open the site once
    if (status === 429 || status === 503) throw new Error("busy");
    if (status !== 200 || !data) throw new Error((data && data.error) || "The helper did not answer.");
    return data;
  }

  /* --- Toasters: quiet hours sit in front of every toast ------------------------- */
  const quietActive = () => quietAt(now().getHours());
  function quietAt(h) {
    if (!getSetting("quietHours", true)) return false;
    const from = getSetting("quietFrom", QUIET_FROM);
    const to = getSetting("quietTo", QUIET_TO);
    if (from === to) return false;   // same hour at both ends: no quiet window
    // A window that wraps midnight (23→8) is "late OR early"; a plain one is "between".
    return from < to ? h >= from && h < to : h >= from || h < to;
  }
  function toast(title, body) {
    if (!quietActive()) notify(title, body);
  }

  // The unlock chime (setting "sound", default off; quiet hours apply too). The wav is
  // generated once into the profile folder; PowerShell's SoundPlayer plays it.
  let chimeFile;
  function playChime() {
    try {
      if (chimeFile === undefined) {
        const file = path.join(app.getPath("userData"), "chime.wav");
        if (!fs.existsSync(file)) fs.writeFileSync(file, makeChimeWav());
        chimeFile = file;
      }
      execFile("powershell.exe", ["-NoProfile", "-Command",
        `(New-Object Media.SoundPlayer '${chimeFile.replace(/'/g, "''")}').PlaySync()`],
        { timeout: 5000 }, () => {});
    } catch { /* no sound: never break the companion over it */ }
  }
  // The gate sits in front of the player (setting + quiet hours), so an injected
  // player — the test harness's recorder — cannot bypass it.
  function chime() {
    if (!getSetting("sound", false) || quietActive()) return;
    playChimeSound();
  }

  /* --- Playtime, unlocks, the summaries ------------------------------------------ */
  const dayStart = () => { const d = now(); d.setHours(0, 0, 0, 0); return d.getTime(); };

  /** Close the running play session, if any (game stopped, or the app quitting). */
  function endSession() {
    if (!session) return false;
    data.sessions.push({ appid: session.appid, name: session.name,
      start: session.start, end: session.end ?? now().getTime() });
    session = null;
    return true;
  }

  /** Open or close the play session to match the game running right now. */
  function trackSession() {
    const game = getGame();
    if ((game?.appid ?? null) === (session?.appid ?? null)) return;
    const ended = session;
    endSession();
    // The game closed (or changed): say what the session brought. Not on quit — stop()
    // flushes the session silently — and not for blinks under a minute.
    if (ended && !options.isQuitting?.()) {
      const ms = (ended.end ?? now().getTime()) - ended.start;
      if (ms >= 60000) {
        const got = data.unlocks.filter((u) => u.appid === ended.appid &&
          u.time >= ended.start - EARLY_MS && u.time <= now().getTime()).length;
        toast("Cheevio companion", `${ended.name}: ${fmtDuration(ms)} played` +
          (got ? ` · ${got} achievement${got === 1 ? "" : "s"} unlocked` : ""));
      }
    }
    if (game) {
      session = { appid: game.appid, name: game.name, start: now().getTime() };
      data.games[game.appid] = game.name;   // remembered for the hunt list and history
    }
    saveData();
  }

  /** Milliseconds played today — one game (appid) or everything (null). */
  function playedTodayMs(wanted) {
    const from = dayStart();
    const t = now().getTime();
    let total = 0;
    for (const s of data.sessions) {
      if (wanted != null && s.appid !== wanted) continue;
      const start = Math.max(s.start, from);
      const end = Math.min(s.end ?? t, t);
      if (end > start) total += end - start;
    }
    if (session && (wanted == null || session.appid === wanted)) {
      total += Math.max(0, t - Math.max(session.start, from));
    }
    return total;
  }

  const fmtDuration = (ms) => {
    const mins = Math.round(ms / 60000);
    return mins < 60 ? `${mins}m` : `${Math.floor(mins / 60)}h ${mins % 60}m`;
  };

  /** The hour the summaries come at: the chosen one, or when that falls in the quiet hours, the last one before them. */
  function summaryHour() {
    const chosen = getSetting("summaryHour", SUMMARY_HOUR);
    for (let back = 0; back < 24; back++) {
      const h = (chosen - back + 24) % 24;
      if (!quietAt(h)) return h;
    }
    return chosen;
  }

  /** One quiet toast per evening: what today brought. (In the quiet hours it isn't shown, so not marked as shown.) */
  function maybeSummary() {
    const t = now();
    if (quietActive() || t.getHours() < summaryHour()) return;
    const today = t.toDateString();
    if (data.summaryShown === today) return;
    const played = playedTodayMs(null);
    const dayUnlocks = data.unlocks.filter((u) => new Date(u.time).toDateString() === today);
    if (!played && !dayUnlocks.length) return;   // nothing happened today: stay quiet
    data.summaryShown = today;
    saveData();
    const parts = [`Today: ${fmtDuration(played)} played`];
    if (dayUnlocks.length) {
      parts.push(`${dayUnlocks.length} achievement${dayUnlocks.length === 1 ? "" : "s"} unlocked`);
      const rarest = dayUnlocks.reduce((a, b) => ((a.percent ?? 100) <= (b.percent ?? 100) ? a : b));
      if (rarest.percent != null) parts.push(`rarest: ${rarest.name} (${rarest.percent}%)`);
    }
    toast("Cheevio companion", parts.join(" · "));
  }

  /** One quiet toast per Sunday evening: the last 7 days. */
  function maybeWeekly() {
    const t = now();
    if (quietActive() || t.getDay() !== 0 || t.getHours() < summaryHour()) return;
    const today = t.toDateString();
    if (data.weeklyShown === today) return;
    const from = t.getTime() - 7 * 24 * 3600 * 1000;
    const tNow = t.getTime();
    let played = 0;
    const games = new Set();
    for (const s of data.sessions) {
      const start = Math.max(s.start, from);
      const end = Math.min(s.end ?? tNow, tNow);
      if (end > start) { played += end - start; games.add(s.appid); }
    }
    if (session) {
      const start = Math.max(session.start, from);
      if (tNow > start) { played += tNow - start; games.add(session.appid); }
    }
    const weekUnlocks = data.unlocks.filter((u) => u.time > from);
    if (!played && !weekUnlocks.length) return;
    data.weeklyShown = today;
    saveData();
    const parts = [`This week: ${fmtDuration(played)} played`,
      `${games.size} game${games.size === 1 ? "" : "s"}`];
    if (weekUnlocks.length) {
      parts.push(`${weekUnlocks.length} achievement${weekUnlocks.length === 1 ? "" : "s"} unlocked`);
      const rarest = weekUnlocks.reduce((a, b) => ((a.percent ?? 100) <= (b.percent ?? 100) ? a : b));
      if (rarest.percent != null) parts.push(`rarest: ${rarest.name} (${rarest.percent}%)`);
    }
    toast("Cheevio companion", parts.join(" · "));
  }

  /* --- The hunt list ------------------------------------------------------------- */
  const huntIds = (forAppid) => new Set(data.hunts[forAppid] ?? []);
  function toggleHunt(forAppid, id) {
    const set = huntIds(forAppid);
    if (set.has(id)) set.delete(id); else set.add(id);
    if (set.size) data.hunts[forAppid] = [...set]; else delete data.hunts[forAppid];
    saveData();
    // Repaint at once from the kept list — no new question to the helper.
    if (viewMode === "hunts") { buildHuntView().then(sendList).catch(() => {}); return; }
    if (lastList && lastGame && Number(forAppid) === lastGame.appid) send(buildReadyView());
  }

  /* --- The Steam file watch: look the moment Steam notes an unlock ------------------- */
  let watcher = null;
  let watchKey = null;
  let watchTimer = null;
  function ensureWatch() {
    const game = getGame();
    const key = game && identity?.accountid && steamRoot
      ? `${identity.accountid}:${game.appid}` : null;
    if (key === watchKey) return;
    watchKey = key;
    if (watcher) { watcher.close(); watcher = null; }
    if (!key) return;
    const wanted = statsFile(identity.accountid, game.appid).toLowerCase();
    try {
      watcher = fs.watch(statsDir(steamRoot), (event, file) => {
        if (file && String(file).toLowerCase() !== wanted) return;   // another game's or account's
        clearTimeout(watchTimer);
        watchTimer = setTimeout(lookLocally, 1000);   // debounce: Steam writes in bursts
      });
      watcher.on("error", () => { watcher?.close(); watcher = null; watchKey = null; });   // (tried again at the next look)
    } catch { watcher = null; watchKey = null; }   // no such folder (yet): the 5-minute looks do
  }

  /* --- The view ------------------------------------------------------------------ */
  function statusText(view) {
    if (view.state === "hunts") return "Cheevio — hunt list";
    if (view.state === "history") return "Cheevio — unlock history";
    if (view.state === "idle") return "Cheevio — " + (view.note || "no game running");
    if (view.state === "loading") return `Cheevio — ${view.gameName}…`;
    if (view.state === "error") return "Cheevio — " + view.note;
    const next = view.next?.[0];
    return `Cheevio — ${view.gameName}: ${view.unlocked}/${view.total}` +
      (next ? ` · next: ${next.name}${next.percent != null ? ` (${next.percent}%)` : ""}` : "");
  }

  function deliver(view) {
    const full = { ...view, mini: getSetting("miniMode", false),
      steamid: identity?.steamid ?? null,
      identities: identities.map((i) => ({ steamid: i.steamid, persona: i.persona })) };
    if (win && !win.isDestroyed()) win.webContents.send("companion:update", full);
  }
  // Game views update lastView always, but reach the window only in game mode — a refresh
  // must not yank the user out of the hunt list or history he is reading.
  function send(view) {
    lastView = view;
    if (viewMode === "game") deliver(view);
    options.onStatus?.(statusText(view));   // main.js puts this in the tray tooltip
  }
  // List views are delivered whatever the mode — the mode IS the list.
  function sendList(view) {
    deliver(view);
    options.onStatus?.(statusText(view));
  }

  function buildReadyView() {
    const hunts = huntIds(lastGame.appid);
    const next = lastList.filter((a) => !a.achieved)
      .sort((a, b) => (Number(hunts.has(b.id)) - Number(hunts.has(a.id))) ||
        ((a.percent ?? 100) - (b.percent ?? 100)))   // hunted first, then rarest first
      .slice(0, NEXT_SHOWN)
      .map((a) => ({ id: a.id, percent: a.percent ?? null, hunted: hunts.has(a.id),
        icon: lastDefs?.get(a.id)?.iconGray ?? lastDefs?.get(a.id)?.icon ?? null,
        name: lastHidden.get(a.id) ? "Hidden achievement" : a.name }));
    return { state: "ready", persona: identity.persona, gameName: lastGame.name,
      appid: lastGame.appid, url: SITE + "?u=" + encodeURIComponent(identity.steamid) + "&app=" + lastGame.appid,
      unlocked: lastList.filter((a) => a.achieved).length, total: lastList.length, next,
      playedToday: fmtDuration(playedTodayMs(lastGame.appid)),
      note: lastList.length === 0 ? "No achievement data for this game yet." : null };
  }

  /** The name of a game we know — running now, played before, or just its appid. */
  function gameName(forAppid) {
    if (lastGame && lastGame.appid === forAppid) return lastGame.name;
    if (data.games?.[forAppid]) return data.games[forAppid];
    const s = [...data.sessions].reverse().find((x) => x.appid === forAppid);
    return s?.name ?? `App ${forAppid}`;
  }

  const siteUrl = (forAppid) => SITE + "?u=" + encodeURIComponent(identity?.steamid ?? "") +
    "&app=" + forAppid;

  /** The hunt list across all games: every starred achievement, grouped by game. */
  async function buildHuntView() {
    const groups = [];
    for (const [key, ids] of Object.entries(data.hunts)) {
      const forAppid = Number(key);
      let defs = null;
      try {
        defs = gameCache.has(forAppid) ? gameCache.get(forAppid)
          : await helperGet("/game", { appid: String(forAppid) })
              .then((d) => { gameCache.set(forAppid, d); return d; });
      } catch { /* offline: the ids still show, without their names */ }
      const byId = new Map((defs?.achievements ?? []).map((a) => [a.id, a]));
      groups.push({ appid: forAppid, name: gameName(forAppid), url: siteUrl(forAppid),
        items: ids.map((id) => {
          const d = byId.get(id);
          return { id, appid: forAppid, url: siteUrl(forAppid),
            name: d ? (d.hidden ? "Hidden achievement" : d.name) : `Achievement ${id}` };
        }) });
    }
    return { state: "hunts", groups,
      note: groups.length ? null : "No hunted achievements yet. Star one with ★ in the game view." };
  }

  /** The unlock history: latest first, from the local record — no helper needed. */
  function buildHistoryView() {
    const entries = [...data.unlocks].sort((a, b) => b.time - a.time).slice(0, 30)
      .map((u) => ({ id: u.id, appid: u.appid, name: u.name, percent: u.percent ?? null,
        game: u.game ?? gameName(u.appid), time: u.time, url: siteUrl(u.appid) }));
    return { state: "history", entries,
      note: entries.length ? null : "No unlocks recorded yet." };
  }

  /** The unlocks Steam itself has noted on this PC, added to a list from the helper (which can be behind). */
  function withLocal(list, who, forAppid) {
    const local = readLocalUnlocks(steamRoot, who.accountid, forAppid);
    if (!local?.size) return list;
    return list.map((a) => (!a.achieved && local.has(a.id) ? { ...a, achieved: true, time: local.get(a.id) } : a));
  }

  /**
   * What a look found: new unlocks get a toast that names them, and a record for the summaries. New is what
   * wasn't there at the last look; at the first look of a game, only what Steam dates to this session. One
   * dated before the session is old news (the helper was behind), whenever it turns up.
   */
  function takeIn(game, list) {
    const who = identity.steamid;
    const start = session?.appid === game.appid ? session.start : now().getTime();
    const at = (a) => (Number(a.time) || 0) * 1000;
    const fresh = list.filter((a) => a.achieved && !prevUnlocked?.has(a.id)
      && (prevUnlocked ? !at(a) || at(a) >= start - EARLY_MS : at(a) >= start)
      && !data.unlocks.some((u) => u.appid === game.appid && u.id === a.id && (u.steamid ?? who) === who));
    if (fresh.length) {
      const names = fresh.slice(0, 3).map((a) =>
        (lastHidden.get(a.id) ? "Hidden achievement" : a.name) +
        (a.percent != null ? ` (${a.percent}%)` : ""));
      toast("Cheevio companion", names.join(", ") +
        (fresh.length > 3 ? ` and ${fresh.length - 3} more` : "") + ` — ${game.name}`);
      chime();
      for (const a of fresh) {
        data.unlocks.push({ appid: game.appid, id: a.id, name: a.name, game: game.name, steamid: who,
          percent: a.percent ?? null, time: at(a) || now().getTime() });
      }
      saveData();
    }
    // (Added to, never taken from: an older answer after a newer one mustn't make anything new again.)
    prevUnlocked = new Set([...(prevUnlocked ?? []), ...list.filter((a) => a.achieved).map((a) => a.id)]);
    lastList = list;
    lastGame = game;
  }

  /** Steam's file changed: its unlocks on top of what's shown, at once and without the helper. */
  function lookLocally() {
    const game = getGame();
    if (!game || !identity || !lastList || lastGame?.appid !== game.appid) { refresh(); return; }
    takeIn(game, withLocal(lastList, identity, game.appid));
    send(buildReadyView());
  }

  /** Ask the helper about one game, and take it in. false: things changed while asking, nothing taken in. */
  async function askAbout(game, stillWanted) {
    const who = identity;
    // The helper looks at a game again only once its list of this player's games says it was played since:
    // that list is made anew by /profile (kept a while there; opening your own again is free).
    if (profileFor !== `${who.steamid}:${game.appid}:${session?.end ? "end" : "start"}`) {
      profileFor = `${who.steamid}:${game.appid}:${session?.end ? "end" : "start"}`;
      await helperGet("/profile", { profile: who.steamid }).catch(() => {});
    }
    const [progress, defs] = await Promise.all([
      helperGet("/progress", { steamid: who.steamid, appids: String(game.appid) }),
      gameCache.has(game.appid) ? gameCache.get(game.appid)
        : helperGet("/game", { appid: String(game.appid) }).then((d) => { gameCache.set(game.appid, d); return d; }),
    ]);
    if (identity !== who || !stillWanted()) return false;
    const known = defs.achievements ?? [];
    let list = (progress.games ?? []).find((g) => Number(g.appid) === game.appid)?.achievements;
    // No answer for this game, or an empty one though it has achievements (private, or Steam failed): that says
    // nothing about what's unlocked. Steam's own files can still tell; else it's an error, not "none unlocked".
    if (!list || (!list.length && known.length)) {
      if (!known.length || !readLocalUnlocks(steamRoot, who.accountid, game.appid)) throw new Error("nodata");
      list = lastList && lastGame?.appid === game.appid ? lastList
        : known.map((a) => ({ id: a.id, name: a.name, percent: a.percent ?? null, achieved: false, time: 0 }));
    }
    // (What this run already saw unlocked stays so, if the helper's answer is behind.)
    const before = lastGame?.appid === game.appid ? new Map((lastList ?? []).map((a) => [a.id, a])) : new Map();
    list = list.map((a) => (!a.achieved && before.get(a.id)?.achieved ? { ...a, achieved: true, time: before.get(a.id).time } : a));
    lastHidden = new Map(known.map((a) => [a.id, Boolean(a.hidden)]));
    lastDefs = new Map(known.map((a) => [a.id, a]));
    takeIn(game, withLocal(list, who, game.appid));
    return true;
  }

  // One look at a time: asked again meanwhile, it looks once more after.
  let looking = null;
  let lookAgain = false;
  function refresh() {
    lookAgain = true;
    looking ??= (async () => {
      try { while (lookAgain) { lookAgain = false; await look(); } }
      catch (error) { console.error("companion:", error.message); }
      finally { looking = null; }
    })();
    return looking;
  }

  async function look() {
    // Steam installed, or signed in to, since the start.
    if (!identity && !options.identities && options.identity === undefined) {
      steamRoot = options.steamRoot ?? steamPath();
      identities = readIdentities();
      identity = pickIdentity();
    }
    // The game closed (or changed): one last look at it, for what was unlocked right before.
    if (session && session.appid !== (getGame()?.appid ?? null)) {
      const ended = session;
      ended.end ??= now().getTime();
      if (identity && !options.isQuitting?.()) {
        const game = { appid: ended.appid, name: ended.name };
        if (lastList && lastGame?.appid === game.appid) takeIn(game, withLocal(lastList, identity, game.appid));
        await askAbout(game, () => session === ended).catch(() => {});
      }
      if (session !== ended) return;   // (quit meanwhile: already saved)
    }
    trackSession();
    ensureWatch();
    const game = getGame();
    if (!game || !identity) {
      appid = null; prevUnlocked = null; lastList = null; lastGame = null; profileFor = null;
      send({ state: "idle", persona: identity?.persona ?? null,
        note: identity ? "No game running." : "Steam was not found on this PC." });
      maybeSummary();
      maybeWeekly();
      return;
    }
    if (game.appid !== appid) {
      appid = game.appid; prevUnlocked = null; lastList = null; lastGame = null;
    }
    // (Only before there's something to show: a later look changes the numbers in place.)
    if (!lastList) send({ state: "loading", persona: identity.persona, gameName: game.name });

    const who = identity;
    const stillWanted = () => identity === who && getGame()?.appid === game.appid;
    try {
      if (!(await askAbout(game, stillWanted))) { lookAgain = true; return; }
      send(buildReadyView());
      maybeSummary();
      maybeWeekly();
    } catch (error) {
      if (!stillWanted()) { lookAgain = true; return; }
      if (lastList) {   // what's known stays, with Steam's own latest
        takeIn(game, withLocal(lastList, identity, game.appid));
        send(buildReadyView());
        return;
      }
      const note = error.message === "human" ? "Open cheevio.sylent.eu once to pass the human check."
        : error.message === "busy" ? "The helper is busy — trying again later."
        : error.message === "nodata" ? "Couldn't get your achievements for this game. Trying again in a few minutes."
        : "Couldn't reach the helper. Check your connection.";
      send({ state: "error", persona: identity.persona, gameName: game.name, note });
    }
  }

  /* --- From the window (preload-companion.js) ------------------------------------- */
  // Open a Cheevio page in the default browser (an achievement click).
  ipcMain.on("companion:open", (event, url) => {
    if (String(url).startsWith(SITE)) shell.openExternal(String(url));
  });
  // Star or unstar an achievement (the hunt list).
  ipcMain.on("companion:hunt", (event, { appid: forAppid, id } = {}) => {
    if (forAppid != null && id != null) toggleHunt(Number(forAppid), String(id));
  });
  // Switch whose achievements to show (the account picker).
  ipcMain.on("companion:identity", (event, steamid) => {
    const found = identities.find((i) => i.steamid === String(steamid));
    if (!found || found.steamid === identity?.steamid) return;
    identity = found;
    viewMode = "game";   // back to the game view for the new account
    data.settings.steamid = found.steamid;
    prevUnlocked = null; lastList = null; lastGame = null; profileFor = null;   // fresh baseline for the new account
    saveData();
    refresh();
  });
  // Auto-fade: the mouse entered or left the window (companion.html).
  ipcMain.on("companion:hover", (event, over) => fadeTo(over ? 1 : getSetting("fadeLevel", 0.5)));
  // The × button: hide to the tray.
  ipcMain.on("companion:hide", () => hide());
  // Right-click anywhere on the window: open the settings panel.
  ipcMain.on("companion:settings", () => openSettings());
  // Switch the window between the game view, the hunt list and the unlock history.
  ipcMain.on("companion:view", (event, mode) => {
    if (!["game", "hunts", "history"].includes(mode)) return;
    viewMode = mode;
    if (mode === "game") { if (lastView) send(lastView); else refresh(); return; }
    if (mode === "history") { sendList(buildHistoryView()); return; }
    buildHuntView().then(sendList)
      .catch(() => sendList({ state: "hunts", groups: [],
        note: "Couldn't reach the helper. Check your connection." }));
  });

  /* --- The settings window -------------------------------------------------------- */
  // One panel for every setting (settings.html) — the tray menu stays short.
  function settingsState() {
    return {
      quietHours: getSetting("quietHours", true),
      quietFrom: getSetting("quietFrom", QUIET_FROM),
      quietTo: getSetting("quietTo", QUIET_TO),
      summaryHour: getSetting("summaryHour", SUMMARY_HOUR),
      showOnStart: getSetting("showOnStart", false),
      clickThrough: getSetting("clickThrough", false),
      autoFade: getSetting("autoFade", true),
      fadeLevel: getSetting("fadeLevel", 0.5),
      miniMode: getSetting("miniMode", false),
      sound: getSetting("sound", false),
      size: getSetting("size", "medium"),
      // Only the packaged exe can offer this (in dev it would point at Electron).
      startWithWindows: app.isPackaged ? app.getLoginItemSettings({ path: EXE }).openAtLogin : null,
    };
  }
  // Start with Windows, after an update: Windows still has the old exe's path, so it gets this one's.
  // (Turned off in Windows itself meanwhile: left off.)
  function moveLoginItem() {
    const old = data.settings.loginPath;
    if (!app.isPackaged || !old || old === EXE) return;
    const was = app.getLoginItemSettings({ path: old });
    if (was.openAtLogin) app.setLoginItemSettings({ openAtLogin: true, path: EXE, enabled: was.executableWillLaunchAtLogin });
    data.settings.loginPath = was.openAtLogin ? EXE : null;
    saveData();
  }
  function pushSettings() {
    if (settingsWin && !settingsWin.isDestroyed()) {
      settingsWin.webContents.send("settings:update", settingsState());
    }
  }
  function openSettings() {
    if (settingsWin && !settingsWin.isDestroyed()) {
      settingsWin.show();
      settingsWin.focus();
      return settingsWin;
    }
    settingsWin = new BrowserWindow({
      width: 360, height: 420, minWidth: 320, minHeight: 300,
      alwaysOnTop: true, frame: false, transparent: true,
      backgroundColor: "#00000000", show: false,
      title: "Cheevio settings",
      icon: path.join(__dirname, "icon-big.png"),
      webPreferences: { preload: path.join(__dirname, "preload-settings.js"),
        contextIsolation: true, nodeIntegration: false, sandbox: true },
    });
    settingsWin.setMenuBarVisibility(false);
    settingsWin.on("closed", () => { settingsWin = null; });
    // Centered on the display the companion is on (or the primary one).
    const display = win && !win.isDestroyed()
      ? screen.getDisplayMatching(win.getBounds())
      : screen.getPrimaryDisplay();
    const { workArea } = display;
    settingsWin.setPosition(
      Math.round(workArea.x + (workArea.width - 360) / 2),
      Math.round(workArea.y + (workArea.height - 420) / 2));
    settingsWin.loadFile(path.join(__dirname, "settings.html")).then(() => {
      if (settingsWin && !settingsWin.isDestroyed()) { settingsWin.show(); pushSettings(); }
    }).catch(() => {});
    return settingsWin;
  }
  ipcMain.handle("settings:get", () => settingsState());
  ipcMain.on("settings:set", (event, { key, value } = {}) => {
    if (key === "startWithWindows") {
      if (app.isPackaged) {
        app.setLoginItemSettings({ openAtLogin: Boolean(value), path: EXE });
        data.settings.loginPath = value ? EXE : null;
        saveData();
      }
    } else if (["quietHours", "quietFrom", "quietTo", "summaryHour", "showOnStart", "clickThrough", "autoFade",
      "fadeLevel", "miniMode", "sound", "size"].includes(key)) {
      setSetting(key, value);
    }
    pushSettings();
  });
  ipcMain.on("settings:close", () => {
    if (settingsWin && !settingsWin.isDestroyed()) settingsWin.close();
  });

  /* --- The window ---------------------------------------------------------------- */
  function applyClickThrough() {
    if (win && !win.isDestroyed()) {
      // Clicks pass through to the game below; mouse moves still reach the window.
      win.setIgnoreMouseEvents(getSetting("clickThrough", false), { forward: true });
      if (getSetting("clickThrough", false)) fadeTo(1);   // no hover to wake it: stay solid
    }
  }

  // Auto-fade: see-through until the mouse is over the window. Stepped, so it glides.
  let fadeTimer = null;
  function fadeTo(target) {
    if (!win || win.isDestroyed()) return;
    if (!getSetting("autoFade", true) || getSetting("clickThrough", false)) target = 1;
    clearInterval(fadeTimer);
    fadeTimer = setInterval(() => {
      if (!win || win.isDestroyed()) { clearInterval(fadeTimer); return; }
      const cur = win.getOpacity();
      if (Math.abs(cur - target) < 0.03) { win.setOpacity(target); clearInterval(fadeTimer); return; }
      win.setOpacity(Math.max(0.1, Math.min(1, cur + (target > cur ? 0.05 : -0.05))));
    }, 16);
  }

  // The window size setting: small / medium (default) / large.
  const sizeNow = () => SIZES[getSetting("size", "medium")] ?? SIZES.medium;

  // Mini bar mode: one thin line instead of the full window.
  function applyMini() {
    if (!win || win.isDestroyed()) return;
    const mini = getSetting("miniMode", false);
    const s = sizeNow();
    win.setMinimumSize(300, mini ? 64 : 200);
    win.setSize(s.w, mini ? 74 : s.h);
  }

  function ensureWindow() {
    if (win && !win.isDestroyed()) return win;
    // Frameless and transparent: the rounded look comes from the page (companion.html),
    // which also handles dragging (-webkit-app-region: drag).
    const s = sizeNow();
    win = new BrowserWindow({
      width: s.w, height: s.h, minWidth: 300, minHeight: 200,
      alwaysOnTop: true, frame: false, transparent: true,
      backgroundColor: "#00000000", show: false,   // shown by start/show/toggle
      title: "Cheevio companion",
      icon: path.join(__dirname, "icon-big.png"),
      webPreferences: { preload: path.join(__dirname, "preload-companion.js"),
        contextIsolation: true, nodeIntegration: false, sandbox: true },
    });
    // The highest always-on-top level Windows allows, so the window stays visible over
    // games. Honest limit: a normal app cannot draw inside a game like Steam's overlay
    // does — over an exclusive-fullscreen game Windows may still hide it.
    win.setAlwaysOnTop(true, "screen-saver");
    win.setMenuBarVisibility(false);
    applyClickThrough();
    applyMini();
    win.setOpacity(getSetting("autoFade", true) ? getSetting("fadeLevel", 0.5) : 1);
    // Closing hides to the tray; quitting happens from the tray menu.
    win.on("close", (event) => {
      if (options.isQuitting?.()) return;
      event.preventDefault();
      win.hide();
    });
    // Where the window goes: the saved spot if there is one (kept on screen), else the
    // top-right corner, out of the way.
    const saved = data.settings.pos;
    if (Array.isArray(saved) && saved.length === 2 && saved.every(Number.isFinite)) {
      const wa = screen.getDisplayMatching({ x: saved[0], y: saved[1], width: s.w, height: s.h }).workArea;
      win.setPosition(
        Math.round(Math.min(Math.max(saved[0], wa.x), wa.x + wa.width - s.w)),
        Math.round(Math.min(Math.max(saved[1], wa.y), wa.y + wa.height - s.h)));
    } else {
      const { workArea } = screen.getPrimaryDisplay();
      win.setPosition(workArea.x + workArea.width - s.w - 16, workArea.y + 16);
    }
    // Remember where the user drags it (debounced: move fires continuously).
    let moveTimer = null;
    win.on("move", () => {
      clearTimeout(moveTimer);
      moveTimer = setTimeout(() => {
        if (!win || win.isDestroyed()) return;
        data.settings.pos = win.getPosition();
        saveData();
      }, 800);
    });
    win.loadFile(path.join(__dirname, "companion.html")).then(() => refresh()).catch(() => {});
    return win;
  }

  /** On screen without taking the keyboard from the game (that can minimize a full-screen one). */
  function reveal(w) {
    w.showInactive();
    w.moveTop();
    clearInterval(fadeTimer);
    w.setOpacity(1);   // an explicit show stays solid until the mouse leaves once
  }

  function start() {
    const w = ensureWindow();
    moveLoginItem();
    if (getSetting("showOnStart", false)) reveal(w);   // default: straight to the tray
    setInterval(refresh, POLL_MS);
    refresh();
  }

  function show() {
    reveal(ensureWindow());
    refresh();
  }

  function hide() {
    if (win && !win.isDestroyed()) win.hide();
  }

  function toggle() {
    const w = ensureWindow();
    if (getSetting("clickThrough", false)) {
      // The way back from click-through: make the window interactive and show it.
      setSetting("clickThrough", false);
      reveal(w);
      refresh();
      return;
    }
    if (w.isVisible()) { w.hide(); return; }
    reveal(w);
    refresh();
  }

  /** Flush the running play session to disk and stop watching — called on quit. */
  function stop() {
    if (watcher) { watcher.close(); watcher = null; watchKey = null; }
    clearTimeout(watchTimer);
    clearInterval(fadeTimer);
    if (endSession()) saveData();
  }

  return { start, show, hide, toggle, refresh, stop, getSetting, setSetting, openSettings };
}

module.exports = { createCompanion, readIdentity, readIdentities, solvePuzzle, makeChimeWav };
