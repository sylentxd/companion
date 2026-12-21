/* The companion window's bridge: view updates from the main process (companion.js: send()),
   and the requests back — open a Cheevio page in the browser, toggle a hunt star,
   switch the Steam account, hover (auto-fade), hide to the tray, open settings (right-click),
   switch views (hunt list, unlock history).
   Sandboxed preload — only these messages cross over. */

const { contextBridge, ipcRenderer } = require("electron");

contextBridge.exposeInMainWorld("companion", {
  onUpdate: (callback) => {
    ipcRenderer.on("companion:update", (event, view) => callback(view));
  },
  open: (url) => ipcRenderer.send("companion:open", url),
  toggleHunt: (appid, id) => ipcRenderer.send("companion:hunt", { appid, id }),
  setIdentity: (steamid) => ipcRenderer.send("companion:identity", steamid),
  hover: (over) => ipcRenderer.send("companion:hover", over),
  hide: () => ipcRenderer.send("companion:hide"),
  settings: () => ipcRenderer.send("companion:settings"),
  setView: (mode) => ipcRenderer.send("companion:view", mode),
});
