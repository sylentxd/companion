/* Cheevio as a Windows app (cheevio-app).
   The app is the live site (https://cheevio.sylent.eu) in its own window, plus what a browser
   tab can't do: a tray icon with the unread count, native Windows toasts for new notifications,
   a global hotkey that jumps to the profile search, and half-hourly backups of the site's data
   to Documents/Cheevio. The site talks to this file through window.cheevioApp (preload.js);
   everything here is inert in a normal browser. */

const { app, BrowserWindow, Tray, Menu, Notification, globalShortcut, ipcMain, shell, nativeImage, clipboard } = require("electron");
const path = require("path");
const fs = require("fs");
const { execFile, execFileSync } = require("child_process");

const SITE = "https://cheevio.sylent.eu/";
// The local cheevio folder: when one is found on this PC, the app serves IT on
// http://localhost:8000 — the one origin the worker allows for sign-in and the API — so the
// newest local code shows without a push. Anywhere else (the exe on another PC): the live site.
// Found by walking up from the app: in dev that's the sibling folder; the portable exe runs
// from a temp folder, so PORTABLE_EXECUTABLE_DIR says where the exe really sits.
function findSiteDir() {
  if (process.env.CHEEVIO_SITE_DIR) return process.env.CHEEVIO_SITE_DIR;
  const starts = [__dirname, process.env.PORTABLE_EXECUTABLE_DIR || path.dirname(process.execPath)];
  for (const start of starts) {
    let dir = start;
    for (let i = 0; i < 6; i++) {
      const candidate = path.join(dir, "cheevio");
      try { if (fs.existsSync(path.join(candidate, "index.html"))) return candidate; } catch {}
      const parent = path.dirname(dir);
      if (parent === dir) break;
      dir = parent;
    }
  }
  return null;
}
const SITE_DIR = findSiteDir();
const LOCAL_PORT = 8000;
const HOTKEY = "CommandOrControl+Shift+C";
const BACKUP_DIR = path.join(app.getPath("documents"), "Cheevio", "backups");
const JOURNAL_FILE = path.join(app.getPath("documents"), "Cheevio", "journal.json");
const BACKUPS_KEPT = 30;

app.setAppUserModelId("Cheevio");   // Windows: toasts show under this name
// One profile folder for every run. The portable exe unpacks to a new temp folder each time;
// without this, every run would get a fresh profile (no sign-in, no settings kept) and the
// single-instance lock below couldn't see the app's other runs.
app.setPath("userData", path.join(app.getPath("appData"), "Cheevio"));

const gotLock = app.requestSingleInstanceLock();
if (!gotLock) app.quit();

let win = null;
let tray = null;
let unread = 0;
let quitting = false;
let offlineMode = false;   // the site answered from its keep (api.js): said in the tray's tooltip

function setUnread(n) {
  unread = Math.max(0, Number(n) || 0);
  if (tray) {
    const parts = ["Cheevio"];
    if (unread) parts.push(`${unread} new notification${unread === 1 ? "" : "s"}`);
    if (offlineMode) parts.push("offline — saved data");
    tray.setToolTip(parts.join(" — "));
  }
}

function showWindow() {
  if (!win) return;
  if (win.isMinimized()) win.restore();
  win.show();
  win.focus();
}

/** Serve the local cheevio folder on http://localhost:8000. Resolves to false when the port is
 *  busy (then the live site is used). Only same-folder files are served. */
