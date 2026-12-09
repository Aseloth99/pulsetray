import test from "node:test";
import assert from "node:assert/strict";
import { lib, read } from "./load.mjs";

const s = await lib("sensors");
const { dict } = await lib("i18n");
const { DETAIL } = await lib("tiledetail");

const NAMES = { cpu: "CPU", gpu: "GPU", drive: "Drive", hotSpot: "Hot spot" };
const gpu = (luid, name, tempC = null, fanRpm = null, fanPct = null) => ({ luid, name, sensors: { tempC, fanRpm, fanPct } });
const report = (status, more = {}) => ({ status, cpuTempC: null, gpus: [], board: [], drives: [], fans: [], ...more });
const rtx = gpu("luid_a", "NVIDIA GeForce RTX 3060", 54, null, 40);
const DRIVES = [{ index: 0, model: "Samsung SSD 970 EVO Plus 1TB" }, { index: 1, model: "" }];
const view = (m, drives = DRIVES) => s.sensorView(m, drives, NAMES);
const pairs = (rows) => rows.map((r) => [r.label, r.tempC]);
const fanText = (f) => s.fanText(f, "Stopped");

test("without LibreHardwareMonitor the tile shows what the app reads by itself, and one quiet line says what is missing", () => {
  const m = {
    cpuTempC: 48,
    gpus: [rtx],
    diskHealth: [
      { index: 0, tempC: 41, warnC: 70, critC: 80 },
      { index: 1, tempC: 35, warnC: null, critC: null },
      { index: 2, tempC: null, warnC: null, critC: null },
    ],
    sensors: report("unavailable"),
  };
  const v = view(m);
  assert.equal(v.missing, true);
  assert.equal(v.empty, false);
  assert.deepEqual([v.cpu.label, v.cpu.tempC], ["CPU", 48]);
  assert.deepEqual(pairs(v.gpus), [["GPU", 54]], "one card: just 'GPU'");
  assert.equal(v.gpus[0].tip, "NVIDIA GeForce RTX 3060", "the full name as the tooltip");
  assert.deepEqual(pairs(v.drives), [["Samsung SSD 970 EVO Plus 1TB", 41], ["Drive 1", 35]], "a drive without a model is named by its number");
  assert.deepEqual(v.board, []);
  // the only fan a driver tells about: the graphics card's (a share where there is no speed)
  assert.deepEqual(v.fans.map((f) => [f.label, fanText(f)]), [["GPU", "40%"]]);
  assert.deepEqual([v.hottest.label, v.hottest.tempC], ["GPU", 54]);
});

test("switched off, still waiting or an older backend: no line about LibreHardwareMonitor", () => {
  for (const sensors of [report("off"), report("waiting"), undefined, null]) {
    const v = view({ cpuTempC: 48, gpus: [], sensors });
    assert.equal(v.missing, false, JSON.stringify(sensors));
    assert.equal(v.empty, false);
  }
  // readings left over in a report that is not "ok" are not shown
  const stale = report("unavailable", { board: [{ name: "System", group: "Board", tempC: 38 }], fans: [{ name: "CPU Fan", group: "Board", rpm: 1200 }] });
  const v = view({ cpuTempC: null, gpus: [], sensors: stale });
  assert.deepEqual([v.board, v.fans, v.hottest, v.empty, v.missing], [[], [], null, true, true]);
});

test("a PC where nothing can be read has an empty view (the tile says so instead of staying blank)", () => {
  const v = view({ cpuTempC: null, gpus: [gpu("luid_a", "Intel(R) UHD Graphics")], diskHealth: [], sensors: report("off") });
  assert.deepEqual([v.cpu, v.gpus, v.board, v.drives, v.fans, v.hottest], [null, [], [], [], [], null]);
  assert.equal(v.empty, true);
  assert.equal(v.missing, false);
});

