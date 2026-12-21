/* The tray menu's bridge: the chosen action goes to main.js (menu.js), and Escape
   asks to close. Sandboxed preload — only these messages cross over. */

const { contextBridge, ipcRenderer } = require("electron");

contextBridge.exposeInMainWorld("menu", {
  action: (name) => ipcRenderer.send("menu:action", name),
  close: () => ipcRenderer.send("menu:close"),
});
