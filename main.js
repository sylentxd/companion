/* Cheevio companion (cheevio-app).
   A small Windows app that lives in the tray and shows one thing: the achievements
   you have left in the game you are running. It knows the game from Steam's own
   files (readSteamApps/pollHunting below), asks Cheevio's helper about that one
   game (companion.js), and shows the answer in a small always-on-top window
   (companion.html). The website itself stays in your browser; this app is only
   the companion. */

const { app, Tray, Notification, globalShortcut, shell, nativeImage, screen } = require("electron");
const path = require("path");
const fs = require("fs");
const { execFile, execFileSync, spawn } = require("child_process");

const SITE = "https://cheevio.sylent.eu/";
const HOTKEY = "CommandOrControl+Shift+C";

app.setAppUserModelId("Cheevio");   // Windows: toasts show under this name
// One profile folder for every run. The portable exe unpacks to a new temp folder each time;
// without this, every run would get a fresh profile and the single-instance lock below
// couldn't see the app's other runs. CHEEVIO_USERDATA overrides it (dev: run side by side).
app.setPath("userData", process.env.CHEEVIO_USERDATA || path.join(app.getPath("appData"), "Cheevio"));

const gotLock = app.requestSingleInstanceLock();
if (!gotLock) app.quit();

let tray = null;
let menu = null;
let companion = null;
let quitting = false;

// --- Now hunting: which game Steam is running ------------------------------------------------------
// Steam's libraries (registry → libraryfolders.vdf → appmanifest_*.acf) give appid → install
// folder; the running processes' paths say which install folder is alive. Polled every 15 s;
// on every change the companion refreshes (companion.js: refresh).
let huntingApps = null;   // [{ appid, name, dir }] once read
let huntingNow = null;     // { appid, name } or null

function readSteamApps() {
  try {
    const reg = execFileSync("reg", ["query", "HKCU\\Software\\Valve\\Steam", "/v", "SteamPath"], { encoding: "utf8", timeout: 5000 });
    const line = reg.split(/\r?\n/).find((l) => l.includes("SteamPath"));
    const steamPath = line?.split("REG_SZ")[1]?.trim();
    if (!steamPath) return [];
    const libs = [steamPath];
    try {
      const vdf = fs.readFileSync(path.join(steamPath, "steamapps", "libraryfolders.vdf"), "utf8");
      for (const m of vdf.matchAll(/"path"\s+"([^"]+)"/g)) libs.push(m[1].replace(/\\\\/g, "\\"));
    } catch { /* one library is enough */ }
    const apps = [];
    for (const lib of libs) {
      let files = [];
      try { files = fs.readdirSync(path.join(lib, "steamapps")).filter((f) => /^appmanifest_\d+\.acf$/.test(f)); } catch { continue; }
      for (const file of files) {
        try {
          const acf = fs.readFileSync(path.join(lib, "steamapps", file), "utf8");
          const appid = Number(acf.match(/"appid"\s+"(\d+)"/)?.[1]);
          const name = acf.match(/"name"\s+"([^"]+)"/)?.[1];
          const dir = acf.match(/"installdir"\s+"([^"]+)"/)?.[1];
          if (appid && name && dir) {
            apps.push({ appid, name, dir: path.join(lib, "steamapps", "common", dir).toLowerCase() });
          }
        } catch { /* one bad manifest among many */ }
      }
    }
    return apps;
  } catch { return []; }
}

function pollHunting() {
  if (!huntingApps) {
    huntingApps = readSteamApps();
    console.log(`[hunting] watching ${huntingApps.length} Steam games`);
  }
  if (!huntingApps.length) return;
  execFile("powershell.exe", ["-NoProfile", "-Command",
    "Get-Process -ErrorAction SilentlyContinue | Where-Object { $_.Path } | Select-Object -ExpandProperty Path"],
    { timeout: 15000 }, (error, stdout) => {
      if (error) return;
      const paths = String(stdout).split(/\r?\n/).map((p) => p.trim().toLowerCase()).filter(Boolean);
      const found = huntingApps.find((a) => paths.some((p) => p.startsWith(a.dir + "\\")));
      const now = found ? { appid: found.appid, name: found.name } : null;
      if (JSON.stringify(now) !== JSON.stringify(huntingNow)) {
        huntingNow = now;
        console.log("[hunting]", now ? now.name : "no game running");
        companion?.refresh();
      }
    });
}