test("LibreHardwareMonitor adds the motherboard, the fans and the cards it could not tie to one of the app's", () => {
  const twin = "NVIDIA GeForce RTX 3090";
  const m = {
    cpuTempC: 61.4,
    gpus: [gpu("luid_a", twin, 71), gpu("luid_b", twin), gpu("luid_c", "AMD Radeon(TM) Graphics", 47)],
    diskHealth: [],
    sensors: report("ok", {
      cpuTempC: 61.4,
      gpus: [
        { name: "AMD Radeon(TM) Graphics", tempC: 47, hotSpotC: 52.6, fanRpm: null, luid: "luid_c" },
        // two identical cards: the backend matches neither; the one the app has no temperature for is added
        { name: twin, tempC: 70, hotSpotC: null, fanRpm: 2100, luid: null },
        { name: twin, tempC: 64, hotSpotC: null, fanRpm: 1800, luid: null },
        // a card without a temperature has no row
        { name: "Other", tempC: null, hotSpotC: null, fanRpm: 900, luid: null },
      ],
      board: [
        { name: "System", group: "MSI MAG B550 TOMAHAWK", tempC: 38 },
        { name: "VRM MOS", group: "MSI MAG B550 TOMAHAWK", tempC: 96 },
      ],
      drives: [{ name: "WDC WD10EZEX", group: "", tempC: 33 }],
      fans: [
        { name: "CPU Fan", group: "MSI MAG B550 TOMAHAWK", rpm: 1187 },
        { name: "GPU Fan 1", group: twin, rpm: 2100 },
        { name: "GPU Fan 2", group: twin, rpm: 0 },
      ],
    }),
  };
  const v = view(m);
  assert.equal(v.missing, false);
  // several cards: the tabs' short names, identical ones numbered; then LibreHardwareMonitor's own
  assert.deepEqual(pairs(v.gpus), [
    ["GeForce RTX 3090 #1", 71],
    ["Radeon Graphics", 47],
    ["GeForce RTX 3090", 64],
  ]);
  assert.equal(new Set(v.gpus.map((r) => r.id)).size, v.gpus.length, "row ids are unique (they key the list)");
  assert.equal(v.gpus[1].tip, "AMD Radeon(TM) Graphics\nHot spot: 53 °C", "the matched card's hot spot is in its tooltip");
  assert.deepEqual(v.board.map((r) => [r.label, r.tip, r.tempC, r.tone]), [
    ["System", "MSI MAG B550 TOMAHAWK", 38, ""],
    ["VRM MOS", "MSI MAG B550 TOMAHAWK", 96, ""],
  ]);
  assert.deepEqual(pairs(v.drives), [["WDC WD10EZEX", 33]], "its drives where Windows gave no drive temperature");
  assert.deepEqual(v.fans.map((f) => [f.label, f.tip, fanText(f)]), [
    ["CPU Fan", "MSI MAG B550 TOMAHAWK", "1187 rpm"],
    ["GPU Fan 1", twin, "2100 rpm"],
    ["GPU Fan 2", twin, "Stopped"],
  ]);
  // a board input that reads high (nothing connected, or simply a warm spot) is listed but never the headline
  assert.deepEqual([v.hottest.label, v.hottest.tempC], ["GeForce RTX 3090 #1", 71], "the hottest of CPU and GPUs");
  const boardOnly = view({ cpuTempC: null, gpus: [], sensors: report("ok", { board: m.sensors.board }) });
  assert.deepEqual([boardOnly.hottest.label, boardOnly.hottest.tempC], ["VRM MOS", 96], "the others only where there is neither");
});

