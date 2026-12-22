/* What Steam itself keeps on this PC about your achievements (steam-stats.js). Steam notes every
   unlock in <Steam>/appcache/stats at once, so the companion (companion.js) sees it without waiting
   for the helper, whose answers can be kept a long time. Two small files in Valve's binary KeyValues:
     UserGameStats_<accountid>_<appid>.bin   which achievement bits you have, and when you got them
     UserGameStatsSchema_<appid>.bin         which bit is which achievement
   Only read, never written. Anything missing or odd gives null: the helper's answer is used alone. */

const path = require("path");
const fs = require("fs");

const ACHIEVEMENTS = 4;   // the stat type that holds achievement bits

const statsDir = (steamRoot) => path.join(steamRoot, "appcache", "stats");
const statsFile = (accountid, appid) => `UserGameStats_${accountid}_${appid}.bin`;

/** Valve's binary KeyValues as plain objects (keys in lower case). Throws on anything unexpected. */
function parseKeyValues(buf) {
  let at = 0;
  const text = () => {
    const end = buf.indexOf(0, at);
    if (end < 0) throw new Error("cut off");
    const out = buf.toString("utf8", at, end);
    at = end + 1;
    return out;
  };
  const map = (depth) => {
    if (depth > 32) throw new Error("too deep");
    const out = Object.create(null);
    while (at < buf.length) {
      const type = buf[at++];
      if (type === 8 || type === 11) return out;   // the end of this map
      const key = text().toLowerCase();
      if (type === 0) out[key] = map(depth + 1);
      else if (type === 1) out[key] = text();
      else if (type === 2 || type === 4 || type === 6) { out[key] = buf.readInt32LE(at); at += 4; }
      else if (type === 3) { out[key] = buf.readFloatLE(at); at += 4; }
      else if (type === 7 || type === 10) { out[key] = Number(buf.readBigUInt64LE(at)); at += 8; }
      else throw new Error(`unknown type ${type}`);
    }
    if (depth) throw new Error("cut off");
    return out;
  };
  return map(0);
}

const isMap = (value) => value !== null && typeof value === "object";

/** The achievements this Steam account has in this game: Map of achievement id → when (Unix seconds,
 *  0 when unknown). null when Steam keeps nothing here for it, or the files can't be read. */
function readLocalUnlocks(steamRoot, accountid, appid) {
  if (!steamRoot || !accountid || !appid) return null;
  try {
    const dir = statsDir(steamRoot);
    const mine = Object.values(parseKeyValues(fs.readFileSync(path.join(dir, statsFile(accountid, appid)))))[0];
    const schema = Object.values(parseKeyValues(fs.readFileSync(path.join(dir, `UserGameStatsSchema_${appid}.bin`))))[0];
    if (!isMap(mine) || !isMap(schema?.stats)) return null;
    const out = new Map();
    for (const [stat, def] of Object.entries(schema.stats)) {
      if (!isMap(def) || !isMap(def.bits) || Number(def.type_int ?? def.type) !== ACHIEVEMENTS) continue;
      const have = mine[stat];
      if (!isMap(have) || !Number.isInteger(have.data)) continue;
      for (const [key, bitDef] of Object.entries(def.bits)) {
        const bit = Number(bitDef?.bit ?? key);
        if (!bitDef?.name || !(bit >= 0 && bit < 32) || !((have.data >>> bit) & 1)) continue;
        out.set(String(bitDef.name), Number(have.achievementtimes?.[bit]) || 0);
      }
    }
    return out;
  } catch { return null; }
}

module.exports = { readLocalUnlocks, parseKeyValues, statsDir, statsFile };
