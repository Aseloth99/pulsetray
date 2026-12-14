import test from "node:test";
import assert from "node:assert/strict";
import { lib, read } from "./load.mjs";

const L = await lib("limits");
const { duration } = await lib("format");
const { dict } = await lib("i18n");
const en = (k) => dict.en[k];
const trk = (k) => dict.tr[k];
const pcEn = (v) => `${Math.round(v)}%`;
const pcTr = (v) => `%${Math.round(v)}`;

test("every reason and drive state has its words in both languages", () => {
  for (const table of [L.CPU_REASONS, L.GPU_REASONS]) {
    for (const [id, r] of Object.entries(table)) {
      for (const k of [r.label, r.tip]) assert.ok(k in dict.en && k in dict.tr, `${id}: ${k}`);
    }
  }
  for (const k of Object.values(L.THROTTLE_TEXT)) assert.ok(k in dict.en && k in dict.tr, k);
  // the ids are the backend's (pdh.rs cpu_limit_reasons, gpusensors.rs NVML_LIMITS)
  assert.deepEqual(Object.keys(L.CPU_REASONS), ["thermal", "power", "dependency", "other", "policy"]);
  assert.deepEqual(Object.keys(L.GPU_REASONS), ["power", "thermal", "hwThermal", "hwSlowdown", "powerBrake"]);
  const pdh = read("src-tauri/src/pdh.rs");
  for (const id of ["thermal", "power", "dependency", "other", "policy"]) assert.match(pdh, new RegExp(`"${id}"`), id);
  const gpu = read("src-tauri/src/gpusensors.rs");
  for (const id of Object.keys(L.GPU_REASONS)) assert.match(gpu, new RegExp(`\\(0x[0-9a-f]+, "${id}"\\)`), id);
});

test("the CPU line: only while limited, '85% · Heat', with a tooltip that explains each reason", () => {
  assert.equal(L.cpuLimited(null), null);
  assert.equal(L.cpuLimited(undefined), null);
  assert.equal(L.cpuLimited({ pct: 100, flags: 0, reasons: [] }), null, "not limited: no line");
  const hot = { pct: 85, flags: 1, reasons: ["thermal"] };
  assert.equal(L.cpuLimited(hot), hot);
  assert.equal(L.cpuLimitText(hot, en, pcEn), "85% · Heat");
  assert.equal(L.cpuLimitText(hot, trk, pcTr), "%85 · Isı");
  assert.equal(L.cpuLimitText({ pct: 60, flags: 0, reasons: ["policy"] }, trk, pcTr), "%60 · Güç planı / pil");
  assert.equal(L.cpuLimitText({ pct: 70, flags: 3, reasons: ["thermal", "power"] }, en, pcEn), "70% · Heat · Power limit");
  const tip = L.limitTip("head", ["thermal", "other"], L.CPU_REASONS, trk, "limCpuSource").split("\n");
  assert.equal(tip[0], "head");
  assert.match(tip[1], /^Isı: /);
  assert.match(tip[2], /^Diğer: /);
  assert.match(tip[3], /Performance Limit Flags/, "says where it comes from");
  assert.equal(tip.length, 4);
  // an id the UI doesn't know (a newer backend) is left out rather than shown raw
  assert.equal(L.reasonLabels(["thermal", "future"], L.CPU_REASONS, en), "Heat");
});

test("the GPU line: NVIDIA's limit reasons, nothing for a card that can't say", () => {
  assert.equal(L.gpuLimited(null), null, "not NVIDIA");
  assert.equal(L.gpuLimited([]), null, "nothing limits it");
  assert.equal(L.gpuLimited(["future"]), null);
  assert.deepEqual(L.gpuLimited(["power", "thermal"]), ["power", "thermal"]);
  assert.equal(L.reasonLabels(["power", "hwThermal"], L.GPU_REASONS, trk), "Güç sınırı · Isı (donanım)");
});

test("heat and hardware protection are shown in the warning colour; a power plan or a power limit is normal work", () => {
  assert.equal(L.limitTone(["thermal"]), "warn");
  assert.equal(L.limitTone(["power", "hwSlowdown"]), "warn");
  assert.equal(L.limitTone(["powerBrake"]), "warn");
  assert.equal(L.limitTone(["power"]), undefined);
  assert.equal(L.limitTone(["policy"]), undefined);
  assert.equal(L.limitTone([]), undefined);
});