test("a card is never listed twice: LibreHardwareMonitor's unmatched cards only fill the gaps", () => {
  const twin = "NVIDIA GeForce RTX 3090";
  const loose = (tempC) => ({ name: twin, tempC, hotSpotC: null, fanRpm: null, luid: null });
  const rows = (gpus, theirs) => pairs(view({ cpuTempC: null, gpus, sensors: report("ok", { gpus: theirs }) }).gpus);
  // the driver gave both temperatures: nothing to add
  assert.deepEqual(rows([gpu("a", twin, 71), gpu("b", twin, 65)], [loose(70), loose(64)]), [
    ["GeForce RTX 3090 #1", 71],
    ["GeForce RTX 3090 #2", 65],
  ]);
  // it gave neither: both, under their own name (which is which cannot be told)
  assert.deepEqual(rows([gpu("a", twin), gpu("b", twin)], [loose(70), loose(64)]), [
    ["GeForce RTX 3090", 70],
    ["GeForce RTX 3090", 64],
  ]);
  // it gave the second one's only
  assert.deepEqual(rows([gpu("a", twin), gpu("b", twin, 65)], [loose(70), loose(64)]), [
    ["GeForce RTX 3090 #2", 65],
    ["GeForce RTX 3090", 70],
  ]);
  // another number of cards on the two sides: as many as are missing
  assert.deepEqual(rows([gpu("a", twin, 71), gpu("b", twin, 65), gpu("c", twin)], [loose(70), loose(64)]), [
    ["GeForce RTX 3090 #1", 71],
    ["GeForce RTX 3090 #2", 65],
  ]);
  assert.deepEqual(rows([gpu("a", twin, 71)], [loose(70), loose(64), loose(60)]), [["GPU", 71], ["GeForce RTX 3090", 64], ["GeForce RTX 3090", 60]]);
  // a card the app does not list at all
  assert.deepEqual(rows([gpu("a", "Intel(R) UHD Graphics 770")], [loose(70)]), [["GeForce RTX 3090", 70]]);
});

test("the drives' own readings win over LibreHardwareMonitor's (the same numbers as on the Disk tile)", () => {
  const m = {
    cpuTempC: null,
    gpus: [],
    diskHealth: [{ index: 0, tempC: 72, warnC: 70, critC: 80 }],
    sensors: report("ok", { drives: [{ name: "Samsung SSD 970 EVO Plus 1TB", group: "", tempC: 71 }, { name: "USB Disk", group: "", tempC: 30 }] }),
  };
  const v = view(m);
  assert.deepEqual(v.drives.map((r) => [r.label, r.tempC, r.tone]), [["Samsung SSD 970 EVO Plus 1TB", 72, "warn"]]);
});

test("a reading is marked when it is hot: the CPU and GPU limits of their own tiles, a drive's own limits", () => {
  const tones = (cpuTempC, gpuTemp, drive) =>
    (({ cpu, gpus, drives }) => [cpu.tone, gpus[0].tone, drives[0].tone])(
      view({ cpuTempC, gpus: [gpu("a", "RTX", gpuTemp)], diskHealth: [drive], sensors: report("off") }),
    );
  assert.deepEqual(tones(79, 79, { index: 0, tempC: 69, warnC: 70, critC: 80 }), ["", "", ""]);
  assert.deepEqual(tones(80, 80, { index: 0, tempC: 70, warnC: 70, critC: 80 }), ["warn", "warn", "warn"]);
  assert.deepEqual(tones(92, 90, { index: 0, tempC: 80, warnC: 70, critC: 80 }), ["bad", "bad", "bad"]);
  assert.deepEqual(tones(91, 89, { index: 0, tempC: 95, warnC: null, critC: null }), ["warn", "warn", ""], "a drive that names no limits is never marked");
  // LibreHardwareMonitor's drives carry no limits of their own
  const lhm = (t) => view({ cpuTempC: null, gpus: [], sensors: report("ok", { drives: [{ name: "D", group: "", tempC: t }] }) }).drives[0].tone;
  assert.deepEqual([lhm(59), lhm(60), lhm(70)], ["", "warn", "bad"]);
});

test("the small tile: the hottest reading big, then the next ones and the fastest fan", () => {
  const v = view({
    cpuTempC: 62,
    gpus: [gpu("a", "NVIDIA GeForce RTX 3060", 54)],
    diskHealth: [{ index: 0, tempC: 41, warnC: null, critC: null }],
    sensors: report("ok", {
      board: [{ name: "System", group: "B", tempC: 38 }, { name: "VRM MOS", group: "B", tempC: 47 }],
      fans: [{ name: "CPU Fan", group: "B", rpm: 1187 }, { name: "System Fan #1", group: "B", rpm: 842 }, { name: "GPU Fan 1", group: "G", rpm: 1320 }],
    }),
  });
  assert.equal(v.hottest.label, "CPU");
  const c = s.classicRows(v);
  assert.deepEqual(pairs(c.temps), [["GPU", 54], ["VRM MOS", 47]], "hottest first, without the big one");
  assert.equal(c.fan.label, "GPU Fan 1");
  // no fan: all three rows are temperatures; nothing at all: nothing
  const noFan = s.classicRows({ ...v, fans: [] });
  assert.deepEqual([noFan.temps.length, noFan.fan], [3, null]);
  const none = s.classicRows(view({ cpuTempC: null, gpus: [], sensors: report("unavailable") }));
  assert.deepEqual(none, { temps: [], fan: null });
});

