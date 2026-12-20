# Cheevio app

Cheevio as a Windows app: the live site (https://cheevio.sylent.eu) in its own window, plus
what a browser tab can't do.

## Run it

```
npm start
```

(The launcher clears `ELECTRON_RUN_AS_NODE`, which is set on this machine and would make
Electron behave as plain Node.)

## The exe

```
npm run dist
```

Builds `dist/Cheevio 0.1.0.exe` — a portable exe: double-click it, no install, nothing to
set up. It unpacks itself to a temp folder on first run. It is not code-signed, so Windows
SmartScreen may warn on first run: "More info" → "Run anyway".

## What it does now

- **Own window** with the Cheevio icon; external links open in your default browser.
- **Tray icon** (bottom right): click to show/hide the window, right-click for Open/Quit.
  Closing the window hides it to the tray; the app keeps running.
- **Native toasts** for new notifications, and the unread count in the tray tooltip.
  (The site calls `window.cheevioApp` — see the bridge in cheevio's `js/app.js`, `appBridge`.)
- **Global hotkey** `Ctrl+Shift+C`: shows the app and jumps to the profile search.
- **Backups**: the site's data is saved to `Documents/Cheevio/backups` on start and every
  30 minutes (newest 30 kept).
- **Hunt journal** (`?journal`, menu link in the app only): private notes, optionally
  attached to a recently opened game, kept in `Documents/Cheevio/journal.json` — never
  sent to the server. In a browser the page just says it belongs to the app.
- **App shell** (only when the bridge is there — js/app.js: `buildAppShell`; browsers never
  see it): the site draws its own title bar (back/forward, the page's name; Windows'
  minimize/maximize/close stay as a native overlay at the top right, main.js:
  `titleBarOverlay`), a sidebar with the pages and the profile search, and a status bar
  (app version, lookups left, server load, who's online). `Ctrl+K` opens a command palette
  to jump anywhere; `Alt+Left/Right` go back/forward. Denser spacing, thin scrollbars,
  page fade-ins, no right-click menu.
- **Sidebar extras**: collapses to icons (its own toggle, remembered), a Recent list of the
  last profiles and games, and a paste button that reads the clipboard (main.js:
  `app:clipboard`) so a copied Steam link is one click. Compact density and the sidebar
  switch live in Settings → The app.
- **Now hunting**: main.js reads Steam's libraries (registry → `libraryfolders.vdf` →
  `appmanifest_*.acf`) and polls the running processes every 15 s; the game Steam is running
  shows in the status bar, one click opens its Cheevio page.
- **Offline mode**: the site keeps its last answers (js/api.js, only when the bridge is
  there) and answers from them when the helper can't be reached; the status bar and the
  tray's tooltip say so.
- **Auto-update**: checks GitHub (`APP_REPO` in main.js) on start and every 6 h; a newer
  release pops a toast that opens the download page.
- **One profile folder** (`%APPDATA%/Cheevio`, main.js: `app.setPath("userData", …)`): the
  portable exe unpacks to a new temp folder every run, so without this each run would start
  with a fresh profile — no sign-in, no settings — and several copies could run at once.

## Staged next (not built yet)

- Discord rich presence ("Hunting …") — needs a Discord app client id from you.
- Unlock toasts while you play: watch your profile, a native toast per achievement.

## Notes

- When a `cheevio` site folder is found on the PC (next to this app in dev, or anywhere up
  from the exe's folder — set `CHEEVIO_SITE_DIR` to point elsewhere), the app serves that
  folder on `http://localhost:8000` instead of loading the live site: local changes show
  without a push. On any other PC it loads the **live site**, so site changes reach it on
  the next push — no app update needed.
- In the app the site builds its own shell (title bar, sidebar, status bar) when
  `window.cheevioApp` is there; a browser never sees any of it.
- Sign-in works as in the browser (passkeys inside the app's Chromium).