test("a limit stays on screen a few seconds after it ends, so the line doesn't flicker", () => {
  assert.equal(L.HOLD_MS, 4000);
  let h = L.hold(null, null, 1000);
  assert.equal(h, null, "nothing limited: nothing held");
  h = L.hold(h, ["power"], 1000);
  assert.deepEqual(h, { value: ["power"], at: 1000 });
  const held = L.hold(h, null, 3000);
  assert.equal(held, h, "the same object while held (nothing on screen recomputes)");
  assert.equal(L.hold(h, null, 4999), h);
  assert.equal(L.hold(h, null, 5000), null, "gone after HOLD_MS");
  assert.deepEqual(L.hold(h, ["thermal"], 2000), { value: ["thermal"], at: 2000 }, "a new reason replaces the old one at once");
  assert.equal(L.hold(h, null, 500), null, "a clock that went back drops it");
});

test("a drive's state: heavy / light slowdown since the previous read, or at its warning temperature", () => {
  const nvme = { tmt1Count: 0, tmt2Count: 0, tmt1Secs: 0, tmt2Secs: 0 };
  const h = (o) => ({ tempC: 50, warnC: 82, nvme, throttle: "none", ...o });
  assert.equal(L.driveThrottle(h({})), null);
  assert.equal(L.driveThrottle(h({ throttle: null })), null, "not known yet");
  assert.equal(L.driveThrottle(h({ throttle: "light" })), "light");
  assert.equal(L.driveThrottle(h({ throttle: "heavy", tempC: 90 })), "heavy", "a slowdown says more than the temperature");
  assert.equal(L.driveThrottle(h({ tempC: 82 })), "hot", "at the warning temperature");
  assert.equal(L.driveThrottle(h({ tempC: 81 })), null);
  assert.equal(L.driveThrottle(h({ tempC: 90, nvme: null })), null, "a SATA drive is only coloured, not said to slow down");
  assert.equal(L.driveThrottle(h({ tempC: 90, warnC: null })), null);
  assert.equal(L.driveThrottle({ tempC: 40, warnC: 70, nvme: null }), null, "an older backend without the field");
  assert.equal(L.THROTTLE_TEXT.light, "throttleLight");
  assert.equal(dict.tr.throttleLight, "Isıdan yavaşlıyor (hafif)");
  assert.equal(dict.tr.throttleHeavy, "Isıdan yavaşlıyor (ağır)");
});

const UNITS_TR = { d: "g", h: "sa", m: "dk", s: "sn" };
const UNITS_EN = { d: "d", h: "h", m: "min", s: "s" };

test("spans of seconds keep the seconds while they matter", () => {
  assert.equal(L.span(0, UNITS_TR), "0 dk", "none at all, next to minute counts");
  assert.equal(L.span(45, UNITS_TR), "45 sn");
  assert.equal(L.span(355, UNITS_TR), "5 dk 55 sn");
  assert.equal(L.span(360, UNITS_EN), "6 min");
  assert.equal(L.span(65535, UNITS_TR), "18 sa 12 dk");
  assert.equal(L.span(3 * 86400 + 4 * 3600 + 59, UNITS_EN), "3 d 4 h");
  assert.equal(L.span(-5, UNITS_EN), "0 min");
  assert.equal(L.span(1, UNITS_EN), "1 s");
});

test("the health tooltip's lifetime lines: how often and how long, both levels, the temperature times", () => {
  const fmt = (s) => L.span(s, UNITS_TR);
  const count = (n) => String(n);
  // what the dev machine's drive reports: 355 s light, the heavy time a placeholder, no transitions counted
  assert.deepEqual(L.tmtLines({ tmt1Count: 0, tmt2Count: 0, tmt1Secs: 355, tmt2Secs: null }, trk, fmt, count), [
    "Isıdan yavaşlama: toplam 5 dk 55 sn",
    "Hafif: 5 dk 55 sn · ağır: —",
  ]);
  assert.deepEqual(L.tmtLines({ tmt1Count: 7, tmt2Count: 2, tmt1Secs: 3600, tmt2Secs: 45, warnTempMinutes: 12, critTempMinutes: 0 }, trk, fmt, count), [
    "Isıdan yavaşlama: 9 kez, toplam 1 sa 0 dk",
    "Hafif: 1 sa 0 dk · ağır: 45 sn",
    "Uyarı / kritik sıcaklıkta geçen süre: 12 dk / 0 dk",
  ]);
  assert.deepEqual(L.tmtLines({ tmt1Count: 0, tmt2Count: 0, tmt1Secs: 0, tmt2Secs: 0 }, en, (s) => L.span(s, UNITS_EN), count), [
    "Heat slowdowns: none recorded",
  ]);
  assert.deepEqual(L.tmtLines({}, en, fmt, count), [], "an older backend: no lines");
});