test("fan text: the speed, 'stopped' for a resting fan, or the share where a driver only gives that", () => {
  assert.equal(fanText({ rpm: 1200, pct: null }), "1200 rpm");
  assert.equal(fanText({ rpm: 0, pct: null }), "Stopped", "a graphics card's fans rest while it is idle");
  assert.equal(s.fanText({ rpm: 0, pct: null }, "Duruyor"), "Duruyor");
  assert.equal(fanText({ rpm: null, pct: 45 }), "45%");
  assert.equal(s.fanText({ rpm: null, pct: 45 }, "Duruyor", "tr"), "%45", "the Turkish way round");
  assert.equal(s.fanText({ rpm: 900, pct: 45 }, "Duruyor", "tr"), "900 rpm");
  assert.equal(fanText({ rpm: null, pct: null }), "");
  // a card whose driver gives both: the speed
  const v = view({ cpuTempC: null, gpus: [gpu("a", "RX 580", null, 1500, 40)], sensors: report("off") });
  assert.deepEqual(v.fans.map(fanText), ["1500 rpm"]);
  assert.match(read("src/lib/tiles/SensorsTile.svelte"), /fanText\(f, tr\("fanStopped"\), settings\.lang\)/);
});

// ---- switching it on

test("switching it on: read at once when it answers, otherwise ask first", () => {
  assert.equal(s.setupStep("reachable"), "enable");
  assert.equal(s.setupStep("installed"), "start", "installed but not running: offer to start it");
  assert.equal(s.setupStep("missing"), "install", "not installed: offer to download and set it up");
  for (const odd of [undefined, null, "", "Reachable", "ok", 1, {}, ["missing"]]) {
    assert.equal(s.setupStep(odd), "fail", JSON.stringify(odd));
  }
});

test("every way a set-up or start can fail has one message", () => {
  const codes = { network: "lhmErrNetwork", checksum: "lhmErrChecksum", exists: "lhmErrExists", declined: "lhmErrDeclined", launch: "lhmErrLaunch" };
  for (const [code, key] of Object.entries(codes)) assert.equal(s.setupErrorKey(code), key);
  // everything else (unpacking, the disk, a second click, something unforeseen) is the general one
  for (const other of ["package", "write", "busy", "unsupported", "", "task 12 panicked", undefined, null, 5, new Error("x")]) {
    assert.equal(s.setupErrorKey(other), "lhmErrFailed", String(other));
  }
  // the backend's codes (lhmsetup.rs) are exactly the ones mapped here
  const rust = read("src-tauri/src/lhmsetup.rs");
  const sent = [...rust.matchAll(/SetupErr::\w+(?:\(_\))? => "(\w+)",/g)].map((m) => m[1]);
  assert.deepEqual(sent, ["busy", "unsupported", "network", "checksum", "exists", "package", "write", "declined", "launch"]);
  for (const key of new Set(sent.map(s.setupErrorKey))) assert.ok(key in dict.en && key in dict.tr, key);
});

