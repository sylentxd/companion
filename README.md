# Cheevio companion

A small Windows app that lives in the tray and shows one thing: the achievements you
have left in the game you are running. The website (https://cheevio.sylent.eu) stays
in your browser; this app is only the companion.

## Run it

```
npm start
```

(The launcher clears `ELECTRON_RUN_AS_NODE`, which is set on this machine and would make
Electron behave as plain Node. `CHEEVIO_USERDATA` overrides the profile folder, so a dev
run can sit side by side with the packaged app.)

## The exe

```
npm run dist
```

Builds `dist/Cheevio 0.8.1.exe` — a portable exe: double-click it, no install, nothing to
set up. It unpacks itself to a temp folder on first run. It is not code-signed, so Windows
SmartScreen may warn on first run: "More info" → "Run anyway".

## What it does

- **Companion window** (companion.js, with `companion.html` and `preload-companion.js`):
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
  helper about that one game — every 5 minutes while playing, and immediately when Steam
  writes to the game's own folder (a file watch; the helper's cached answers can still
  delay what shows). It solves the helper's daily proof-of-work puzzle itself, again
  each day when a new puzzle appears.
- **Settings panel** (settings.html, with `preload-settings.js`): one small window with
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
  **Sound on unlock** (default off): a short two-tone chime, generated
  once as `chime.wav` in the profile folder and played via PowerShell's SoundPlayer.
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
  (default 9 pm, set in the settings panel) — time played, unlocks,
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
- **Now hunting**: main.js reads Steam's libraries (registry → `libraryfolders.vdf` →
  `appmanifest_*.acf`) and polls the running processes every 15 s; when the running game
  changes, the companion refreshes.
- **Tray icon** (bottom right): click to show/hide the companion, right-click for the
  menu (Show companion, Open cheevio.sylent.eu, Settings…, Quit). The menu is a small
  Cheevio-styled window (menu.js, menu.html) in the site's colors — the native Windows
  menu cannot be styled — positioned at the tray icon; clicking elsewhere or Escape
  dismisses it.
  Closing the window hides it to the tray; the app keeps running.
- **Global hotkey** `Ctrl+Shift+C`: flips the companion over your game and back (and is
  the way out of click-through mode).
- **Start with Windows**: settings panel checkbox (packaged exe only); the login item
  points at the original portable exe, not the temp unpack.
- **Auto-update**: checks GitHub (`APP_REPO` in main.js) on start and every 6 h; a newer
  release is downloaded next to the original exe and a toast offers to quit and restart
  into it (dev runs, or a failed download, fall back to opening the download page).
- **One profile folder** (`%APPDATA%/Cheevio`, overridable with `CHEEVIO_USERDATA`): the
  portable exe unpacks to a new temp folder every run, so without this each run would
  start with a fresh profile and several copies could run at once.

## Notes

- The helper only answers Cheevio's own pages, so the companion's requests carry the
  site's Origin (`https://cheevio.sylent.eu`) — this is Cheevio's own app asking its own
  helper. If the helper ever asks for a human check (Turnstile), the companion says
  "Open cheevio.sylent.eu once".
- Games without Steam achievements (or with everything already unlocked) show no
  "next locked" list — e.g. World of Tanks has 60 Steam achievements, all unlocked.
- The Steam file watch needs the game's folder under `userdata/<accountid>/<appid>`;
  games that never write there (like WoT) are tracked by the 5-minute polling alone.
- Always-on-top may not show over games running in exclusive fullscreen; a normal app
  cannot draw inside a game like Steam's overlay does.
