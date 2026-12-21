/* The settings window's bridge: read the current settings, send a change, close the
   window, and receive fresh state when anything changes a setting (companion.js).
   Sandboxed preload — only these messages cross over. */

const { contextBridge, ipcRenderer } = require("electron");

contextBridge.exposeInMainWorld("settings", {
  get: () => ipcRenderer.invoke("settings:get"),
  set: (key, value) => ipcRenderer.send("settings:set", { key, value }),
  close: () => ipcRenderer.send("settings:close"),
  onUpdate: (callback) => {
    ipcRenderer.on("settings:update", (event, state) => callback(state));
  },
});