test("the health tooltip's lines with fields the drive doesn't report (null: short log, all ones, placeholder)", () => {
  const fmt = (s) => L.span(s, UNITS_TR);
  const count = (n) => String(n);
  const none = { tmt1Count: null, tmt2Count: null, tmt1Secs: null, tmt2Secs: null, warnTempMinutes: null, critTempMinutes: null };
  assert.deepEqual(L.tmtLines(none, trk, fmt, count), [], "nothing reported: no lines, not \"none recorded\"");
  // times without counts (the counts all ones): the time line, no "N kez"
  assert.deepEqual(L.tmtLines({ ...none, tmt1Secs: 120, tmt2Secs: 0 }, trk, fmt, count), [
    "Isıdan yavaşlama: toplam 2 dk",
    "Hafif: 2 dk · ağır: 0 dk",
  ]);
  // one count reported: only it is added up
  assert.deepEqual(L.tmtLines({ ...none, tmt1Count: 3, tmt1Secs: 60 }, trk, fmt, count), [
    "Isıdan yavaşlama: 3 kez, toplam 1 dk",
    "Hafif: 1 dk · ağır: —",
  ]);
  // the temperature times: one not reported is a dash, not "0"
  assert.deepEqual(L.tmtLines({ ...none, warnTempMinutes: 5 }, trk, fmt, count), ["Uyarı / kritik sıcaklıkta geçen süre: 5 dk / —"]);
  assert.deepEqual(L.tmtLines({ ...none, warnTempMinutes: 0, critTempMinutes: 0 }, trk, fmt, count), []);
});