// --- Auto-update: a newer exe on GitHub? Download it next to this one, offer a restart. ------------
const APP_REPO = "sylentxd/cheevio-app";   // (the app's repo: change it if it lives elsewhere)
function versionNewer(tag, current) {
  const parse = (v) => String(v).replace(/^v/i, "").split(".").map((n) => Number(n) || 0);
  const a = parse(tag), b = parse(current);
  for (let i = 0; i < Math.max(a.length, b.length); i++) {
    if ((a[i] || 0) !== (b[i] || 0)) return (a[i] || 0) > (b[i] || 0);
  }
  return false;
}
async function checkUpdate() {
  try {
    const response = await fetch(`https://api.github.com/repos/${APP_REPO}/releases/latest`, { headers: { "User-Agent": "cheevio-app" } });
    if (!response.ok) { console.log(`[update] no release found (HTTP ${response.status})`); return; }
    const release = await response.json();
    const tag = String(release.tag_name || "");
    if (!tag || !versionNewer(tag, app.getVersion())) {
      console.log("[update] up to date:", app.getVersion());
      return;
    }
    console.log("[update] newer version:", tag);
    // Packaged portable exe: download the new exe next to the original one, then the
    // toast offers a restart into it. Dev runs and failed downloads keep the old behavior.
    const asset = (release.assets ?? []).find((a) => /\.exe$/i.test(a.name || ""));
    const dir = process.env.PORTABLE_EXECUTABLE_DIR || path.dirname(process.execPath);
    if (app.isPackaged && asset?.browser_download_url) {
      const target = path.join(dir, asset.name);
      try {
        const download = await fetch(asset.browser_download_url, { headers: { "User-Agent": "cheevio-app" } });
        if (!download.ok) throw new Error(`HTTP ${download.status}`);
        fs.writeFileSync(target + ".part", Buffer.from(await download.arrayBuffer()));
        fs.renameSync(target + ".part", target);
        console.log("[update] downloaded:", target);
        const toast = new Notification({ title: "Cheevio app update",
          body: `${asset.name} was downloaded next to this exe. Click to quit and start it.` });
        toast.on("click", () => {
          // The single-instance lock stops the new exe while this one runs, so quit first.
          app.once("quit", () => spawn(target, [], { detached: true, stdio: "ignore" }).unref());
          quitting = true;
          app.quit();
        });
        toast.show();
        return;
      } catch (error) {
        console.log("[update] download failed:", error.message);
      }
    }
    const toast = new Notification({ title: "Cheevio app update", body: `Version ${tag} is out. Click to open the download page.` });
    toast.on("click", () => shell.openExternal(`https://github.com/${APP_REPO}/releases/latest`));
    toast.show();
  } catch (error) {
    console.log("[update] check failed:", error.message);
  }
}

function createTray() {
  const image = nativeImage.createFromPath(path.join(__dirname, "icon.png")).resize({ width: 16, height: 16 });
  tray = new Tray(image);
  tray.setToolTip("Cheevio companion");
  tray.on("click", () => companion?.toggle());
  // Right-click: the Cheevio-styled menu (menu.js) — the native Windows menu cannot
  // be styled, so it is a small frameless window in the site's colors instead.
  // Anchored to the cursor, which sits on the tray icon at right-click.
  menu = require("./menu.js").createMenu({
    getAnchor: () => screen.getCursorScreenPoint(),
    actions: {
      show: () => companion?.show(),
      site: () => shell.openExternal(SITE),
      settings: () => companion?.openSettings(),
      quit: () => { quitting = true; app.quit(); },
    },
  });
  tray.on("right-click", () => menu.open());
}

app.whenReady().then(() => {
  // The companion first: the tray menu reads its settings, and its status text
  // (onStatus) goes into the tray tooltip.
  companion = require("./companion.js").createCompanion({
    getGame: () => huntingNow,
    isQuitting: () => quitting,
    onStatus: (text) => { if (tray) tray.setToolTip(text); },
  });
  createTray();
  companion.start();
  pollHunting();
  setInterval(pollHunting, 15000);
  checkUpdate();
  setInterval(checkUpdate, 6 * 3600 * 1000);

  // The global hotkey: flip the companion over your game and back.
  globalShortcut.register(HOTKEY, () => companion?.toggle());
});

app.on("before-quit", () => { quitting = true; companion?.stop(); });
app.on("will-quit", () => globalShortcut.unregisterAll());
app.on("second-instance", () => companion?.show());
// Subscribed, so the default quit-on-all-closed doesn't happen: the tray keeps the app alive.
app.on("window-all-closed", () => {});
