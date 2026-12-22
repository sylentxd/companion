# Cheevio companion

A small Windows app that lives in the tray and shows one thing: the achievements you
have left in the game you are running. The website (https://cheevio.sylent.eu) stays
in your browser; this app is only the companion.

## Run it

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

## Where things are

- `src-tauri/src/core.rs`: what it all means — sessions, unlocks, summaries, stars, settings, the
  views. No windows, network or Steam files in it, so `tests.rs` can test all of it.
- `src-tauri/src/steam.rs`: Steam's own files (who is signed in, installed games, unlocks) and which
  game is running.
- `src-tauri/src/helper.rs`: questions to Cheevio's helper, and its daily puzzle.
- `src-tauri/src/main.rs`: the desktop side — windows, tray, hotkey, toasts, Start with Windows.
- `ui/`: the three windows, and `bridge.js`, their messages to and from the app.
- `CHEEVIO_USERDATA` (another data folder, side by side with the real app) and `CHEEVIO_STEAM_DIR`
  (another Steam folder) are for testing.

The Electron version before this one is still here (`main.js`, `companion.js` and the other files in
this folder; `npm run old:start`) until this one is proven with a real Steam.

## What it does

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
  every setting — quiet hours with a chosen from/until clock, summary time, show at
  start, click-through, auto-fade + see-through
  level, mini bar, sound, window size (site-style segmented pills), Start with Windows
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
- **Unlock toasts** name each new achievement with its rarity ("Engineer (0.4%) — Team
  Fortress 2"), and every unlock is recorded in `companion-data.json` (profile folder).
  **Sound on unlock** (default off): a short two-tone chime, made by
  the app itself.
- **Session toast**: when a game closes (or changes), a toast says what the session
  brought — "Team Fortress 2: 1h 20m played · 2 achievements unlocked". Sessions under
  a minute stay quiet; quitting the app flushes the session without a toast.
- **Playtime counter**: sessions are recorded and the window shows "Playtime today".
- **Click an achievement**: opens that game on cheevio.sylent.eu in your default browser.
- **Hunt list**: the star on each achievement marks it as a hunt target; hunted
  achievements float to the top. The **★ button** in the window header opens the hunt
  overview: every starred achievement across all games, grouped by game — the star
  un-stars, a row opens the game on the site. Names come from the helper (cached);
  games the app has never seen show as "App <appid>".
- **Unlock history**: the **History button** in the header shows the latest unlocks
  (up to 30) with game, date and rarity color, from the local record — no helper
  needed. A refresh never yanks you out of these list views.
- **Daily summary**: one quiet toast on the first look after the chosen hour
  (default 9 pm, set in the settings panel; an hour inside the quiet hours: the last one
  before them) — time played, unlocks,
  rarest find. **Weekly report**: the same on Sunday evenings, over the last 7 days.
- **Quiet hours** (default 23:00–8:00; both ends choosable in the settings panel):
  toasts are suppressed; unlocks are still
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
- **Global hotkey** `Ctrl+Alt+Shift+C`: flips the companion over your game and back (and is
  the way out of click-through mode).
- **Start with Windows**: a switch in the settings panel.
- **Update notice**: checks GitHub (`REPO` in main.rs) on start and every 6 h; a newer release
  gets one toast, and a click opens the download page.
- **One data folder** (`%APPDATA%/Cheevio`), the same as the Electron version's: stars, history
  and settings carry over.
- **Little memory while hidden**: a window hidden for a minute is taken down, and made again
  when it's wanted.

## Notes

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