test("the tiles show the lines only while limited, and the store keeps them a moment", () => {
  const cpu = read("src/lib/tiles/CpuTile.svelte");
  assert.match(cpu, /const limit = \$derived\(store\.limits\.cpu\?\.value \?\? null\);/);
  assert.match(cpu, /\{#if limit && show\("limit"\)\}/);
  assert.match(cpu, /tone=\{limitTone\(limit\.reasons\)\}/);
  const gpu = read("src/lib/tiles/GpuTile.svelte");
  assert.match(gpu, /store\.limits\.gpus\[g\.luid\]\?\.value \?\? null/, "per card");
  assert.match(gpu, /\{#if lim && show\("limit"\)\}/);
  const disk = read("src/lib/tiles/DiskTile.svelte");
  assert.match(disk, /throttleRows = \$derived\(adv && show\("throttle"\) && !covered\("throttle"\) \? throttling : \[\]\)/);
  assert.match(disk, /\{#if show\("throttle"\) && driveThrottle\(h\)\}[\s\S]*?<span class="hsum tstate">\{tr\(THROTTLE_TEXT\[k\]\)\}<\/span>/, "in the health list, unless the row is off");
  assert.match(disk, /const now = show\("throttle"\) \? driveThrottle\(h\) : null;/, "its explanation in the tooltip too");
  // the tooltip, the separate lines, the health list's line (its condition and its state): no other place
  assert.equal(disk.match(/driveThrottle\(h\)/g).length, 4);
  assert.match(disk, /\.\.\.tmtLines\(n, tr, spanText, count\)/, "lifetime totals in the health tooltip");
  const store = read("src/lib/metrics.svelte.ts");
  assert.match(store, /this\.holdLimits\(m\);/);
  assert.match(store, /hold\(this\.limits\.cpu, cpuLimited\(m\.cpuLimit\), now\)/);
  assert.match(store, /hold\(this\.limits\.gpus\[g\.luid\] \?\? null, gpuLimited\(g\.sensors\.limitReasons\), now\)/);
  assert.match(store, /if \(!unchanged\) this\.limits = \{ cpu, gpus \};/, "nothing limited: no new object");
  // the warning colour of a value
  const kv = read("src/lib/Kv.svelte");
  assert.match(kv, /<span class="v \{tone \?\? ''\}" class:wrap>\{value\}<\/span>/);
});

test("the backend's names in the frontend's types (serde camelCase)", () => {
  const rust = read("src-tauri/src/metrics.rs");
  assert.match(rust, /pub cpu_limit: Option<CpuLimit>,/);
  const pdh = read("src-tauri/src/pdh.rs");
  assert.match(pdh, /pub struct CpuLimit \{\s*pub pct: f32,\s*pub flags: u32,\s*pub reasons: Vec<&'static str>,\s*\}/);
  assert.match(read("src-tauri/src/gpusensors.rs"), /pub limit_reasons: Option<Vec<&'static str>>,/);
  const disk = read("src-tauri/src/diskhealth.rs");
  // all six may be "not reported" (null)
  for (const f of ["warn_temp_minutes", "crit_temp_minutes", "tmt1_count", "tmt2_count", "tmt1_secs", "tmt2_secs"]) {
    assert.match(disk, new RegExp(`pub ${f}: Option<u32>,`), f);
  }
  assert.match(disk, /pub throttle: Option<&'static str>,/);
  const ts = read("src/lib/limits.ts");
  for (const f of ["warnTempMinutes", "critTempMinutes", "tmt1Count", "tmt2Count", "tmt1Secs", "tmt2Secs"]) {
    assert.match(ts, new RegExp(`${f}\\?: number \\| null;`), f);
  }
  const store = read("src/lib/metrics.svelte.ts");
  assert.match(store, /cpuLimit\?: CpuLimit \| null;/);
  assert.match(store, /limitReasons\?: string\[\] \| null;/);
  assert.match(store, /throttle\?: string \| null;/);
});

test("Customize greys out the new rows where they can never appear", () => {
  const caps = read("src/lib/caps.svelte.ts");
  // the CPU limit counters are read only while the popup is open: judged by whether one was ever seen
  assert.match(caps, /once\("cpu\.limit", m\.cpuLimit != null, "capNotReported"\);/);
  assert.match(caps, /if \(has\) this\.everSeen\.add\(cap\);\s*else if \(!this\.everSeen\.has\(cap\) && now - this\.firstSample >= HOLD_MS\) next\[cap\] = why;/);
  // the GPU: the cards' existing "seen once on a card in use" rule, NVIDIA's limit reasons ([] counts)
  assert.match(caps, /\["limit", \(s\) => s\.limitReasons, "capGpuLimit"\],/);
  assert.match(caps, /for \(const \[id, , why\] of GPU_FIELDS\) if \(!this\.gpuSeen\.has\(id\)\) next\[`gpu\.\$\{id\}`\] = why;/);
  // the drives: one that counts its heat slowdowns
  assert.match(caps, /live\("disk\.throttle", m\.diskHealth\.some\(\(h\) => h\.nvme\?\.tmt1Count != null\), "capDriveThrottle"\);/);
  for (const k of ["capGpuLimit", "capDriveThrottle"]) assert.ok(dict.en[k] && dict.tr[k], k);
  // none of them offers Sensor Support (it can't read them)
  const sensors = read("src/lib/sensors.ts");
  assert.doesNotMatch(sensors.match(/export const OFFER_CAPS = \{[\s\S]*?\} as const;/)[0], /limit|throttle/);
});

test("the CPU limit is read only while it can be seen (the popup, the command line)", () => {
  const rust = read("src-tauri/src/metrics.rs");
  assert.match(rust, /c\.cpu_limit = if visible \{ p\.cpu_limit\(\) \} else \{ None \};/);
  assert.match(read("src-tauri/src/cli.rs"), /sampler\.sample\(true, features\);/, "the command line samples as visible");
  // a slowdown is "now" only between reads at most 75 s apart (30 s on screen, 60 s in the background)
  assert.match(rust, /const HEALTH_COMPARE_MAX: Duration = Duration::from_secs\(75\);/);
  assert.match(read("src-tauri/src/cli.rs"), /two reads more than 75 s apart are not compared/);
});

test("the wording: what limits the CPU, and when the rows appear", () => {
  assert.equal(dict.tr.limitRowCpuTip, "İşlemci yalnızca sınırlandığında görünür.");
  assert.match(dict.tr.limitRowGpuTip, /^Ekran kartı yalnızca sınırlandığında görünür \(/);
  assert.equal(dict.tr.cpuLimitHead, "İşlemci şu an tam performansının en çok {n} düzeyinde çalışabiliyor.");
  // without a flag Windows names no reason: the power plan or battery saver is the usual one, not a certainty
  assert.match(dict.tr.limPolicyTip, /genellikle güç planı .*ya da pil tasarrufu/);
  assert.match(dict.en.limPolicyTip, /usually the power plan .*or battery saver/);
  // hours are "sa" in Turkish, in the uptime / battery times as in the heat slowdown times
  const tr = read("src/lib/tr.ts");
  assert.match(tr, /duration\(secs, settings\.lang === "tr" \? \{ d: "g", h: "sa", m: "dk" \}/);
  assert.match(tr, /span\(secs, settings\.lang === "tr" \? \{ d: "g", h: "sa", m: "dk", s: "sn" \}/);
  assert.equal(duration(5 * 3600 + 20 * 60, { d: "g", h: "sa", m: "dk" }), "5sa 20dk");
  assert.equal(duration(4 * 86400 + 21 * 3600, { d: "g", h: "sa", m: "dk" }), "4g 21sa");
});
