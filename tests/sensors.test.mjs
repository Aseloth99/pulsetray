import test from "node:test";
import assert from "node:assert/strict";
import { existsSync } from "node:fs";
import { fileURLToPath } from "node:url";
import { lib, read } from "./load.mjs";

const s = await lib("sensors");
const order = await lib("tileorder");
const { dict } = await lib("i18n");
const { DETAIL, cleanDetails } = await lib("tiledetail");

const report = (status, install = "none", board = null) => ({ status, install, board });

// ---- switching it on

test("switching it on: read at once when something is there, otherwise ask first", () => {
  assert.equal(s.setupStep("reachable"), "enable", "an LHM that answers: just read it");
  assert.equal(s.setupStep("service"), "enable", "PulseTray's invisible one: it starts with Windows by itself");
  assert.equal(s.setupStep("legacy"), "enable", "the old visible one: read it (Settings offers the switch)");
  assert.equal(s.setupStep("missing"), "install", "nothing: offer to download and set it up");
  for (const odd of [undefined, null, "", "installed", "Reachable", "ok", 1, {}, ["missing"]]) {
    assert.equal(s.setupStep(odd), "fail", JSON.stringify(odd));
  }
});

test("every way a set-up or removal can fail has one message", () => {
  const codes = {
    network: "lhmErrNetwork",
    checksum: "lhmErrChecksum",
    exists: "lhmErrExists",
    declined: "lhmErrDeclined",
    driver: "lhmErrDriver",
    unsupported: "lhmErrUnsupported",
  };
  for (const [code, key] of Object.entries(codes)) assert.equal(s.setupErrorKey(code), key);
  // everything else (unpacking, the disk, a second click, something unforeseen) is the general one
  for (const other of ["package", "write", "busy", "failed", "launch", "", "task 12 panicked", undefined, null, 5, new Error("x")]) {
    assert.equal(s.setupErrorKey(other), "lhmErrFailed", String(other));
  }
  // the backend's codes (lhmsetup.rs) are exactly the ones known here
  const rust = read("src-tauri/src/lhmsetup.rs");
  const sent = [...rust.matchAll(/SetupErr::\w+(?:\(_\))? => "(\w+)",/g)].map((m) => m[1]);
  assert.deepEqual(sent, ["busy", "unsupported", "network", "checksum", "exists", "package", "write", "declined", "driver", "failed"]);
  for (const key of new Set(sent.map(s.setupErrorKey))) assert.ok(key in dict.en && key in dict.tr, key);
});

// ---- what Settings says while it is on