function startLocalSite() {
  const http = require("http");
  const TYPES = { ".html": "text/html; charset=utf-8", ".js": "text/javascript; charset=utf-8",
    ".css": "text/css; charset=utf-8", ".json": "application/json", ".svg": "image/svg+xml",
    ".png": "image/png", ".ico": "image/x-icon", ".webmanifest": "application/manifest+json",
    ".webp": "image/webp", ".woff2": "font/woff2" };
  const server = http.createServer((request, response) => {
    try {
      const pathname = decodeURIComponent(new URL(request.url, "http://localhost").pathname);
      let file = path.join(SITE_DIR, pathname === "/" ? "index.html" : pathname);
      if (file !== SITE_DIR && !file.startsWith(SITE_DIR + path.sep)) { response.writeHead(403); response.end(); return; }
      if (fs.existsSync(file) && fs.statSync(file).isDirectory()) file = path.join(file, "index.html");
      response.writeHead(200, { "Content-Type": TYPES[path.extname(file).toLowerCase()] || "application/octet-stream" });
      response.end(fs.readFileSync(file));
    } catch {
      response.writeHead(404);
      response.end("Not found");
    }
  });
  return new Promise((resolve) => {
    server.once("error", () => resolve(false));
    server.listen(LOCAL_PORT, "127.0.0.1", () => resolve(true));
  });
}

function createWindow(url) {
  win = new BrowserWindow({
    width: 1280,
    height: 900,
    minWidth: 940,
    minHeight: 600,
    backgroundColor: "#000000",
    icon: path.join(__dirname, "icon-big.png"),
    title: "Cheevio",
    // No Windows title bar: the site draws its own (css: .app-titlebar, in-app only). The native
    // minimize/maximize/close stay as an overlay at the top right, over the site's bar — their
    // height (38) is the same the css uses (--app-title-h falls back to it).
    titleBarStyle: "hidden",
    titleBarOverlay: { color: "#0a0a0a", symbolColor: "#cfcfcf", height: 38 },
    webPreferences: {
      preload: path.join(__dirname, "preload.js"),
      contextIsolation: true,
      nodeIntegration: false,
      sandbox: true,
    },
  });
  win.setMenuBarVisibility(false);
  win.loadURL(url);

  // External links (Steam, Discord…) open in the default browser, not in new app windows.
  win.webContents.setWindowOpenHandler(({ url: opened }) => {
    if (opened.startsWith(SITE) || opened.startsWith(`http://localhost:${LOCAL_PORT}`)) { win.loadURL(opened); return { action: "deny" }; }
    shell.openExternal(opened);
    return { action: "deny" };
  });

  // Closing hides to the tray; quitting happens from the tray menu (or Ctrl+Q).
  win.on("close", (event) => {
    if (quitting) return;
    event.preventDefault();
    win.hide();
  });

  if (process.env.CHEEVIO_APP_SMOKE) {
    win.webContents.on("console-message", (event, ...rest) => console.log("[page]", JSON.stringify(event), ...rest));
    win.webContents.on("did-start-loading", () => console.log("[loading]", win.webContents.getURL()));
    win.webContents.on("did-fail-load", (event, code, description, url) => console.log("[load failed]", code, description, url));
    win.webContents.on("did-finish-load", () => console.log("[loaded]", win.webContents.getURL()));
    setTimeout(() => { console.log("[smoke] quitting, at", win.webContents.getURL()); app.quit(); }, 15000);
  }
}

function createTray() {
  const image = nativeImage.createFromPath(path.join(__dirname, "icon.png")).resize({ width: 16, height: 16 });
  tray = new Tray(image);
  setUnread(unread);
  tray.setToolTip("Cheevio");
  tray.on("click", () => (win?.isVisible() ? win.hide() : showWindow()));
  tray.setContextMenu(Menu.buildFromTemplate([
    { label: "Open Cheevio", click: showWindow },
    { label: "Quit", click: () => { quitting = true; app.quit(); } },
  ]));
}

// --- Now hunting: which game Steam is running ------------------------------------------------------
// Steam's libraries (registry → libraryfolders.vdf → appmanifest_*.acf) give appid → install
// folder; the running processes' paths say which install folder is alive. Polled every 15 s and
// pushed to the site (preload.js: onNowHunting), which shows it in the status bar.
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
        if (win) win.webContents.send("app:now-hunting", now);
      }
    });
}

