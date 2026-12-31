import test from "node:test";
import assert from "node:assert/strict";
import { read } from "./load.mjs";

const KEY = "pulsetray.settings.v1";
const disk = new Map();
globalThis.localStorage = { getItem: (k) => disk.get(k) ?? null, setItem: (k, v) => void disk.set(k, String(v)) };
const stored = () => JSON.parse(disk.get(KEY));

/** src/lib/settings.svelte.ts with real runes, a fresh one per call (it reads the storage once, when it is made). */
let n = 0;
async function load() {
  const { compileModule } = await import("svelte/compiler");
  const { stripTypeScriptTypes } = await import("node:module");
  let { code } = compileModule(stripTypeScriptTypes(read("src/lib/settings.svelte.ts"), { mode: "transform" }), { generate: "client", filename: "settings.svelte.js" }).js;
  code = code.replace(/(from\s+)(["'])([^"']+)\2/g, (_, from, q, spec) => {
    const url = spec.startsWith("./") ? new URL(`../src/lib/${spec.slice(2).replace(/\.ts$/, "")}.ts`, import.meta.url).href : import.meta.resolve(spec);
    return `${from}${q}${url}${q}`;
  });
  return (await import(`data:text/javascript,${encodeURIComponent(`${code}\n// ${++n}`)}`)).settings;
}

disk.clear();
const fresh = await load();
fresh.save();
const FIRST_DAY = stored();

/** Every stored value at something else than its default. */
const CHANGED = {
  theme: "dark", style: "glass", lang: "en", advanced: true, autoCheck: false, autoUpdate: false, dismissedNotice: "n1", pinned: true, hotkey: false,
  pingContinuous: true, pingTargets: ["nas.local"], sizes: { classic: { w: 500, h: 400 }, advanced: { w: 800, h: 700 } },
  tileSets: { classic: [...FIRST_DAY.tileSets.classic].reverse(), advanced: FIRST_DAY.tileSets.advanced.map((t) => ({ ...t, visible: !t.visible })) },
  details: { cpu: { hide: ["temp"], badge: null, charts: null } }, procTab: "mem", diskTab: "letters:C:", procGpu: null, historySecs: 900, trayIcon: "cpu",
  hud: { on: true, items: ["gpu"], opacity: 0.6, locked: true, hideFullscreen: false, compact: true, rings: ["battery", "fps"] },
  alerts: { disk: true, diskPct: 95, memory: true, temp: true, gpuTemp: 90, health: true, hog: true, hogPct: 80 },
  diskMonitor: false, csvLog: true, keepHistory: false, csvEvery: 30, lhm: true, lhmPort: 9000, sensorOfferHidden: true, sensorMigrateHidden: true, sensorAwakeHidden: true,
};

test("what is saved is read back whole", async () => {
  disk.set(KEY, JSON.stringify({ orderVersion: FIRST_DAY.orderVersion, ...CHANGED }));
  const s = await load();
  assert.equal(s.firstRun, false);
  s.save();
  const { tiles, orderVersion, ...saved } = stored();
  assert.deepEqual(tiles, CHANGED.tileSets.advanced, "what an older version reads");
  assert.equal(orderVersion, FIRST_DAY.orderVersion);
  assert.deepEqual(Object.keys(saved).sort(), Object.keys(CHANGED).sort(), "this test knows every setting");
  for (const k of Object.keys(CHANGED)) assert.deepEqual(saved[k], k === "details" ? s.details : CHANGED[k], k);
  assert.ok(s.details.cpu, "the tile's own choices too");
});

test("Reset to Defaults: every setting as on the first day, but what the user built or typed, Sensor Support and the window as it stands", async () => {
  disk.set(KEY, JSON.stringify({ orderVersion: FIRST_DAY.orderVersion, ...CHANGED }));
  const s = await load();
  const before = JSON.parse(JSON.stringify(s.details));
  assert.ok(before.cpu);
  s.reset();
  const kept = ["advanced", "sizes", "pinned", "tileSets", "details", "pingTargets", "keepHistory", "lhm", "lhmPort", "sensorOfferHidden", "sensorMigrateHidden", "sensorAwakeHidden", "dismissedNotice"];
  const after = stored();
  for (const k of Object.keys(CHANGED)) assert.deepEqual(after[k], k === "details" ? before : kept.includes(k) ? CHANGED[k] : FIRST_DAY[k], k);
  assert.equal(s.langPref, "auto");
  // the page shows it at once, and the next start reads the same
  assert.equal(s.hud.on, false);
  assert.deepEqual((await load()).hud, s.hud);
});
