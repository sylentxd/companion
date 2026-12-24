<p align="center"><img src="src-tauri/icons/icon.png" alt="" width="96"></p>

<h1 align="center">Cheevio Companion</h1>

<p align="center">
  <b>The achievements you have left, right over your game.</b><br>
  A small Windows app for <a href="https://cheevio.sylent.eu">Cheevio</a>. Free, no sign-in.
</p>

<p align="center"><a href="https://github.com/sylentxd/companion/releases/latest/download/Cheevio-Companion-setup.exe"><b>Download for Windows →</b></a></p>

<p align="center"><img src="https://cheevio.sylent.eu/assets/companion/overlay.webp" alt="Cheevio Companion over a game" width="800"></p>

## What it does

- **Knows what you're playing:** start a Steam game and it shows your progress and what's left, rarest first.
- **Unlock pop-ups:** the moment Steam notes an unlock, with how rare it is.
- **A goal to chase:** star the achievements you want and pin one as your goal.
- **Warnings from other hunters:** what can be missed, needs other players, or can't be unlocked anymore.
- **Stream mode:** a card for OBS with your game, progress and goal.
- **The weekly challenge:** your points and your place, without leaving the game.
- **Stays out of the way:** see-through, click-through, a mini bar, and quiet hours at night.
- **Nothing to sign in to:** it reads Steam's own files on your PC and never changes them.

<table>
  <tr>
    <td><img src="https://cheevio.sylent.eu/assets/companion/popup.webp" alt="Unlock pop-up"></td>
    <td><img src="https://cheevio.sylent.eu/assets/companion/lists.webp" alt="Your lists"></td>
  </tr>
</table>

## Install

