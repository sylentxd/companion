// Starts the app. ELECTRON_RUN_AS_NODE is set on this machine, which makes the Electron
// binary behave as plain Node — so it is cleared here before spawning Electron.
delete process.env.ELECTRON_RUN_AS_NODE;

const { spawn } = require("child_process");
const electron = require("electron");   // the binary's path, from the npm package

const child = spawn(electron, ["."], { stdio: "inherit", env: process.env });
child.on("exit", (code, signal) => process.exit(code ?? (signal ? 1 : 0)));