test("the question before downloading says plainly what it is about, in both languages", () => {
  const en = `${dict.en.lhmInstallText} ${dict.en.lhmInstallNote}`;
  const tr = `${dict.tr.lhmInstallText} ${dict.tr.lhmInstallNote}`;
  const must = [
    [/third-party/, /Üçüncü taraf/i],
    [/open-source/, /açık kaynaklı/],
    [/official GitHub release/, /resmî GitHub sürümünden/],
    [/administrator rights/, /Yönetici izni/],
    [/not code-signed/, /kod imzalı değildir/],
    [/PawnIO driver/, /PawnIO sürücüsünü/],
    [/CPU temperature and the fans/, /işlemci sıcaklığını ve fanları/],
    [/only the GPU and disk temperatures/, /yalnızca ekran kartı ve disk sıcaklıkları/],
    [/port \{n\}/, /\{n\} numaralı port/],
    [/Windows Firewall is on/, /Windows Güvenlik Duvarı açık/],
  ];
  for (const [e, t] of must) {
    assert.match(en, e);
    assert.match(tr, t);
  }
  // LibreHardwareMonitor listens on every address of the PC: nothing may promise "this computer only"
  for (const [k, v] of [...Object.entries(dict.en), ...Object.entries(dict.tr)]) {
    if (!/^lhm|^sensors/.test(k)) continue;
    assert.doesNotMatch(v, /only (on )?this (PC|computer)|this (PC|computer) only|yalnızca bu bilgisayar|sadece bu bilgisayar/i, k);
  }
  assert.deepEqual([dict.en.lhmStartYes, dict.tr.lhmStartYes], ["Start", "Başlat"]);
  assert.deepEqual([dict.en.lhmInstallYes, dict.tr.lhmInstallYes], ["Download and Set Up", "İndir ve Kur"]);
  assert.match(dict.en.lhmStartText, /installed but not running.*administrator rights/);
  assert.match(dict.tr.lhmStartText, /kurulu ama çalışmıyor.*Yönetici izni/);
});