// --- Auto-update: is there a newer exe on GitHub? ---------------------------------------------------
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
    if (tag && versionNewer(tag, app.getVersion())) {
      console.log("[update] newer version:", tag);
      const toast = new Notification({ title: "Cheevio app update", body: `Version ${tag} is out. Click to open the download page.` });
      toast.on("click", () => shell.openExternal(`https://github.com/${APP_REPO}/releases/latest`));
      toast.show();
    } else {
      console.log("[update] up to date:", app.getVersion());
    }
  } catch (error) {
    console.log("[update] check failed:", error.message);
  }
}

app.whenReady().then(async () => {
  const local = SITE_DIR !== null && await startLocalSite();
  const url = local ? `http://localhost:${LOCAL_PORT}/` : SITE;
  console.log(local ? `[app] serving the local site from ${SITE_DIR}` : "[app] loading the live site");
  createWindow(url);
  createTray();
  // The running game, once the page is up (and then on every change, pollHunting).
  win.webContents.on("did-finish-load", () => { if (huntingNow) win.webContents.send("app:now-hunting", huntingNow); });
  pollHunting();
  setInterval(pollHunting, 15000);
  checkUpdate();
  setInterval(checkUpdate, 6 * 3600 * 1000);

  // The global hotkey: show the app and jump to the profile search (the site listens via preload).
  globalShortcut.register(HOTKEY, () => {
    showWindow();
    win?.webContents.send("app:search");
  });

  // From the site (preload.js): a native toast, the tray's unread count, a backup file.
  ipcMain.on("app:notify", (event, { title, body }) => {
    if (!Notification.isSupported()) return;
    const toast = new Notification({ title: String(title ?? "Cheevio"), body: String(body ?? ""), icon: path.join(__dirname, "icon.png") });
    toast.on("click", showWindow);
    toast.show();
  });
  ipcMain.on("app:unread", (event, n) => setUnread(n));
  // The app's version, for the site's status bar.
  ipcMain.handle("app:version", () => app.getVersion());
  // The clipboard's text, for the sidebar's paste button (no permission prompt this way).
  ipcMain.handle("app:clipboard", () => clipboard.readText());
  // Offline mode: the site's answers came from its keep (api.js) — said in the tray's tooltip.
  ipcMain.on("app:offline", (event, on) => { offlineMode = Boolean(on); setUnread(unread); });
  // The hunt journal: one file in Documents/Cheevio, written atomically (temp file, then rename).
  ipcMain.handle("app:journal-load", () => {
    try { return fs.readFileSync(JOURNAL_FILE, "utf8"); } catch { return ""; }
  });
  ipcMain.on("app:journal-save", (event, json) => {
    try {
      fs.mkdirSync(path.dirname(JOURNAL_FILE), { recursive: true });
      fs.writeFileSync(JOURNAL_FILE + ".tmp", String(json ?? ""));
      fs.renameSync(JOURNAL_FILE + ".tmp", JOURNAL_FILE);
    } catch (error) {
      console.error("journal:", error.message);
    }
  });
  ipcMain.on("app:backup", (event, json) => {
    try {
      fs.mkdirSync(BACKUP_DIR, { recursive: true });
      const stamp = new Date().toISOString().replace(/[:.]/g, "-");
      fs.writeFileSync(path.join(BACKUP_DIR, `backup-${stamp}.json`), String(json ?? "{}"));
      // Keep only the newest BACKUPS_KEPT files.
      const files = fs.readdirSync(BACKUP_DIR).filter((name) => name.startsWith("backup-")).sort();
      for (const old of files.slice(0, Math.max(0, files.length - BACKUPS_KEPT))) {
        fs.unlinkSync(path.join(BACKUP_DIR, old));
      }
    } catch (error) {
      console.error("backup:", error.message);
    }
  });

  app.on("activate", () => { if (BrowserWindow.getAllWindows().length === 0) createWindow(url); else showWindow(); });
});

app.on("before-quit", () => { quitting = true; });
app.on("will-quit", () => globalShortcut.unregisterAll());
app.on("second-instance", showWindow);
// Subscribed, so the default quit-on-all-closed doesn't happen: the tray keeps the app alive.
app.on("window-all-closed", () => {});
