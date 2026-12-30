import test from "node:test";
import assert from "node:assert/strict";
import { lib, read } from "./load.mjs";

const L = await lib("limits");
const { duration } = await lib("format");
const { dict } = await lib("i18n");
const en = (k) => dict.en[k];
const trk = (k) => dict.tr[k];
const pcEn = (v) => `${Math.round(v)}%`;
const { num } = await lib("format");
const numTr = (v, d) => num(v, d, "tr");
const numEn = (v, d) => num(v, d, "en");
const pcTr = (v) => `%${Math.round(v)}`;

test("every reason and drive state has its words in both languages", () => {
  for (const table of [L.CPU_REASONS, L.GPU_REASONS]) {
    for (const [id, r] of Object.entries(table)) {
      for (const k of [r.label, r.tip]) assert.ok(k in dict.en && k in dict.tr, `${id}: ${k}`);
    }
  }
  for (const k of Object.values(L.THROTTLE_TEXT)) assert.ok(k in dict.en && k in dict.tr, k);
  for (const [id, r] of Object.entries(L.CPU_MEASURED)) {
    for (const k of [r.label, r.tip]) assert.ok(k in dict.en && k in dict.tr, `${id}: ${k}`);
  }
  // the ids are the backend's (pdh.rs cpu_limit_reasons, cpulimit.rs reasons_of, gpusensors.rs NVML_LIMITS, adl.rs
  // ADL_THROTTLE, levelzero.rs ZE_LIMITS)
  assert.deepEqual(Object.keys(L.CPU_REASONS), ["thermal", "power", "dependency", "other", "policy"]);
  assert.deepEqual(Object.keys(L.CPU_MEASURED), ["power", "current", "thermal"]);
  assert.deepEqual(Object.keys(L.GPU_REASONS), ["power", "current", "thermal", "voltage", "hwThermal", "hwSlowdown", "powerBrake", "dependency"]);
  const pdh = read("src-tauri/src/pdh.rs");
  for (const id of ["thermal", "power", "dependency", "other", "policy"]) assert.match(pdh, new RegExp(`"${id}"`), id);
  const cpulimit = read("src-tauri/src/cpulimit.rs");
  for (const id of Object.keys(L.CPU_MEASURED)) assert.match(cpulimit, new RegExp(`out\\.push\\("${id}"\\)`), id);
  const gpu = read("src-tauri/src/gpusensors.rs");
  const adl = read("src-tauri/src/adl.rs");
  const ze = read("src-tauri/src/levelzero.rs");
  const named = new Set(
    [...`${gpu}\n${adl}\n${ze}`.matchAll(/\((?:0x[0-9a-f]+|1 << \d+), "(\w+)"\)/g)].map((m) => m[1]),
  );
  assert.deepEqual([...named].sort(), Object.keys(L.GPU_REASONS).sort(), "every id a driver can give has words, and no others");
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

test("the GPU line: the driver's limit reasons, nothing for a card that can't say", () => {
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
  assert.match(cpu, /const limit = \$derived\(store\.limits\.cpu\?\.value \?\? store\.limits\.cpuIdle\);/);
  assert.match(cpu, /\{#if limit && cpuViewLimited\(limit\) && show\("limit"\)\}/, "no line while nothing limits it (no \"None\" row)");
  assert.match(cpu, /value=\{cpuViewText\(limit, tr, pc\)\} title=\{cpuViewTip\(limit, tr, pc, num\)\} tone=\{cpuViewTone\(limit\)\}/);
  const gpu = read("src/lib/tiles/GpuTile.svelte");
  assert.match(gpu, /gpuLine\(store\.limits\.gpus\[g\.luid\]\?\.value \?\? null, g\.sensors\.limitReasons\)/, "per card");
  assert.match(gpu, /value=\{gpuLineText\(lim, tr\)\} title=\{gpuLineTip\(lim, gpu\.name, tr\)\} tone=\{limitTone\(lim\)\}/);
  assert.match(cpu, /m\.cpuLimitSource == null && show\("limit"\) \? tr\("limCpuNoSource"\) : ""/, "the hint in the power row's tooltip, never a line");
  assert.match(gpu, /\{#if lim\?\.length && show\("limit"\)\}/, "no line while nothing limits it (no \"None\" row)");
  const disk = read("src/lib/tiles/DiskTile.svelte");
  assert.match(disk, /throttleRows = \$derived\(adv && show\("throttle"\) && !covered\("throttle"\) \? throttling : \[\]\)/);
  assert.match(disk, /\{#if show\("throttle"\) && driveThrottle\(h\)\}[\s\S]*?<span class="hsum tstate">\{tr\(THROTTLE_TEXT\[k\]\)\}<\/span>/, "in the health list, unless the row is off");
  assert.match(disk, /const now = show\("throttle"\) \? driveThrottle\(h\) : null;/, "its explanation in the tooltip too");
  // the tooltip, the separate lines, the health list's line (its condition and its state): no other place
  assert.equal(disk.match(/driveThrottle\(h\)/g).length, 4);
  assert.match(disk, /\.\.\.tmtLines\(n, tr, spanText, count\)/, "lifetime totals in the health tooltip");
  const store = read("src/lib/metrics.svelte.ts");
  assert.match(store, /this\.holdLimits\(m\);/);
  assert.match(store, /const view = cpuLimitView\(m\.cpuLimit, m\);/);
  assert.match(store, /hold\(this\.limits\.cpu, cpuViewLimited\(view\) \? view : null, now\)/);
  assert.match(store, /sameCpuView\(idle, this\.limits\.cpuIdle\) \? this\.limits\.cpuIdle : idle/, "an unchanged idle line keeps its object");
  assert.match(store, /hold\(this\.limits\.gpus\[g\.luid\] \?\? null, gpuLimited\(g\.sensors\.limitReasons\), now\)/);
  assert.match(store, /if \(!unchanged\) this\.limits = \{ cpu, cpuIdle, gpus \};/, "nothing limited: no new object");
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
  // the measured limit (cpulimit.rs)
  assert.match(rust, /pub cpu_limit_reasons: Option<Vec<&'static str>>,/);
  assert.match(rust, /pub cpu_limit_source: Option<&'static str>,/);
  assert.match(rust, /pub cpu_limiters: Option<crate::cpulimit::Limiters>,/);
  assert.doesNotMatch(rust, /power_cap|tjmax|Estimator/, "no estimate is left");
  assert.match(store, /cpuLimitReasons\?: string\[\] \| null;/);
  assert.match(store, /cpuLimitSource\?: string \| null;/);
  assert.match(store, /cpuLimiters\?: Limiters \| null;/);
  assert.doesNotMatch(store, /cpuPowerCap|cpuTjmax/);
  const cl = read("src-tauri/src/cpulimit.rs");
  assert.match(cl, /pub struct Pair \{\s*pub value: Option<f32>,\s*pub limit: Option<f32>,\s*pub pct: f32,\s*\}/);
  for (const f of ["ppt", "tdc", "edc", "thm"]) assert.match(cl, new RegExp(`pub ${f}: Option<Pair>,`), f);
  for (const f of ["power_flag", "thermal_flag", "current_flag"]) assert.match(cl, new RegExp(`pub ${f}: bool,`), f);
  assert.match(cl, /#\[serde\(rename_all = "camelCase"\)\]\npub struct Limiters/);
  assert.match(read("src-tauri/src/gpusensors.rs"), /pub limit_source: Option<&'static str>,/);
  assert.match(store, /limitSource\?: string \| null;/);
  assert.match(store, /limitReasons\?: string\[\] \| null;/);
  assert.match(store, /throttle\?: string \| null;/);
});

test("Customize greys out the new rows where they can never appear", () => {
  const caps = read("src/lib/caps.svelte.ts");
  // the CPU limit counters are read only while the popup is open: judged by whether one was ever seen
  assert.match(caps, /once\("cpu\.limit", m\.cpuLimit != null \|\| m\.cpuLimitReasons != null, "capNotReported"\);/);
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

test("the CPU limit is read only while it can be seen (the popup, the command line) or the CSV log is on", () => {
  const rust = read("src-tauri/src/metrics.rs");
  assert.match(rust, /c\.cpu_limit = if visible \|\| f\.log \{ p\.cpu_limit\(\) \} else \{ None \};/);
  assert.match(read("src-tauri/src/lib.rs"), /features\.log = log_cfg\.on;/, "only while the log is on");
  assert.match(read("src-tauri/src/cli.rs"), /sampler\.sample\(true, features\);/, "the command line samples as visible");
  // a slowdown is "now" only between reads at most 75 s apart (30 s on screen, 60 s in the background)
  assert.match(rust, /const HEALTH_COMPARE_MAX: Duration = Duration::from_secs\(75\);/);
  assert.match(read("src-tauri/src/cli.rs"), /two reads more than 75 s apart are not compared/);
});

test("the wording: what limits the CPU, and when the rows appear", () => {
  assert.match(dict.tr.limitRowCpuTip, /^Yalnızca işlemciyi bir şey sınırlarken görünür: .*Hiçbir zaman tahmin edilmez\.$/);
  assert.match(dict.tr.limitRowGpuTip, /^Yalnızca kartı bir şey sınırlarken görünür; .*İşlemciye gömülü AMD kartlarında .*gösterilmez\.$/);
  // the tiles have no "None" row, so nothing may promise one
  for (const lang of ["en", "tr"]) for (const k of ["limitRowCpuTip", "limitRowGpuTip"]) assert.doesNotMatch(dict[lang][k], /"(None|Yok)"/, `${lang}.${k}`);
  // nothing anywhere speaks of an estimate any more
  for (const lang of ["en", "tr"]) {
    for (const [k, v] of Object.entries(dict[lang])) {
      const said = v.replace(/Never estimated\.|Hiçbir zaman tahmin edilmez\./, "");
      if (k.startsWith("lim") || k.startsWith("cpuLimit")) assert.doesNotMatch(said, /tahmin|estimat/i, `${lang}.${k}`);
    }
  }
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

// ---- the CPU's measured limit (cpulimit.rs): "At power limit" (numbers in the tooltip), always there where it is measured

const clear = { pct: 100, flags: 0, reasons: [] };
const pair = (value, limit) => ({ value, limit, pct: (value / limit) * 100 });
/** What Ryzen Master shows for a 9600X under full load. */
const smu = (o = {}) => ({ ppt: pair(87.6, 88), tdc: pair(61, 75), edc: pair(90, 150), thm: pair(64, 95), source: "smu", origin: "lhm", ...o });
const sample = (reasons, source, limiters = null) => ({ cpuLimitReasons: reasons, cpuLimitSource: source, cpuLimiters: limiters });

test("the CPU line from measured limiters: power, current, heat, none; no line without a measured source", () => {
  const v = L.cpuLimitView(clear, sample(["power"], "smu", smu()));
  assert.deepEqual(v, { reasons: ["power"], source: "smu", os: null, limiters: smu() });
  assert.equal(L.cpuViewLimited(v), true);
  assert.equal(L.cpuViewText(v, trk, pcTr), "Güç sınırında");
  assert.equal(L.cpuViewText(v, en, pcEn), "At power limit");
  assert.equal(L.cpuViewTone(v), undefined, "a power limit is normal work");
  const cur = L.cpuLimitView(clear, sample(["current"], "smu", smu({ tdc: pair(74.6, 75) })));
  assert.equal(L.cpuViewText(cur, trk, pcTr), "Akım sınırında");
  const edc = L.cpuLimitView(clear, sample(["current"], "smu", smu({ edc: pair(150, 150) })));
  assert.equal(L.cpuViewText(edc, en, pcEn), "At current limit");
  const heat = L.cpuLimitView(clear, sample(["thermal"], "smu", smu({ thm: pair(94.6, 95) })));
  assert.equal(L.cpuViewText(heat, trk, pcTr), "Sıcaklık sınırında");
  assert.equal(L.cpuViewTone(heat), "warn");
  // HWiNFO's shares alone
  const share = L.cpuLimitView(null, sample(["power"], "smu", { ppt: { value: null, limit: null, pct: 99.6 }, source: "smu", origin: "hwinfo" }));
  assert.equal(L.cpuViewText(share, en, pcEn), "At power limit");
  // Intel status bits: the reason without numbers
  const msr = L.cpuLimitView(null, sample(["power", "thermal"], "msr", { powerFlag: true, thermalFlag: true, source: "msr", origin: "hwinfo" }));
  assert.equal(L.cpuViewText(msr, trk, pcTr), "Güç sınırında · Sıcaklık sınırında");
  // measured, nothing reached: the line stays ("Yok"), so the tile keeps its height
  const none = L.cpuLimitView(clear, sample([], "smu", smu({ ppt: pair(40, 88) })));
  assert.equal(L.cpuViewLimited(none), false);
  assert.equal(L.cpuViewText(none, trk, pcTr), "Yok");
  assert.equal(L.cpuViewText(none, en, pcEn), "None");
  // Windows' own limit: with its share and reasons, also next to measured ones
  const os = L.cpuLimitView({ pct: 85, flags: 1, reasons: ["thermal"] }, sample(["power", "os"], "smu", smu()));
  assert.equal(L.cpuViewText(os, en, pcEn), "At power limit · 85% · Heat");
  assert.equal(L.cpuViewTone(os), "warn");
  const onlyOs = L.cpuLimitView({ pct: 60, flags: 0, reasons: ["policy"] }, sample(["os"], "os"));
  assert.equal(L.cpuViewText(onlyOs, trk, pcTr), "%60 · Güç planı / pil");
  // nothing measured (this PC: a Ryzen, LHM 0.9.6, Windows at 100 %): no line at all, never a guess
  assert.equal(L.cpuLimitView(clear, sample(null, null)), null);
  assert.equal(L.cpuLimitView(null, {}), null);
  assert.equal(L.cpuLimitView(clear, sample(["os"], "os")), null, "Windows' limit already over: nothing to show");
  assert.equal(L.cpuViewLimited(null), false);
  // ids the UI doesn't know are left out
  assert.deepEqual(L.cpuLimitView(null, sample(["future", "power"], "smu", smu())).reasons, ["power"]);
});

test("the CPU line's tooltip: what is reached, the limiters like Ryzen Master, and that it is measured", () => {
  const tip = L.cpuViewTip(L.cpuLimitView(clear, sample(["power"], "smu", smu())), trk, pcTr, numTr).split("\n");
  assert.match(tip[0], /^Güç sınırı: işlemcinin paket gücü \(PPT\) sınırına dayandı/);
  assert.equal(tip[1], "PPT 87,6 / 88 W · TDC 61 / 75 A · EDC 90 / 150 A · Sıcaklık 64 / 95 °C");
  assert.equal(tip[2], "Ölçülen: işlemcinin kendi sınırları (yazılımının SMU tablosu), Sensör Desteği (LibreHardwareMonitor) okuyor.");
  assert.equal(tip.length, 3);
  const own = L.cpuViewTip(L.cpuLimitView(null, sample(["power"], "smu", smu({ origin: "sensors" }))), trk, pcTr, numTr).split("\n");
  assert.equal(own.at(-1), "Ölçülen: işlemcinin kendi sınırları, Sensör Desteği yazılımının SMU tablosundan okuyor.", "Sensor Support's SMU helper");
  assert.match(read("src-tauri/src/smu.rs"), /source: "smu", origin: "sensors"/);
  const en1 = L.cpuViewTip(L.cpuLimitView(null, sample([], "smu", smu({ origin: "hwinfo", ppt: pair(41.2, 88) }))), en, pcEn, numEn).split("\n");
  assert.deepEqual(en1, [
    "The CPU isn't at any of its limits right now.",
    "PPT 41.2 / 88 W · TDC 61 / 75 A · EDC 90 / 150 A · Temperature 64 / 95 °C",
    "Measured: the CPU's own limiters (its firmware's SMU table), read by HWiNFO.",
  ]);
  const msr = L.cpuViewTip(L.cpuLimitView(null, sample(["thermal"], "msr", { thermalFlag: true, source: "msr", origin: "hwinfo" })), en, pcEn, numEn);
  assert.match(msr, /^Temperature limit: /);
  assert.match(msr, /\nMeasured: the CPU's throttle status bits, read by HWiNFO\.$/);
  const os = L.cpuViewTip(L.cpuLimitView({ pct: 85, flags: 1, reasons: ["thermal"] }, sample(["os"], "os")), trk, pcTr, numTr);
  assert.match(os, /tam performansının en çok %85 düzeyinde/);
  assert.match(os, /Performance Limit Flags/);
  assert.doesNotMatch(os, /dayanmıyor|Ölçülen/, "Windows' limit: its own source line only");
  assert.equal(L.limitersLine(null, en, pcEn, numEn), "");
  assert.equal(L.limitersLine({ edc: { value: null, limit: null, pct: 61.2 }, source: "smu", origin: "hwinfo" }, en, pcEn, numEn), "EDC 61%");
  for (const k of ["limCpuNone", "limSrcSmuLhm", "limSrcSmuHwinfo", "limSrcMsr", "limCpuNoSource", "limGpuNone", "limGpuSourceAmd", "limGpuSourceIntel"]) {
    assert.ok(dict.en[k] && dict.tr[k], k);
  }
  assert.match(dict.tr.limCpuNoSource, /Sensör Desteği ya da HWiNFO/);
});

test("an unchanged idle CPU line keeps its object; the GPU line is there whenever the driver says", () => {
  const a = L.cpuLimitView(clear, sample([], "smu", smu({ ppt: pair(40, 88) })));
  assert.ok(L.sameCpuView(a, L.cpuLimitView(clear, sample([], "smu", smu({ ppt: pair(40, 88) })))));
  assert.ok(!L.sameCpuView(a, L.cpuLimitView(clear, sample([], "smu", smu({ ppt: pair(41, 88) })))), "new values: the tooltip follows");
  assert.ok(!L.sameCpuView(a, null));
  assert.ok(L.sameCpuView(null, null));
  // GPU: held reasons first, [] while the driver says nothing limits it, null when the driver doesn't say
  assert.deepEqual(L.gpuLine(["power"], []), ["power"]);
  assert.deepEqual(L.gpuLine(null, []), []);
  assert.equal(L.gpuLine(null, null), null);
  assert.equal(L.gpuLine(null, undefined), null);
  assert.equal(L.gpuLineText([], trk), "Yok");
  assert.equal(L.gpuLineText(["power", "current"], en), "Power limit · Current limit");
  assert.deepEqual(L.gpuLineTip([], "AMD Radeon(TM) Graphics", trk).split("\n"), ["Ekran kartı şu an bir sınıra dayanmıyor.", "AMD sürücüsünden (ADL) okunur."]);
  assert.match(L.gpuLineTip(["thermal"], "Intel(R) Arc(TM) A770 Graphics", en), /^The card is running below its full clock\.\nHeat: [^\n]+\nRead from the Intel driver \(Level Zero\)\.$/);
  assert.match(L.gpuLineTip(["power"], "NVIDIA GeForce RTX 4070", en), /NVML/);
  assert.equal(L.gpuSourceKey("AMD Radeon RX 7900 XTX"), "limGpuSourceAmd");
  assert.equal(L.gpuSourceKey("Radeon RX 580 Series"), "limGpuSourceAmd");
});