test("nothing is started or downloaded without a yes, and every failure leaves the feature off with one message", () => {
  const page = read("src/routes/+page.svelte");
  const flow = page.slice(page.indexOf("async function toggleLhm()"), page.indexOf("function cancelLhm()") + 220);
  // switching on only asks the backend what is there; the two actions sit behind the question's own button
  assert.match(flow, /step = setupStep\(await invoke\("sensors_state", \{ port: settings\.lhmPort \}\)\);/);
  assert.match(flow, /if \(step === "enable"\) setLhm\(true\);\s+else if \(step === "fail"\) lhmMsg = \{ text: tr\("lhmErrFailed"\), bad: true \};\s+else lhmAsk = step;/);
  const toggle = flow.slice(0, flow.indexOf("async function confirmLhm()"));
  assert.doesNotMatch(toggle, /sensors_start|sensors_install/, "the switch itself never starts or installs anything");
  assert.match(flow, /if \(ask === "start"\) await invoke\("sensors_start"\);\s+else await invoke\("sensors_install", \{ port: settings\.lhmPort \}\);\s+setLhm\(true\);/);
  assert.match(flow, /\} catch \(e\) \{\s+lhmMsg = \{ text: tr\(setupErrorKey\(e\)\), bad: true \};\s+\} finally \{\s+lhmAsk = null;\s+lhmBusy = false;/);
  assert.match(flow, /lhmAsk = null;\s+lhmMsg = \{ text: tr\("lhmCancelled"\), bad: false \};/, "Cancel says so too");
  assert.equal([...page.matchAll(/settings\.lhm = /g)].length, 1, "the setting is written in one place");
  assert.match(page, /function setLhm\(on: boolean\) \{\s+settings\.lhm = on;\s+settings\.save\(\);[^}]*if \(on\) settings\.reveal\("sensors"\);/);
  // the question is the app's own (drawn in the page), with both buttons, never a Windows message box
  assert.match(page, /<div class="ask" role="alertdialog"/);
  assert.match(page, /onclick=\{cancelLhm\}>\{tr\("lhmCancel"\)\}<\/button>/);
  assert.match(page, /onclick=\{confirmLhm\}>\{tr\(install \? "lhmInstallYes" : "lhmStartYes"\)\}<\/button>/);
  assert.match(page, /tr\("lhmInstallNote"\)\.replace\("\{n\}", String\(settings\.lhmPort\)\)/);
  assert.doesNotMatch(page, /\b(confirm|alert)\(/, "no browser dialogs");
  for (const file of ["src-tauri/src/lhmsetup.rs", "src-tauri/src/lhm.rs"]) assert.doesNotMatch(read(file), /MessageBox/, file);

  const rust = read("src-tauri/src/lhmsetup.rs");
  assert.match(rust, /w!\("runas"\)/, "started with administrator rights: Windows asks");
  assert.match(rust, /download\(RELEASE_URL, &zip_path, RELEASE_SIZE\)\s+\.and_then\(\|\(\)\| verify\(&zip_path, RELEASE_SHA256\)\)\s+\.and_then\(\|\(\)\| install_from\(&zip_path, &dest, port\)\);/, "checked before anything is unpacked");
  assert.match(rust, /releases\/download\/v0\.9\.6\/LibreHardwareMonitor\.zip";/);
  assert.match(rust, /RELEASE_SHA256: &str = "086d9f1b5a99e643edc2cfaaac16051685b551e4c5ac0b32a57c58c0e529c001";/);
  assert.match(rust, /RELEASE_SIZE: u64 = 6_632_626;/);
  assert.match(rust, /\.https_only\(true\)/);
  assert.doesNotMatch(rust, /add\("listenerIp"/, "no address is written into its settings");
  const lib = read("src-tauri/src/lib.rs");
  assert.match(lib, /set_sensors,\s+sensors_state,\s+sensors_start,\s+sensors_install\s+\]\)/, "registered as commands");
  assert.match(lib, /\.map_err\(\|e\| e\.code\(\)\.to_string\(\)\)/, "failures come back as short codes");
});


test("the port: only a real port is kept", () => {
  assert.equal(s.LHM_DEFAULT_PORT, 8085);
  for (const ok of [1, 80, 8085, 65535]) assert.equal(s.cleanPort(ok), ok);
  for (const bad of [0, -1, 65536, 8085.5, "8085", null, undefined, NaN, Infinity, {}, [8085]]) {
    assert.equal(s.cleanPort(bad), 8085, JSON.stringify(bad));
  }
  assert.equal(s.parsePort("8085"), 8085);
  assert.equal(s.parsePort(" 9000 "), 9000);
  assert.equal(s.parsePort("65535"), 65535);
  for (const bad of ["", " ", "0", "65536", "123456", "80a", "-80", "8085.0", "1e3", "0x50", "localhost:8085", "8 085"]) {
    assert.equal(s.parsePort(bad), null, JSON.stringify(bad));
  }
});

test("the CPU reading says which running tool it comes from", () => {
  assert.equal(s.toolSourceKey("lhm"), "srcLhm");
  assert.equal(s.toolSourceKey("afterburner"), "srcAfterburner");
  assert.equal(s.toolSourceKey("hwinfo"), "srcHwinfo");
  for (const own of ["acpi", "meter", "", undefined, "something new"]) assert.equal(s.toolSourceKey(own), undefined);
  const cpu = read("src/lib/tiles/CpuTile.svelte");
  assert.match(cpu, /toolSourceKey\(src\)/, "the CPU tile's tooltip names LibreHardwareMonitor too");
});

// ---- texts

const NEW_KEYS = [
  "sensors", "fans", "hotSpot", "sensorsHottest", "sensorsEmpty", "srcLhm", "fanStopped",
  "lhmMissing", "lhmMissingTip", "lhm", "lhmHint", "lhmPort",
  "lhmInstallTitle", "lhmInstallText", "lhmInstallNote", "lhmInstallYes", "lhmStartTitle", "lhmStartText", "lhmStartYes",
  "lhmCancel", "lhmInstalling", "lhmStarting", "lhmCancelled",
  "lhmErrNetwork", "lhmErrChecksum", "lhmErrExists", "lhmErrDeclined", "lhmErrLaunch", "lhmErrFailed",
];

test("every new text exists in Turkish and in English", () => {
  for (const k of NEW_KEYS) {
    assert.ok(typeof dict.en[k] === "string" && dict.en[k].trim() !== "", `en.${k}`);
    assert.ok(typeof dict.tr[k] === "string" && dict.tr[k].trim() !== "", `tr.${k}`);
    assert.notEqual(dict.en[k], dict.tr[k], `${k} is translated`);
  }
  // every text the page and the tile ask for by an "lhm..." key is one of them (none forgotten here)
  const used = new Set();
  for (const file of ["src/routes/+page.svelte", "src/lib/tiles/SensorsTile.svelte", "src/lib/sensors.ts"]) {
    for (const [, key] of read(file).matchAll(/"(lhm[A-Z][A-Za-z]*|lhm|fanStopped|sensors[A-Z][A-Za-z]*)"/g)) used.add(key);
  }
  for (const key of used) assert.ok(NEW_KEYS.includes(key), `${key} is used but not listed`);
  for (const key of NEW_KEYS.filter((k) => k.startsWith("lhm"))) assert.ok(used.has(key), `${key} is listed but not used`);
  assert.equal(dict.tr.sensors, "Sıcaklık");
  assert.equal(dict.tr.lhmMissing, "LibreHardwareMonitor çalışmıyor");
  assert.equal(dict.en.lhmMissing, "LibreHardwareMonitor isn't running");
  // the tooltip of that line names the port in use, in both languages
  assert.ok(dict.en.lhmMissingTip.includes("{n}") && dict.tr.lhmMissingTip.includes("{n}"));
  // where the CPU temperature can come from on a PC whose Windows gives none
  assert.match(dict.en.capCpuTemp, /LibreHardwareMonitor/);
  assert.match(dict.tr.capCpuTemp, /LibreHardwareMonitor/);
});

test("the labels are Title Case in both languages", () => {
  const small = new Set(["and", "ve"]);
  for (const k of ["sensors", "fans", "sensorsHottest", "lhm", "lhmPort", "lhmInstallYes", "lhmStartYes", "lhmCancel"]) {
    for (const [lang, locale] of [["en", "en-US"], ["tr", "tr-TR"]]) {
      for (const w of dict[lang][k].split(/\s+/)) {
        if (small.has(w)) continue;
        assert.equal(w[0], w[0].toLocaleUpperCase(locale), `${lang}.${k} "${dict[lang][k]}": "${w}"`);
      }
    }
  }
});

test("everything the tile and its Customize panel name has a text", () => {
  const def = DETAIL.sensors;
  assert.deepEqual(def.rows.map(([id]) => id), ["cpu", "gpu", "board", "drives", "fans"]);
  assert.deepEqual(def.badges.map(([id]) => id), ["hottest", "none"]);
  assert.equal(def.charts, undefined, "no chart of its own: the CPU and GPU tiles draw the temperatures");
  for (const [, key] of [...def.rows, ...def.badges]) assert.ok(key in dict.en && key in dict.tr, key);
  const tile = read("src/lib/tiles/SensorsTile.svelte");
  for (const [, key] of tile.matchAll(/tr\("([A-Za-z]+)"\)/g)) assert.ok(key in dict.en && key in dict.tr, key);
  for (const [id] of def.rows) assert.match(tile, new RegExp(`show\\("${id}"\\)`), `the "${id}" row can be hidden`);
});

// ---- wiring

test("the tile is a module like the others", () => {
  const settings = read("src/lib/settings.svelte.ts");
  assert.match(settings, /\| "sensors"/, "a tile id");
  assert.match(settings, /"gpu",\s+"npu",\s+"sensors",\s+"network",/, "after the GPU (and NPU) tiles in the default order");
  assert.match(settings, /HIDDEN_BY_DEFAULT: TileId\[\] = \["wifi", "ping", "sensors"\];/, "hidden until the user wants it: the popup looks as before");
  assert.match(settings, /reveal\(id: TileId\) \{[^}]*visible: true/, "switching the feature on shows it");
  const page = read("src/routes/+page.svelte");
  assert.match(page, /import SensorsTile from "#lib\/tiles\/SensorsTile\.svelte";/);
  assert.match(page, /\{:else if id === "sensors"\}\s+<SensorsTile m=\{mm\} adv=\{advMode\} span=\{1\} \/>/);
  assert.match(page, /sensors: "sensors",/, "its name in Settings > Modules");
  assert.match(page, /sensors: \[\d+, \d+\],/, "its estimated height for the first layout");
  assert.match(page, /gpu: on\("gpu"\) \|\| on\("sensors"\),/, "the card's own sensors are read while this tile shows them");
  assert.match(read("src/lib/Icon.svelte"), /\n\s+sensors: '</, "Settings > Modules draws the icon named like the tile");
  const tile = read("src/lib/tiles/SensorsTile.svelte");
  assert.match(tile, /icon="sensors"/);
  assert.doesNotMatch(tile, /<(button|span|div|p|b)[^>]*\stitle=/, "tooltips go through use:tip, never title=");
  assert.match(tile, /\{#if v\.missing\}\s+<p class="sub note" use:tip=\{tr\("lhmMissingTip"\)\.replace\("\{n\}", String\(settings\.lhmPort\)\)\}>\{tr\("lhmMissing"\)\}<\/p>/);
  assert.match(tile, /\{:else if v\.empty && m\.sensors\?\.status !== "waiting"\}/, "no 'nothing to read' flash before the first answer");
});

test("the setting is stored, OFF by default, and decides whether the backend asks at all", () => {
  const settings = read("src/lib/settings.svelte.ts");
  assert.match(settings, /lhm: false,\s+lhmPort: LHM_DEFAULT_PORT,/, "defaults: off");
  assert.match(settings, /\n  lhm = \$state\(false\);/, "off before the stored settings are read, too");
  assert.match(settings, /lhm: raw\.lhm === true,\s+lhmPort: cleanPort\(raw\.lhmPort\),/, "read back: off unless switched on, a sane port");
  assert.match(settings, /this\.lhm = s\.lhm;\s+this\.lhmPort = s\.lhmPort;/, "loaded");
  assert.match(settings, /lhm: this\.lhm,\s+lhmPort: this\.lhmPort,/, "saved");
  const page = read("src/routes/+page.svelte");
  assert.match(page, /invoke\("set_sensors", \{ enabled: settings\.lhm, port: settings\.lhmPort \}\)\.catch\(\(\) => \{\}\);/);
  assert.match(page, /aria-checked=\{settings\.lhm\}\s+aria-label=\{tr\("lhm"\)\}\s+disabled=\{lhmBusy\}\s+onclick=\{toggleLhm\}/);
  assert.match(page, /\{#if settings\.lhm\}\s+<div class="row choice">\s+<span class="sub">\{tr\("lhmPort"\)\}<\/span>/, "the port only while it is on");
  assert.match(page, /const port = parsePort\(box\.value\);\s+if \(port == null\) \{\s+box\.value = String\(settings\.lhmPort\);/);

  const lib = read("src-tauri/src/lib.rs");
  assert.match(lib, /fn set_sensors\(enabled: bool, port: u32\) \{\s+lhm::configure\(enabled, sensor_port\(port\)\);/);
  assert.match(lib, /set_hud_size,\s+set_sensors,/, "registered as a command");
  assert.match(read("src-tauri/src/lhm.rs"), /static CONFIG: Mutex<\(bool, u16\)> = Mutex::new\(\(false, DEFAULT_PORT\)\);/, "off in the backend until the UI says otherwise");
  assert.match(lib, /lhm::set_foreground\(visible\);/);
  const lhm = read("src-tauri/src/lhm.rs");
  assert.match(lhm, /format!\("http:\/\/127\.0\.0\.1:\{port\}\/data\.json"\)/, "this PC only: the host is not a setting");
  for (const [, host] of lhm.matchAll(/http:\/\/([^\/:"]+)/g)) {
    assert.ok(host === "127.0.0.1" || host === "example.invalid", `no other host than this PC: ${host}`);
  }
  assert.match(lhm, /pub const DEFAULT_PORT: u16 = 8085;/);
  assert.doesNotMatch(lhm, /eprintln|println!\((?!"\{s:#\?\}"\))/, "it reports nothing and logs nothing");
  // the only thread is started by the setting, and it is never asked from the sampler's tick
  assert.equal([...lhm.matchAll(/\.spawn\(move \|\| run\(generation\)\)/g)].length, 1);
  const metrics = read("src-tauri/src/metrics.rs");
  assert.match(metrics, /pub sensors: crate::lhm::Report,/, "serialized as `sensors`");
  assert.match(metrics, /c\.sensors = crate::lhm::report\(\);/, "a copy of the last answer, not a network call");
  assert.doesNotMatch(metrics, /lhm::(fetch|configure|parse)\(/);
  assert.match(read("src/lib/metrics.svelte.ts"), /sensors\?: SensorReport;/);
});