test("the status line says what sensor support is doing and offers the one button that helps", () => {
  const line = (r) => {
    const l = s.statusLine(r);
    return l && [l.key, l.action, l.bad];
  };
  assert.equal(line(null), null);
  assert.equal(line(undefined), null);
  assert.equal(line(report("off", "service")), null, "off: nothing to say");
  assert.deepEqual(line(report("waiting", "service")), ["lhmWaiting", null, false]);
  assert.deepEqual(line(report("ok", "service")), ["lhmRunning", null, false]);
  assert.deepEqual(line(report("ok", "none")), ["lhmReadingOther", null, false], "the user's own LHM: read, never changed");
  assert.deepEqual(line(report("unavailable", "service")), ["lhmNotAnswering", "repair", true]);
  assert.deepEqual(line(report("unavailable", "none")), ["lhmNotFound", "install", true]);
  assert.deepEqual(line(report("denied", "service")), ["lhmDenied", "repair", true], "PulseTray's own refuses its password: set it up again");
  assert.deepEqual(line(report("denied", "none")), ["lhmDeniedOther", null, true], "somebody else's password: nothing PulseTray may change");
  // the old visible set-up (the friend's PC): the switch, whether it answers right now or not
  for (const status of ["ok", "unavailable", "waiting", "denied"]) {
    assert.deepEqual(line(report(status, "legacy")), ["lhmLegacy", "migrate", false], status);
  }
  // an older backend without `install`
  assert.deepEqual(line({ status: "ok" }), ["lhmReadingOther", null, false]);
  // a Ryzen 9000 whose set-up predates the SMU helper: the update, only for PulseTray's own and while it runs
  assert.deepEqual(line({ ...report("ok", "service"), smu: "missing" }), ["lhmUpdateLimits", "update", false]);
  for (const smu of ["ok", "na", "stale", "unknown", "", undefined]) {
    assert.deepEqual(line({ ...report("ok", "service"), smu }), ["lhmRunning", null, false], String(smu));
  }
  assert.deepEqual(line({ ...report("ok", "none"), smu: "missing" }), ["lhmReadingOther", null, false], "somebody else's LHM: never set up");
  assert.deepEqual(line({ ...report("unavailable", "service"), smu: "missing" }), ["lhmNotAnswering", "repair", true], "repair first");
  // a helper that reads nothing: why, with the update until this PulseTray version tried it
  for (const [why, key] of [["module", "lhmSmuModule"], ["pawnio", "lhmSmuPawnio"], ["refused", "lhmSmuRefused"], ["cpu", "lhmSmuCpu"], ["start", "lhmSmuStart"], ["newer", "lhmSmuStart"]]) {
    assert.deepEqual(line({ ...report("ok", "service"), smu: "failed", smuWhy: why }), [key, "update", false], why);
    assert.deepEqual(line({ ...report("ok", "service"), smu: "failed", smuWhy: why, smuTried: true }), [key, null, false], `${why}: tried`);
    assert.ok(key in dict.en && key in dict.tr, key);
  }
  assert.deepEqual(line({ ...report("ok", "none"), smu: "failed", smuWhy: "refused" }), ["lhmReadingOther", null, false]);
  // the update is the same set-up again (sensors_install), with its own question
  const page = read("src/routes/+page.svelte");
  assert.match(page, /update: "lhmUpdateTitle"/);
  assert.match(page, /update: "lhmUpdateText"/);
  assert.match(page, /\{@const act = \{ install: "lhmInstallBtn", migrate: "lhmMigrate", repair: "lhmRepair", update: "lhmUpdate" \} as const\}/);
  assert.match(page, /await invoke\("sensors_install", \{ port: settings\.lhmPort \}\);/, "every question but removal sets it up");
  assert.match(read("src-tauri/src/lhm.rs"), /pub smu: &'static str,/);
  for (const st of ["lhmWaiting", "lhmRunning", "lhmReadingOther", "lhmNotAnswering", "lhmNotFound", "lhmDenied", "lhmDeniedOther", "lhmLegacy"]) {
    assert.ok(dict.en[st] && dict.tr[st], st);
  }
});

// ---- the offers in the tiles

const offer = (o) =>
  s.offerKind({
    tile: "cpu",
    missing: {},
    shown: () => true,
    lhmOn: false,
    report: report("off"),
    hidden: { install: false, migrate: false },
    ...o,
  });

test("a tile offers sensor support only where one of its values cannot be read", () => {
  assert.equal(offer({}), null, "everything readable without it: no offer");
  assert.equal(offer({ missing: { "cpu.temp": "capCpuTemp" } }), "install");
  assert.equal(offer({ missing: { "cpu.power": "capCpuPower" } }), "install", "AMD: the CPU power too");
  assert.equal(offer({ missing: { "cpu.cache": "capNotReported", "memory.type": "capNotReported" } }), null, "not for what it cannot give");
  assert.equal(offer({ missing: { "gpu.temp": "capGpuSensor" } }), null, "the CPU tile does not speak for the GPU");
  assert.equal(offer({ tile: "gpu", missing: { "gpu.temp": "capGpuSensor" } }), "install");
  for (const opt of ["power", "fan", "coreClock", "memClock"]) {
    assert.equal(offer({ tile: "gpu", missing: { [`gpu.${opt}`]: "capGpuSensor" } }), "install", opt);
  }
  assert.equal(offer({ tile: "disk", missing: { "disk.temp": "capDriveTemp" } }), "install");
  assert.equal(offer({ tile: "disk", missing: { "disk.health": "capDriveHealth" } }), null);
  // a value the user hides is not missed
  assert.equal(offer({ missing: { "cpu.temp": "capCpuTemp" }, shown: (o) => o !== "temp" }), null);
  assert.equal(offer({ missing: { "cpu.temp": "capCpuTemp", "cpu.power": "capCpuPower" }, shown: (o) => o === "power" }), "install");
  // "Don't Show Again" is for good, and the feature switched on needs no offer
  assert.equal(offer({ missing: { "cpu.temp": "capCpuTemp" }, hidden: { install: true, migrate: false } }), null);
  for (const status of ["ok", "waiting", "unavailable", "denied"]) {
    assert.equal(offer({ missing: { "cpu.temp": "capCpuTemp" }, lhmOn: true, report: report(status, "service") }), null, status);
  }
});

test("the old visible set-up is offered the switch to invisible mode in one place, until dismissed", () => {
  const legacy = { lhmOn: true, report: report("ok", "legacy") };
  assert.equal(offer(legacy), "migrate");
  assert.equal(offer({ ...legacy, report: report("unavailable", "legacy") }), "migrate");
  assert.equal(offer({ ...legacy, tile: "gpu" }), null, "the CPU tile only");
  assert.equal(offer({ ...legacy, tile: "disk", missing: { "disk.temp": "capDriveTemp" } }), null);
  assert.equal(offer({ ...legacy, hidden: { install: false, migrate: true } }), null);
  assert.equal(offer({ ...legacy, report: report("ok", "service") }), null, "switched over: nothing left to offer");
  assert.equal(offer({ lhmOn: false, report: report("off", "legacy") }), null, "off: no switch offered");
});

test("a laptop whose graphics card can't sleep: the update comes first, in Settings and in the GPU tile", () => {
  const awake = { ...report("ok", "service"), gpuAwake: true };
  assert.deepEqual(s.statusLine({ ...awake, smu: "missing" }), { key: "lhmGpuAwake", action: "update", bad: true });
  assert.equal(s.statusLine(report("ok", "service")).key, "lhmRunning");
  assert.equal(offer({ tile: "gpu", lhmOn: true, report: awake }), "update");
  assert.equal(offer({ tile: "cpu", lhmOn: true, report: awake }), null, "one place is enough");
  assert.equal(offer({ tile: "gpu", lhmOn: true, report: awake, hidden: { install: false, migrate: false, awake: true } }), null);
  assert.equal(offer({ tile: "gpu", lhmOn: true, report: report("ok", "service") }), null);
  const settings = read("src/lib/settings.svelte.ts");
  assert.match(settings, /sensorAwakeHidden: raw\.sensorAwakeHidden === true,/);
  assert.match(settings, /sensorAwakeHidden: this\.sensorAwakeHidden,/);
});

test("the motherboard's name: Windows' own first, sensor support's only where Windows has none", () => {
  assert.equal(s.boardName("ASUS PRIME B450M-A", report("ok", "service", "Other")), "ASUS PRIME B450M-A");
  assert.equal(s.boardName("", report("ok", "service", "MSI B650 GAMING PLUS WIFI (MS-7E26)")), "MSI B650 GAMING PLUS WIFI (MS-7E26)");
  assert.equal(s.boardName(null, report("unavailable", "service", "Stale")), "", "only while it answers");
  assert.equal(s.boardName(undefined, undefined), "");
  const caps = read("src/lib/caps.svelte.ts");
  assert.match(caps, /if \(!boardName\(hw\.board, m\.sensors\)\) next\["system\.board"\] = "capNotReported";/);
  assert.match(read("src/lib/tiles/SystemTile.svelte"), /const board = \$derived\(boardName\(hw\?\.board, m\.sensors\)\);/);
});

test("the offer only leads to the question in Settings; it downloads and starts nothing itself", () => {
  const comp = read("src/lib/SensorOffer.svelte");
  assert.doesNotMatch(comp, /invoke\(/, "no backend call from a tile");
  assert.match(comp, /onclick=\{\(\) => sensorRequest\.open\(kind\)\}/);
  assert.match(comp, /settings\.sensorOfferHidden = true;/);
  assert.match(comp, /settings\.sensorMigrateHidden = true;/);
  assert.match(comp, /settings\.save\(\);/);
  assert.match(comp, /<div class="offer" data-nocopy>/, "not copied with the tile's values");
  assert.match(comp, /aria-label=\{tr\("lhmOfferHide"\)\}/);
  assert.doesNotMatch(comp, /<(button|span|div|p|b)[^>]*\stitle=/, "tooltips go through use:tip, never title=");
  for (const [tile, file] of [["cpu", "CpuTile"], ["gpu", "GpuTile"], ["disk", "DiskTile"]]) {
    const src = read(`src/lib/tiles/${file}.svelte`);
    assert.match(src, /import SensorOffer from "\.\.\/SensorOffer\.svelte";/, file);
    assert.match(src, new RegExp(`offerKind\\(\\{\\s+tile: "${tile}",`), file);
    assert.match(src, /lhmOn: settings\.lhm,\s+report: m\.sensors,\s+hidden: \{ install: settings\.sensorOfferHidden, migrate: settings\.sensorMigrateHidden(, awake: settings\.sensorAwakeHidden)? \},/, file);
    assert.match(src, /\{#if offer\}<SensorOffer kind=\{offer\} \/>\{\/if\}/, file);
    assert.match(src, /const offer = \$derived\(\s+adv\s+\?/, `${file}: the advanced view only`);
  }
  const page = read("src/routes/+page.svelte");
  assert.match(page, /const n = sensorRequest\.n;\s+if \(n === seenRequest\) return;\s+seenRequest = n;\s+untrack\(\(\) => openSensorAsk\(sensorRequest\.kind\)\);/);
  // Sensor Support is a row of Settings > General: that page opens, scrolled to the row
  assert.match(page, /settingsPage = "general";\s+view = "settings";\s+await tick\(\);\s+sensorsEl\?\.scrollIntoView/);
  assert.match(page, /<SettingRow bind:el=\{sensorsEl\} icon="sensors" title=\{tr\("lhm"\)\}/);
});

// ---- the question

test("the question before downloading says plainly what happens, in both languages", () => {
  const en = `${dict.en.lhmInstallText} ${dict.en.lhmInstallNote}`;
  const tr = `${dict.tr.lhmInstallText} ${dict.tr.lhmInstallNote}`;
  const must = [
    [/third-party/, /üçüncü taraf/i],
    [/open-source/, /açık kaynaklı/],
    [/official GitHub release/, /resmî GitHub sürümünden/],
    [/administrator permission once/, /bir kez yönetici izni/],
    [/no window or tray icon/, /pencere ya da simge göstermeden/],
    [/only while PulseTray is open, without asking again/, /yalnızca PulseTray açıkken çalışır; yeniden sormaz/],
    [/not code-signed/, /kod imzalı değildir/],
    [/PawnIO driver/, /PawnIO sürücüsü/],
    [/port \{n\}/, /\{n\} numaralı port/],
    [/password only PulseTray knows/, /yalnızca PulseTray'in bildiği bir parola/],
    [/offers to remove all of it/, /hepsini kaldırmayı önerir/],
  ];
  for (const [e, t] of must) {
    assert.match(en, e);
    assert.match(tr, t);
  }
  // the offer in the tiles says the same three things in one line
  for (const [lang, re] of [["en", /downloads LibreHardwareMonitor, asks for administrator permission once and runs invisibly/], ["tr", /LibreHardwareMonitor'u indirir, bir kez yönetici izni ister ve görünmeden çalışır/]]) {
    assert.match(dict[lang].lhmOfferText, re, lang);
  }
  assert.deepEqual([dict.en.lhmInstallBtn, dict.tr.lhmInstallBtn], ["Install Sensor Support", "Sensör Desteğini Kur"]);
  assert.deepEqual([dict.en.lhm, dict.tr.lhm], ["Sensor Support", "Sensör Desteği"]);
  assert.deepEqual([dict.en.lhmMigrate, dict.tr.lhmMigrate], ["Switch to Invisible Mode", "Görünmez Moda Geç"]);
  // LibreHardwareMonitor 0.9.6 listens on every address of the PC: nothing may promise "this computer only", and the
  // firewall is no part of it any more
  for (const [k, v] of [...Object.entries(dict.en), ...Object.entries(dict.tr)]) {
    if (!/^lhm/.test(k)) continue;
    assert.doesNotMatch(v, /only (on )?this (PC|computer)|this (PC|computer) only|yalnızca bu bilgisayar|sadece bu bilgisayar|Firewall|Güvenlik Duvarı/i, k);
  }
  // the migration and the removal say what goes
  assert.match(dict.en.lhmMigrateText, /old copy is closed and the folder PulseTray made for it is deleted/);
  assert.match(dict.tr.lhmMigrateText, /Eski kopya kapatılır ve PulseTray'in onun için oluşturduğu klasör silinir/);
  assert.match(dict.en.lhmRemoveText, /background task, the program folder, and the PawnIO driver if PulseTray installed it/);
  assert.match(dict.tr.lhmRemoveText, /arka plan görevi, program klasörü ve PulseTray kurduysa PawnIO sürücüsü/);
});

test("nothing is downloaded, installed or removed without a yes", () => {
  const page = read("src/routes/+page.svelte");
  const flow = page.slice(page.indexOf("async function toggleLhm()"), page.indexOf("// A tile's offer (SensorOffer.svelte)"));
  const toggle = flow.slice(0, flow.indexOf("async function confirmLhm()"));
  assert.doesNotMatch(toggle, /sensors_install|sensors_remove/, "the switch itself never installs or removes anything");
  assert.match(toggle, /const step = setupStep\(await sensorSetup\(\)\);\s+if \(step === "enable"\) setLhm\(true\);\s+else if \(step === "fail"\) lhmMsg = \{ text: tr\("lhmErrFailed"\), bad: true \};\s+else lhmAsk = step;/);
  // switching off: off at once, and the removal is only asked about where PulseTray installed something
  assert.match(toggle, /setLhm\(false\);\s+const found = await sensorSetup\(\);\s+lhmAsk = found === "service" \|\| found === "legacy" \? "remove" : null;/);
  // the switch while the set-up question is open is its "Cancel"; switched back on after "Remove?" it simply keeps it
  assert.match(toggle, /if \(lhmAsk && lhmAsk !== "remove"\) return cancelLhm\(\);\s+lhmAsk = null;/);
  const confirm = flow.slice(flow.indexOf("async function confirmLhm()"));
  assert.match(confirm, /if \(ask === "remove"\) \{\s+await invoke\("sensors_remove"\);/);
  assert.match(confirm, /await invoke\("sensors_install", \{ port: settings\.lhmPort \}\);\s+setLhm\(true\);/, "only a success switches it on");
  assert.match(confirm, /\} catch \(e\) \{\s+lhmMsg = \{ text: tr\(setupErrorKey\(e\)\), bad: true \};\s+\} finally \{\s+lhmAsk = null;\s+lhmBusy = false;/);
  assert.match(flow, /lhmMsg = ask === "remove" \? null : \{ text: tr\("lhmCancelled"\), bad: false \};/, "Cancel says so; Keep needs no word");
  assert.equal([...page.matchAll(/settings\.lhm = /g)].length, 1, "the setting is written in one place");
  // the question is the app's own (drawn in the page), with both buttons, never a Windows message box
  assert.match(page, /<div class="ask" role="alertdialog"/);
  assert.match(page, /onclick=\{cancelLhm\}>\{tr\(remove \? "lhmKeep" : "lhmCancel"\)\}<\/button>/);
  assert.match(page, /onclick=\{confirmLhm\}>\{tr\(yes\[lhmAsk\]\)\}<\/button>/);
  assert.match(page, /tr\("lhmInstallNote"\)\.replace\("\{n\}", String\(settings\.lhmPort\)\)/);
  assert.doesNotMatch(page, /\b(confirm|alert)\(/, "no browser dialogs");
  for (const file of ["src-tauri/src/lhmsetup.rs", "src-tauri/src/lhm.rs"]) assert.doesNotMatch(read(file), /MessageBox/, file);
});

// ---- the backend's side of it (the details are tested in Rust)

test("the elevated step is one fixed script, checked before it runs, and the download is pinned", () => {
  const rust = read("src-tauri/src/lhmsetup.rs");
  assert.match(rust, /lpVerb: w!\("runas"\)/, "Windows asks for administrator permission");
  assert.match(rust, /download\(RELEASE_URL, &zip_path, RELEASE_SIZE\)\.and_then\(\|\(\)\| verify\(&zip_path, RELEASE_SHA256\)\);/, "checked before the prompt");
  assert.match(rust, /releases\/download\/v0\.9\.6\/LibreHardwareMonitor\.zip";/);
  assert.match(rust, /RELEASE_SHA256: &str = "086d9f1b5a99e643edc2cfaaac16051685b551e4c5ac0b32a57c58c0e529c001";/);
  assert.match(rust, /RELEASE_SIZE: u64 = 6_632_626;/);
  assert.match(rust, /\.https_only\(true\)/);
  assert.match(rust, /if \(\$hash -ne \$sha\) \{ Fail 11 \}/, "checked again where only administrators can write");
  assert.match(rust, /if \(\$h -ne '\{hash\}'\) \{\{ exit 90 \}\}/, "the script file is checked before it runs");
  assert.match(rust, /<UserId>S-1-5-18<\/UserId>/, "runs as SYSTEM: no window, no tray icon, no prompt at the next start");
  assert.match(rust, /<BootTrigger>/);
  assert.match(rust, /\$pf = \[Environment\]::GetFolderPath\('ProgramFiles'\)/);
  assert.match(rust, /'\*S-1-5-18:\(OI\)\(CI\)F', '\*S-1-5-32-544:\(OI\)\(CI\)F'/, "SYSTEM and administrators only");
  assert.match(rust, /add\("authenticationEnabled", "true"\)/, "its sensor page wants a password");
  assert.doesNotMatch(rust, /add\("listenerIp"/, "no address is written into its settings");
  const code = rust.slice(0, rust.indexOf("#[cfg(test)]"));
  assert.doesNotMatch(code.toLowerCase(), /netsh|set-netfirewall|new-netfirewall/, "the firewall is never touched");
  assert.match(rust, /CryptProtectData/, "the password is kept encrypted for this user");
  const lib = read("src-tauri/src/lib.rs");
  assert.match(lib, /set_sensors,\s+sensors_state,\s+sensors_install,\s+sensors_remove\s+\]\)/, "registered as commands");
  assert.doesNotMatch(lib, /sensors_start/);
  assert.match(lib, /\.map_err\(\|e\| e\.code\(\)\.to_string\(\)\)/, "failures come back as short codes");
  assert.match(lib, /lhmsetup::init\(data_dir\.clone\(\)\);/);
  assert.match(lib, /metrics::fill_drive_temps\(&mut m\.disk_health, &drives, &m\.sensors\.sensors\.drives\);/);
});

test("the readings fill gaps in the existing values, Windows' own first", () => {
  const metrics = read("src-tauri/src/metrics.rs");
  assert.match(metrics, /\(c\.cpu_temp, c\.cpu_temp_src\) = pick_cpu_temp\(ext\.temp, c\.sensors\.sensors\.cpu_temp_c, win_temp\);/);
  assert.match(metrics, /\(c\.cpu_power, c\.cpu_power_src\) = pick_cpu_power\(ext\.power, win_power, c\.sensors\.sensors\.cpu_power_w\);/);
  for (const f of ["temp_c", "power_w", "core_mhz", "mem_mhz"]) {
    assert.match(metrics, new RegExp(`s\\.${f} = s\\.${f}\\.or\\(r\\.${f}\\);`), f);
  }
  assert.match(metrics, /pub sensors: crate::lhm::Report,/, "serialized as `sensors`");
  assert.match(metrics, /c\.sensors = crate::lhm::report\(\);/, "a copy of the last answer, not a network call");
  assert.doesNotMatch(metrics, /lhm::(fetch|configure|parse)\(/);
  assert.match(read("src/lib/metrics.svelte.ts"), /sensors\?: SensorReport;/);
});

// ---- the port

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

test("a reading says which tool it comes from", () => {
  assert.equal(s.toolSourceKey("lhm"), "srcLhm");
  assert.equal(s.toolSourceKey("afterburner"), "srcAfterburner");
  assert.equal(s.toolSourceKey("hwinfo"), "srcHwinfo");
  for (const own of ["acpi", "meter", "", undefined, "something new"]) assert.equal(s.toolSourceKey(own), undefined);
  assert.match(read("src/lib/tiles/CpuTile.svelte"), /toolSourceKey\(src\)/, "the CPU tile's tooltip names LibreHardwareMonitor too");
  assert.match(dict.en.srcLhm, /LibreHardwareMonitor/);
  assert.match(dict.tr.srcLhm, /LibreHardwareMonitor/);
});

// ---- texts

const KEYS = [
  "srcLhm", "lhm", "lhmHint", "lhmPort", "lhmInstallBtn", "lhmOfferText", "lhmOfferHide", "lhmMigrateOfferText",
  "lhmInstallTitle", "lhmInstallText", "lhmInstallNote", "lhmInstallYes", "lhmMigrate", "lhmMigrateTitle", "lhmMigrateText",
  "lhmRepair", "lhmRepairTitle", "lhmRepairText", "lhmUpdate", "lhmUpdateTitle", "lhmUpdateText", "lhmUpdateBtn", "lhmGpuAwake", "lhmAwakeText", "lhmAwakeOfferText", "lhmUpdateLimits", "lhmSmuModule", "lhmSmuPawnio", "lhmSmuRefused", "lhmSmuCpu", "lhmSmuStart",
  "lhmCancel", "lhmInstalling", "lhmCancelled", "lhmWaiting",
  "lhmRunning", "lhmReadingOther", "lhmLegacy", "lhmDenied", "lhmDeniedOther", "lhmNotAnswering", "lhmNotFound",
  "lhmRemoveTitle", "lhmRemoveText", "lhmRemoveYes", "lhmKeep", "lhmRemoving", "lhmRemoved",
  "lhmErrNetwork", "lhmErrChecksum", "lhmErrExists", "lhmErrDeclined", "lhmErrDriver", "lhmErrUnsupported", "lhmErrFailed",
  "lhmDesc",
];

test("every text exists in Turkish and in English, and none is left over from the Temperatures tile", () => {
  for (const k of KEYS) {
    assert.ok(typeof dict.en[k] === "string" && dict.en[k].trim() !== "", `en.${k}`);
    assert.ok(typeof dict.tr[k] === "string" && dict.tr[k].trim() !== "", `tr.${k}`);
    assert.notEqual(dict.en[k], dict.tr[k], `${k} is translated`);
  }
  // every "lhm..." text the page, the offer and sensors.ts ask for is one of them, and each of them is used
  const used = new Set();
  for (const file of ["src/routes/+page.svelte", "src/lib/SensorOffer.svelte", "src/lib/sensors.ts"]) {
    for (const [, key] of read(file).matchAll(/"(lhm[A-Z][A-Za-z]*|lhm)"/g)) used.add(key);
  }
  for (const key of used) assert.ok(KEYS.includes(key), `${key} is used but not listed`);
  for (const key of KEYS.filter((k) => k.startsWith("lhm"))) assert.ok(used.has(key), `${key} is listed but not used`);
  for (const gone of ["sensors", "fans", "hotSpot", "sensorsHottest", "sensorsEmpty", "fanStopped", "lhmMissing", "lhmMissingTip", "lhmStartTitle", "lhmStartText", "lhmStartYes", "lhmStarting", "lhmErrLaunch"]) {
    assert.ok(!(gone in dict.en) && !(gone in dict.tr), gone);
  }
  // where a missing value can come from: sensor support, named the way Settings names it
  for (const k of ["capCpuTemp", "capCpuPower", "capGpuSensor", "capDriveTemp"]) {
    assert.ok(dict.en[k].includes(`${dict.en.lhm} (${dict.en.settings} > ${dict.en.general})`), `en.${k}`);
    assert.ok(dict.tr[k].includes(`${dict.tr.lhm} (${dict.tr.settings} > ${dict.tr.general})`), `tr.${k}`);
  }
  // no other program is named than the sensor sources
  for (const [k, v] of [...Object.entries(dict.en), ...Object.entries(dict.tr)]) {
    if (!/^lhm|^src|^cap(CpuTemp|CpuPower|GpuSensor|DriveTemp)$/.test(k)) continue;
    const named = v.replace(/LibreHardwareMonitor|MSI Afterburner|HWiNFO|PulseTray|PawnIO|GitHub|Windows/g, "");
    assert.doesNotMatch(named, /\b[A-Z][a-z]+[A-Z]\w*/, `${k}: ${v}`);
  }
});

test("the labels are Title Case in both languages", () => {
  const small = new Set(["and", "to", "ve"]);
  const labels = ["lhm", "lhmPort", "lhmInstallBtn", "lhmInstallYes", "lhmMigrate", "lhmRepair", "lhmRemoveYes", "lhmKeep", "lhmCancel", "lhmOfferHide"];
  for (const k of labels) {
    for (const [lang, locale] of [["en", "en-US"], ["tr", "tr-TR"]]) {
      for (const w of dict[lang][k].split(/\s+/)) {
        if (small.has(w)) continue;
        assert.equal(w[0], w[0].toLocaleUpperCase(locale), `${lang}.${k} "${dict[lang][k]}": "${w}"`);
      }
    }
  }
});

// ---- the Temperatures tile is gone

/** The tile ids in their default order, as settings.svelte.ts lists them. */
const ALL_TILES = JSON.parse(read("src/lib/settings.svelte.ts").match(/export const ALL_TILES: TileId\[\] = (\[[^\]]*\]);/)[1].replace(/,\s*\]/, "]"));

test("the Temperatures tile is no module any more: its values are in the CPU, GPU and Disk tiles", () => {
  assert.ok(!ALL_TILES.includes("sensors"), "not in the default order");
  assert.deepEqual(ALL_TILES, ["cpu", "memory", "gpu", "npu", "network", "disk", "battery", "ping", "processes", "wifi", "system"]);
  const settings = read("src/lib/settings.svelte.ts");
  assert.doesNotMatch(settings, /"sensors"/, "no tile id, not hidden by default, nothing revealed");
  assert.doesNotMatch(settings, /reveal\(/);
  assert.equal(DETAIL.sensors, undefined, "no Customize panel");
  assert.ok(!existsSync(fileURLToPath(new URL("../src/lib/tiles/SensorsTile.svelte", import.meta.url))), "the component is gone");
  const page = read("src/routes/+page.svelte");
  assert.doesNotMatch(page, /SensorsTile|id === "sensors"|sensors: \[\d+, \d+\]|sensors: "sensors"|on\("sensors"\)/);
  assert.match(page, /\n\s+gpu: on\("gpu"\),\n/, "the card's sensors are read while the GPU tile shows them");
  // the icon stays: the offer draws it
  assert.match(read("src/lib/Icon.svelte"), /\n\s+sensors: '</);
  assert.match(read("src/lib/SensorOffer.svelte"), /<Icon name="sensors" size=\{14\} \/>/);
});

test("a saved layout with the Temperatures tile loads cleanly: the entry is dropped, nothing else moves", () => {
  const base = ALL_TILES.map((id) => ({ id, visible: !["wifi", "ping"].includes(id) }));
  const entry = (id, visible = true) => ({ id, visible });
  // 1.0.18 with the tile switched on, in the middle of a customised order
  const stored = [entry("cpu"), entry("gpu"), entry("sensors"), entry("memory"), entry("npu"), entry("network"), entry("disk"), entry("battery"), entry("ping", false), entry("processes"), entry("wifi", false), entry("system", false)];
  const out = order.cleanTiles(stored, base, ALL_TILES, 4, 4);
  assert.deepEqual(out.map((x) => x.id), ["cpu", "gpu", "memory", "npu", "network", "disk", "battery", "ping", "processes", "wifi", "system"]);
  assert.deepEqual(out.map((x) => x.visible), stored.filter((x) => x.id !== "sensors").map((x) => x.visible), "every other tile keeps its visibility");
  // hidden (its default), first, last, twice, or broken entries: dropped all the same, no gap, no duplicate
  for (const list of [
    [entry("sensors", false), ...base],
    [...base, entry("sensors")],
    [entry("sensors"), ...base, entry("sensors", false)],
    [null, { id: "sensors" }, ...base, 5, "sensors"],
  ]) {
    const got = order.cleanTiles(list, base, ALL_TILES, 4, 4);
    assert.deepEqual(got.map((x) => x.id), ALL_TILES, JSON.stringify(list));
  }
  // an older record (before the current order) is sorted into the default order, still without it
  const old = order.cleanTiles([entry("sensors"), entry("system"), entry("cpu")], base, ALL_TILES, 3, 4);
  assert.deepEqual(old.map((x) => x.id), ALL_TILES);
  assert.equal(old.find((x) => x.id === "system").visible, false, "the v4 rule still applies");
  assert.match(read("src/lib/settings.svelte.ts"), /cleanTiles\(sets\.classic, base\.tileSets\.classic, ALL_TILES, raw\.orderVersion, ORDER_VERSION\)/);
  assert.match(read("src/lib/settings.svelte.ts"), /cleanTiles\(sets\.advanced, base\.tileSets\.advanced, ALL_TILES, raw\.orderVersion, ORDER_VERSION\)/);
});

test("the Temperatures tile's saved choices are dropped too", () => {
  const out = cleanDetails({ sensors: { hide: ["fans"], badge: "hottest" }, cpu: { hide: ["perCore"] } });
  assert.equal(out.sensors, undefined);
  assert.deepEqual(out.cpu.hide, ["perCore"], "the other tiles' choices stay");
});

test("the setting is stored, OFF by default, and decides whether the backend asks at all; dismissed offers stay dismissed", () => {
  const settings = read("src/lib/settings.svelte.ts");
  assert.match(settings, /lhm: false,\s+lhmPort: LHM_DEFAULT_PORT,\s+sensorOfferHidden: false,\s+sensorMigrateHidden: false,/, "defaults: off, offers shown");
  assert.match(settings, /\n  lhm = \$state\(false\);/, "off before the stored settings are read, too");
  assert.match(settings, /lhm: raw\.lhm === true,\s+lhmPort: cleanPort\(raw\.lhmPort\),\s+sensorOfferHidden: raw\.sensorOfferHidden === true,\s+sensorMigrateHidden: raw\.sensorMigrateHidden === true,/);
  assert.match(settings, /this\.sensorOfferHidden = s\.sensorOfferHidden;\s+this\.sensorMigrateHidden = s\.sensorMigrateHidden;/, "loaded");
  assert.match(settings, /sensorOfferHidden: this\.sensorOfferHidden,\s+sensorMigrateHidden: this\.sensorMigrateHidden,/, "saved");
  const page = read("src/routes/+page.svelte");
  assert.match(page, /invoke\("set_sensors", \{ enabled: settings\.lhm, port: settings\.lhmPort \}\)\.catch\(\(\) => \{\}\);/);
  assert.match(page, /aria-checked=\{settings\.lhm\}\s+aria-label=\{tr\("lhm"\)\}\s+disabled=\{lhmBusy\}\s+onclick=\{toggleLhm\}/);
  assert.match(page, /\{#if settings\.lhm\}\s+<div class="row choice">\s+<span class="sub">\{tr\("lhmPort"\)\}<\/span>/, "the port only while it is on");
  assert.match(page, /const port = parsePort\(box\.value\);\s+if \(port == null\) \{\s+box\.value = String\(settings\.lhmPort\);/);

  const lib = read("src-tauri/src/lib.rs");
  assert.match(lib, /fn set_sensors\(enabled: bool, port: u32\) \{\s+lhm::configure\(enabled, sensor_port\(port\)\);/);
  assert.match(lib, /set_hud_size,\s+set_sensors,/, "registered as a command");
  const lhm = read("src-tauri/src/lhm.rs");
  assert.match(lhm, /static CONFIG: Mutex<\(bool, u16\)> = Mutex::new\(\(false, DEFAULT_PORT\)\);/, "off in the backend until the UI says otherwise");
  assert.match(lib, /lhm::set_foreground\(visible\);/);
  assert.match(lhm, /format!\("http:\/\/127\.0\.0\.1:\{port\}\/data\.json"\)/, "this PC only: the host is not a setting");
  for (const [, host] of lhm.matchAll(/http:\/\/([^\/:"<]+)/g)) {
    assert.ok(host === "127.0.0.1" || host === "example.invalid", `no other host than this PC: ${host}`);
  }
  assert.match(lhm, /pub const DEFAULT_PORT: u16 = 8085;/);
  assert.doesNotMatch(lhm, /eprintln|println!\((?!"\{s:#\?\}"\))/, "it reports nothing and logs nothing");
  // the only thread is started by the setting, and it is never asked from the sampler's tick
  assert.equal([...lhm.matchAll(/\.spawn\(move \|\| run\(generation\)\)/g)].length, 1);
});
