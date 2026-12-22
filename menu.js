/* The tray menu (menu.js) — a small Cheevio-styled window instead of the native
   Windows menu, which cannot be styled. Opens on right-click at the tray icon
   (anchored to the cursor, which sits on the icon), in the site's colors
   (menu.html). Wired up in main.js: createTray(). */

const { BrowserWindow, ipcMain, screen } = require("electron");
const path = require("path");

function createMenu(options) {
  // Anchor: the cursor screen point at right-click — it sits on the tray icon and,
  // unlike tray.getBounds(), is in the same coordinate space as window positions
  // (icon bounds can be off on scaled displays).
  const getAnchor = options.getAnchor;           // () => { x, y }
  const actions = options.actions;               // { show, site, settings, quit }
  let win = null;

  // Like a native menu: grow toward the middle of the screen horizontally, open
  // upward when there is room and downward otherwise, always inside the work area.
  function position() {
    const point = getAnchor();
    const { workArea } = screen.getDisplayMatching(
      { x: point.x, y: point.y, width: 1, height: 1 });
    const { width, height } = win.getBounds();
    const midX = workArea.x + workArea.width / 2;
    let x = point.x < midX ? point.x : point.x - width;
    x = Math.min(Math.max(x, workArea.x), workArea.x + workArea.width - width);
    let y = point.y - height - 4;
    if (y < workArea.y) y = point.y + 24;   // no room above: open below the icon
    y = Math.min(Math.max(y, workArea.y), workArea.y + workArea.height - height);
    win.setPosition(Math.round(x), Math.round(y));
  }

  function open() {
    if (win && !win.isDestroyed()) {
      if (win.isVisible()) { win.hide(); return; }   // right-click again closes it
      position();
      win.show();
      win.focus();
      return;
    }
    win = new BrowserWindow({ width: 280, height: 200, frame: false, transparent: true,
      backgroundColor: "#00000000", show: false, alwaysOnTop: true, resizable: false,
      skipTaskbar: true, title: "Cheevio menu",
      webPreferences: { preload: path.join(__dirname, "preload-menu.js"),
        contextIsolation: true, nodeIntegration: false, sandbox: true } });
    win.setMenuBarVisibility(false);
    // Clicking anywhere else dismisses the menu, like a native one.
    win.on("blur", () => { if (win && !win.isDestroyed()) win.hide(); });
    win.on("closed", () => { win = null; });
    position();
    win.loadFile(path.join(__dirname, "menu.html")).then(() => {
      if (win && !win.isDestroyed()) { win.show(); win.focus(); }
    }).catch(() => {});
  }

  ipcMain.on("menu:action", (event, action) => {
    if (win && !win.isDestroyed()) win.hide();
    actions[action]?.();
  });
  ipcMain.on("menu:close", () => { if (win && !win.isDestroyed()) win.hide(); });

  return { open };
}

module.exports = { createMenu };
