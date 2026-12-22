// Builds a signed installer and the latest.json the app checks for updates.
// Upload both (and the .sig) to a GitHub release tagged v<version>.
// The private key never goes in this folder: by default it is read from %USERPROFILE%\.tauri.
const { execSync } = require("child_process");
const fs = require("fs"), path = require("path"), os = require("os");

const key = process.env.TAURI_SIGNING_PRIVATE_KEY_PATH || path.join(os.homedir(), ".tauri", "cheevio-updater.key");
if (!fs.existsSync(key)) { console.error(`No signing key at ${key}`); process.exit(1); }
const env = { ...process.env, TAURI_SIGNING_PRIVATE_KEY: fs.readFileSync(key, "utf8").trim(), TAURI_SIGNING_PRIVATE_KEY_PASSWORD: process.env.TAURI_SIGNING_PRIVATE_KEY_PASSWORD || "" };
execSync(".\\build.cmd node node_modules/@tauri-apps/cli/tauri.js build", { stdio: "inherit", env });

const version = fs.readFileSync("src-tauri/Cargo.toml", "utf8").match(/^version = "(.+)"/m)[1];
const folder = path.join(process.env.CARGO_TARGET_DIR || "src-tauri/target", "release/bundle/nsis");
const built = `Cheevio Companion_${version}_x64-setup.exe`;
// One name for every version, so the site's link to the newest release's file always works
// (and no space: GitHub turns spaces in file names into dots, and the update link would miss).
const setup = "Cheevio-Companion-setup.exe";
for (const end of ["", ".sig"]) fs.renameSync(path.join(folder, built + end), path.join(folder, setup + end));
const latest = {
  version,
  pub_date: new Date().toISOString(),
  platforms: { "windows-x86_64": {
    signature: fs.readFileSync(path.join(folder, setup + ".sig"), "utf8"),
    url: `https://github.com/sylentxd/companion/releases/download/v${version}/${setup}`,
  } },
};
fs.writeFileSync(path.join(folder, "latest.json"), JSON.stringify(latest, null, 2));
console.log(`Ready in ${folder}: ${setup}, ${setup}.sig, latest.json`);
