import test from "node:test";
import assert from "node:assert/strict";
import { lib, read } from "./load.mjs";

const { dict } = await lib("i18n");
const { appNote, canEnd, describe, measuredLine, pageOf, reportText, shareText, verdict } = await lib("diagnose");
const GB = 2 ** 30;

const app = (name, value, more = {}) => ({ name, pids: [1], value, job: null, window: true, ...more });
const f = (id, level, value = 0, of = 0, what = "", apps = []) => ({ id, level, value, of, what, apps });
const report = (findings) => ({ seconds: 5.02, tsMs: 0, findings, cpu: 12.4, memUsedPct: 51, disk: 3, gpu: 20 });

/** One of every finding the backend can make (diagnose.rs `judge`). */
const ALL = [
  f("memory", "bad", 1.2 * GB, 16 * GB, "paging", [app("chrome.exe", 5 * GB)]),
  f("memory", "warn", 1.2 * GB, 16 * GB),
  f("commit", "warn", 44 * GB, 48 * GB),
  f("cpu", "bad", 97, 100, "", [app("a.exe", 60)]),
  f("cpu", "warn", 75, 100),
  f("heat", "bad", 97, 0),
  f("heat", "bad", 0, 0),
  f("heat", "warn", 96, 0),
  f("limited", "warn", 45, 100),
  f("interrupts", "warn", 12, 100),
  f("disk", "bad", 99, 120, "C:"),
  f("disk", "warn", 85, 0, "D: E:"),
  f("hdd", "warn", 0, 0, "C:"),
  f("space", "bad", 2 * GB, 238 * GB, "C:"),
  f("health", "warn", 0, 0, "Samsung SSD"),
  f("gpu", "info", 99, 100, "RTX 4070"),
  f("vram", "warn", 11.8 * GB, 12 * GB, "RTX 4070"),
  f("saver", "warn"),
  f("plan", "warn"),
  f("app", "warn", 3.96, 12, "", [app("Lumina.exe", 33, { window: false })]),
  f("app", "info", 1, 12, "", [app("MsMpEng.exe", 8.3, { window: false, job: "defender" })]),
  f("restart", "info"),
  f("uptime", "info", 20),
];