1. [Download the installer](https://github.com/sylentxd/companion/releases/latest/download/Cheevio-Companion-setup.exe) and run it. No admin rights needed.
2. Windows may warn you, because the app isn't code-signed yet. Click **More info**, then **Run anyway**.
3. Start a Steam game.

It updates itself.

<details>
<summary><b>For developers</b></summary>


A small Windows app that lives in the tray and shows one thing: the achievements you
have left in the game you are running. The website (https://cheevio.sylent.eu) stays
in your browser; this app is only the companion.

### Run it

```
npm install
npm start
```

`npm test` runs the tests. `npm run dist` builds the installer into
`src-tauri/target/release/bundle/nsis/`. It installs for the current user, without admin rights. It
is not code-signed, so Windows SmartScreen may warn: "More info" → "Run anyway".

Built with Tauri 2: a Rust program, with its windows drawn by the WebView2 that comes with Windows.
The build tools (Rust, and MinGW as the linker) live in one folder of their own,
`%LOCALAPPDATA%\cheevio-build`, which `build.cmd` finds; nothing else on the PC was changed for
them. With Rust installed the usual way instead, `build.cmd` just uses that.

### Where things are

- `src-tauri/src/core.rs`: what it all means — sessions, unlocks, stars, settings, the
  views. No windows, network or Steam files in it, so `tests.rs` can test all of it.
- `src-tauri/src/steam.rs`: Steam's own files (who is signed in, installed games, unlocks) and which
  game is running.
- `src-tauri/src/helper.rs`: questions to Cheevio's helper, and its daily puzzle.
- `src-tauri/src/main.rs`: the desktop side — windows, tray, hotkey, toasts, Start with Windows.
- `src-tauri/src/stream.rs`: stream mode, a tiny web server for this PC only (`ui/stream.html`, port 28455).
- `ui/`: the windows, and `bridge.js`, their messages to and from the app.
- `CHEEVIO_USERDATA` (another data folder, side by side with the real app) and `CHEEVIO_STEAM_DIR`
  (another Steam folder) are for testing.

### What it does

- **Companion window** (`ui/companion.html`):
  frameless and transparent, rounded corners with a thin border, held at the highest
  top-most level Windows allows (`screen-saver`), so it stays visible over games. Every
  color is the website's own design token (cheevio/css/styles.css): panel `#070707`,
  brand pink `#ff5c86` for hunt stars, the site's green progress gradient for the bar
  under the banner (it turns pink at 100%, like the site's perfect games), and the
  site's five rarity colors on the achievement rows. A thin crimson→pink brand gradient
  line sits under the header. The top is the game's cover art (Steam's `header.jpg`)
  with the game name and count overlaid; below it the progress bar, the playtime and
  the next locked achievements with their real icons and hunt stars. The font is Geom,
  same as the website (Google Fonts). It knows you from your
  Steam files (`config/loginusers.vdf`), watches the running game, and asks Cheevio's
  helper about that one game — every 5 minutes while playing. New unlocks come from Steam's
  own files on the PC (steam.rs: `<Steam>/appcache/stats`, watched while a game runs),
  because the helper keeps its answers and could miss them until long after. It solves the helper's daily proof-of-work puzzle itself, again
  each day when a new puzzle appears.
- **Settings panel** (`ui/settings.html`): one small window with
  every setting — grouped in cards (Window, Alerts, System) with on/off switches: quiet hours with a chosen from/until clock, show at
  start, click-through, auto-fade + see-through
  level, mini bar, unlock sound + volume, window size (site-style segmented pills), Start with Windows
  (packaged exe only). Same site colors and brand gradient line as the companion.
  Opened from the tray's **Settings…** item or by right-clicking the companion window;
  changes apply immediately and the
  panel stays in sync when something else changes a setting (e.g. the hotkey leaving
  click-through mode).
- **Auto-fade** (default on): the window is see-through until the mouse is over it; an
  explicit show (hotkey, tray) stays solid until the mouse leaves once. The see-through
  level is adjustable (30/50/70%, default 50).
- **Window size** (Small/Medium/Large pills in the settings panel, default Medium) and
  **position memory**: the window stays where you dragged it, kept on screen if a
  monitor goes away.
- **Mini bar mode**: one thin line — game, count, next hunt; click opens the
  game's Cheevio page. The × button in the header hides to the tray; dragging the header
  or banner moves the window.
- **Unlock popup** (`ui/unlock.html`): Cheevio's own, not a Windows toast — a small black capsule that drops in at
  the top middle of the screen the companion is on, with the achievement's picture, name, rarity (in the site's rarity
  colour) and game; it stays 5 seconds (longer while the mouse is on it), and a click opens the game on Cheevio. Not over
  games in exclusive fullscreen (nothing is). Every unlock is recorded in `companion-data.json` (profile folder).
  **Unlock sound** (default off): Chime, Pluck, Sunrise or Tap tap, with a volume; Chime is made by the app itself, the
  others are in `src-tauri/sounds/` (made by `make.py` there).
- **Session recap**: when a game closes (or changes), the same popup, in green, says what the session brought —
  "Session over · Team Fortress 2 · 1h 20m · 2 unlocked". Sessions under a minute stay quiet; quitting the app flushes
  the session without one. The popup shows top middle, top right or bottom right (Settings: Popup).
- **Tray badge**: the tray icon carries how many achievements are left in the game running (99+ over 99), drawn by
  the app (main.rs: badged); none when no game runs.
- **Playtime counter**: sessions are recorded and the window shows "Playtime today".
- **Click an achievement**: opens that game on cheevio.sylent.eu in your default browser.
- **Hunt list**: the star on each achievement marks it as a hunt target; hunted
  achievements float to the top. The **★ button** in the window header opens the hunt
  overview: every starred achievement across all games, grouped by game, each with what
  to do, how rare it is and a Guide button (Steam's guides) — the star
  un-stars, a row opens the game on the site. Names come from the helper (cached);
  games the app has never seen show as "App <appid>".
- **Current goal**: pin one hunted achievement per game (the pin in the Hunts tab); it sits on top of the game view,
  in pink, and in the mini bar. Unstarring it unpins it.
- **"?" on an achievement**: opens Steam's guides for the game, searched for its name (a hidden one: the game's guides).
- **Weekly challenge**: the site's challenge of the week (the helper's `/challenge`, asked at most every 30 minutes):
  its name, the days left, your points and your place among the Steam group's members.
