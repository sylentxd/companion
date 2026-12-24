/* What the windows and the app say to each other (src-tauri/src/main.rs: page). Each window has its own few
   messages; the app takes only the ones that window may send. */
(() => {
  const { core, event, webviewWindow } = window.__TAURI__;
  const send = (action, value = null) => { core.invoke("page_action", { action, value }); };
  const here = webviewWindow.getCurrentWebviewWindow().label;
  // Listening first, then "ready": the app answers that with what to show.
  const waits = [];
  const on = (name, callback) => { waits.push(event.listen(name, (e) => callback(e.payload), { target: { kind: "WebviewWindow", label: here } })); };
  window.addEventListener("load", () => Promise.all(waits).then(() => send("ready")));

  window.companion = {
    onUpdate: (callback) => on("update", callback),
    onReveal: (callback) => on("reveal", callback),
    open: (url) => send("open", url),
    toggleHunt: (appid, id) => send("hunt", { appid, id }),
    toggleGoal: (appid, id) => send("goal", { appid, id }),
    setIdentity: (steamid) => send("identity", steamid),
    hide: () => send("hide"),
    settings: () => send("settings"),
    setView: (mode) => send("view", mode),
    welcomed: () => send("welcomed"),
    update: () => send("update"),
    updateLater: () => send("update-later"),
    setNote: (appid, id, text) => send("note", { appid, id, text }),
    friendsSeen: () => send("friends-seen"),
    closeRecap: () => send("recap-close"),
    saveRecap: (name, png) => send("recap-save", { name, png }),
  };
  window.settings = {
    onUpdate: (callback) => on("update", callback),
    set: (key, value) => send("set", { key, value }),
    hear: (tone) => send("hear", tone),
    signIn: () => send("signin"),
    cancelSignIn: () => send("signin-cancel"),
    signOut: () => send("signout"),
    close: () => send("close"),
  };
  window.menu = { onUpdate: (callback) => on("update", callback), action: (name) => send(name), close: () => send("close") };
  window.unlock = { onUpdate: (callback) => on("update", callback), open: (url) => send("open", url), done: () => send("done"),
    fit: (w, h) => send("fit", { w, h }) };

  // Dragging a header moves the window (not its buttons).
  document.addEventListener("mousedown", (e) => {
    if (e.button === 0 && e.target.closest("[data-drag]") && !e.target.closest("button, select, #bar-text")) { e.preventDefault(); send("drag"); }
  });
  // A picture that won't load goes away.
  document.addEventListener("error", (e) => { if (e.target instanceof HTMLImageElement) e.target.remove(); }, true);
  // No browser menu. (The companion opens its settings instead.)
  document.addEventListener("contextmenu", (e) => e.preventDefault());
})();