test("every kind the backend knows has a title and a sentence in both languages, without a hole left", () => {
  const rust = read("src-tauri/src/diagnose.rs");
  const ids = new Set([...rust.matchAll(/^\s*add\("(\w+)"/gm)].map((m) => m[1]));
  assert.ok(ids.size >= 16, `found ${[...ids]}`);
  for (const id of ids) assert.ok(ALL.some((x) => x.id === id), `no example for ${id}`);
  for (const x of ALL) {
    for (const lang of ["en", "tr"]) {
      const w = describe(x, lang);
      assert.ok(w.title, `${x.id} title (${lang})`);
      assert.ok(w.detail, `${x.id} detail (${lang})`);
      for (const s of [w.title, w.detail, w.tip]) assert.doesNotMatch(s, /[{}]|undefined|NaN/, `${x.id}: ${s}`);
    }
  }
});

test("every known task of Windows' own programs is explained", () => {
  const rust = read("src-tauri/src/diagnose.rs");
  const jobs = [...rust.slice(rust.indexOf("pub fn job_of"), rust.indexOf("fn share(")).matchAll(/=> "(\w+)"/g)].map((m) => m[1]);
  assert.ok(jobs.length >= 10);
  for (const job of jobs) {
    for (const lang of ["en", "tr"]) assert.ok(dict[lang][`dg_job_${job}`], `${job} (${lang})`);
    assert.ok(appNote(app("x", 1, { job }), "tr"));
  }
  assert.equal(appNote(app("x", 1, { window: false }), "tr"), "Açık penceresi yok");
  assert.equal(appNote(app("x", 1), "tr"), "");
});

test("the sentences carry the measured numbers", () => {
  const say = (x, lang = "tr") => describe(x, lang);
  assert.equal(say(ALL[1]).detail, "16 GB belleğin yalnızca 1,2 GB kadarı boş.");
  assert.equal(say(ALL[1], "en").detail, "Only 1.2 GB of 16 GB is free.");
  assert.match(say(ALL[0]).detail, /diskten geri okuyor/);
  assert.equal(say(ALL[2]).detail.includes("%92"), true);
  assert.equal(say(ALL[5]).detail, "Sıcaklığı 97 °C. Kendini korumak için yavaşlıyor.");
  assert.equal(say(ALL[6]).detail, "Kendini korumak için yavaşlıyor.");
  assert.equal(say(ALL[7]).detail, "Sıcaklığı 96 °C.");
  assert.equal(say(ALL[10]).detail, "C: zamanın %99 kadarında meşgul. Bir istek ortalama 120 ms sürüyor.");
  assert.equal(say(ALL[11], "en").detail, "D: E: is busy 85% of the time.");
  assert.equal(say(ALL[19]).title, "Lumina Arka Planda Çalışıyor");
  assert.match(say(ALL[19]).detail, /işlemcinin 4 çekirdeği kadar iş yapıyor \(%33\)/);
  assert.match(say(ALL[19]).tip, /Takılmış olabilir/);
  assert.equal(say(ALL[20]).tip, "", "a virus scan is not stuck");
  assert.match(say(ALL[22]).detail, /^20 gündür/);
});

test("shares are written in the finding's unit", () => {
  assert.equal(shareText(ALL[0], app("x", 5 * GB), "tr"), "5,0 GB");
  assert.equal(shareText(ALL[10], app("x", 3 * 2 ** 20), "tr"), "3,0 MB/sn");
  assert.equal(shareText(ALL[3], app("x", 60.2), "tr"), "%60");
  assert.equal(shareText(ALL[3], app("x", 60.2), "en"), "60%");
});

test("parts of Windows are never offered for ending", () => {
  assert.equal(canEnd(app("a.exe", 1)), true);
  assert.equal(canEnd(app("OneDrive.exe", 1, { job: "sync" })), true);
  for (const job of ["defender", "update", "kernel", "service", "vm", "desktop"]) assert.equal(canEnd(app("x", 1, { job })), false, job);
});

test("the headline: the worst finding, or honestly nothing", () => {
  assert.deepEqual(verdict(report([]), "tr").level, "good");
  assert.equal(verdict(report([]), "tr").title, "Şu Anda Yavaşlatan Bir Şey Yok");
  const notes = verdict(report([ALL[15]]), "tr");
  assert.equal(notes.level, "good", "notes are no reason");
  assert.notEqual(notes.text, verdict(report([]), "tr").text);
  assert.deepEqual(verdict(report([ALL[3], ALL[12]]), "tr"), { level: "bad", title: "En Olası Neden", text: "İşlemci Tam Yükte" });
  assert.equal(verdict(report([ALL[12]]), "en").title, "This May Slow It Down");
});

test("the copied report has everything on the page", () => {
  const text = reportText(report(ALL), "tr", "1.1.0");
  assert.match(text, /^PulseTray 1\.1\.0 · Neden Yavaş\?\nEn Olası Neden: Bellek Doldu\n/);
  assert.ok(text.includes(measuredLine(report([]), "tr")));
  assert.ok(text.includes("· Lumina: %33 (Açık penceresi yok)"));
  for (const x of ALL) assert.ok(text.includes(describe(x, "tr").title));
  assert.doesNotMatch(measuredLine({ ...report([]), gpu: null }, "tr"), /Ekran Kartı/);
});

test("the Windows pages it offers are ones the backend opens", () => {
  const rust = read("src-tauri/src/lib.rs");
  for (const x of ALL) if (pageOf(x)) assert.match(rust, new RegExp(`"${pageOf(x)}" => w!\\("ms-settings:`));
  assert.equal(pageOf(ALL[3]), undefined);
});