- **Search**: the Hunts and History tabs have a search box; History also has All / This game (the game running).
- **Unlock history**: the **History tab** in the header shows the latest unlocks
  (up to 300) with game, date and rarity color, from the local record — no helper
  needed. A refresh never yanks you out of these list views.
- **Quiet hours** (default 23:00–8:00; both ends choosable in the settings panel):
  popups are suppressed; unlocks are still
  recorded and shown in the window.
- **Start hidden** (default): launches straight into the tray; the window appears on
  demand (hotkey, tray click). "Show window at start" is in the settings panel.
- **Click-through mode**: clicks pass through the window to the game; the
  hotkey switches it back off and shows the window.
- **Live tray tooltip**: hovering the tray icon shows the game, your count and the next
  hunt, without opening the window.
- **Account picker**: when several Steam users exist on the PC, a dropdown in the window
  header switches whose achievements are shown (choice remembered).
- **Now hunting**: the app reads Steam's libraries (registry → `libraryfolders.vdf` →
  `appmanifest_*.acf`) and looks at the running programs every 5 s; when the running game
  changes, the companion refreshes. The games are read again every 2 minutes, tools such as
  Wallpaper Engine are left out (steam.rs: `TOOLS`), and of several the one started last counts.
- **Tray icon** (bottom right): click to show/hide the companion, right-click for the
  menu (Show companion, Open cheevio.sylent.eu, Settings…, Quit). The menu is a small
  Cheevio-styled window (`ui/menu.html`) in the site's colors — the native Windows
  menu cannot be styled — positioned at the tray icon; clicking elsewhere or Escape
  dismisses it.
  Closing the window hides it to the tray; the app keeps running.
- **Global hotkey**, `F8` unless changed in Settings (F1–F12 alone, or a letter, digit or F key with
  Ctrl/Alt/Shift): flips the companion over your game and back (and is the way out of click-through mode).
- **First start**: the window opens with a short tip (the tray, the key) until you click "Got it".
- **Updates**: a signed new version shows a notice; one click installs it and opens the app again.
  To release: `npm run release` (needs the key in `%USERPROFILE%\.tauri\cheevio-updater.key`), then upload
  `Cheevio-Companion-setup.exe`, its `.sig` and `latest.json` to a GitHub release tagged `v<version>`.
- **Log**: errors and crashes go to `cheevio.log` in the data folder.
- **Start with Windows**: a switch in the settings panel.
- **Update notice**: checks GitHub (`REPO` in main.rs) on start and every 6 h; a newer release
  gets one toast, and a bar on every tab (a button in mini mode) till it's installed or put off with ×.
- **One data folder** (`%APPDATA%/Cheevio`), the same as the Electron version's: stars, history
  and settings carry over.
- **Little memory while hidden**: a window hidden for a minute is taken down, and made again
  when it's wanted.

### Notes

- The helper only answers Cheevio's own pages, so the companion's requests carry the
  site's Origin (`https://cheevio.sylent.eu`) — this is Cheevio's own app asking its own
  helper. If the helper ever asks for a human check (Turnstile), the companion says
  "Open cheevio.sylent.eu once".
- Games without Steam achievements (or with everything already unlocked) show no
  "next locked" list — e.g. World of Tanks has 60 Steam achievements, all unlocked.
- `companion-data.json` has a copy from the save before (`.bak`), used when the file is
  damaged; the damaged one is kept as `companion-data-old-<time>.json`.
- Steam's own files are read only; when they're missing or odd, the 5-minute looks at the
  helper do alone.
- Always-on-top may not show over games running in exclusive fullscreen; a normal app
  cannot draw inside a game like Steam's overlay does.

</details>

---

<sub>Made by Sylent. Not affiliated with Valve or Steam.</sub>
