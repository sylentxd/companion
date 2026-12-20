/* Cheevio app: the bridge between the site and the desktop (main.js).
   Exposed as window.cheevioApp inside the page. The site checks for it and stays a plain
   website everywhere else. Sandboxed preload: only these few messages cross over. */

const { contextBridge, ipcRenderer } = require("electron");

contextBridge.exposeInMainWorld("cheevioApp", {
  /** A native Windows toast. Clicking it focuses the app. */
  notify: (title, body) => ipcRenderer.send("app:notify", { title, body }),
  /** The tray icon's unread count. */
  setUnread: (n) => ipcRenderer.send("app:unread", n),
  /** The site's data as JSON; the app keeps it as a file in Documents/Cheevio/backups. */
  backup: (json) => ipcRenderer.send("app:backup", json),
  /** The global hotkey was pressed: the site jumps to its profile search. */
  onSearch: (callback) => {
    ipcRenderer.on("app:search", () => callback());
  },
  /** The hunt journal: the file's contents ("" when there is none yet), and saving it (JSON). */
  journalLoad: () => ipcRenderer.invoke("app:journal-load"),
  journalSave: (json) => ipcRenderer.send("app:journal-save", json),
  /** The app's version (package.json), for the status bar. */
  version: () => ipcRenderer.invoke("app:version"),
  /** The clipboard's text, for the sidebar's paste button. */
  readClipboard: () => ipcRenderer.invoke("app:clipboard"),
  /** Offline mode changed (the site answers from its keep): said in the tray's tooltip. */
  setOffline: (on) => ipcRenderer.send("app:offline", Boolean(on)),
  /** The game Steam is running right now (main.js watches): { appid, name } or null. */
  onNowHunting: (callback) => {
    ipcRenderer.on("app:now-hunting", (event, game) => callback(game));
  },
});
