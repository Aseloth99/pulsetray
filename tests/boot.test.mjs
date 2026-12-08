import test from "node:test";
import assert from "node:assert/strict";
import { lib, read } from "./load.mjs";

const { trAblative, trAblativeTime, wholeSpan, bootMoment } = await lib("format");
const { bootSinceLine } = await lib("boot");

/** Local wall-clock time as unix seconds (the line shows local time, so the tests build local times). */
const at = (y, mo, d, h, mi) => new Date(y, mo - 1, d, h, mi, 21).getTime() / 1000;
const MIN = 60;
const HOUR = 3600;
const DAY = 86400;

test("the Turkish 'since' ending follows the number as it is read out", () => {
  const want = {
    0: "dan", // sıfırdan
    1: "den", // birden
    2: "den", // ikiden
    3: "ten", // üçten
    4: "ten", // dörtten
    5: "ten", // beşten
    6: "dan", // altıdan
    7: "den", // yediden
    8: "den", // sekizden
    9: "dan", // dokuzdan
    10: "dan", // ondan
    20: "den", // yirmiden
    30: "dan", // otuzdan
    40: "tan", // kırktan
    50: "den", // elliden
    60: "tan", // altmıştan
    70: "ten", // yetmişten
    80: "den", // seksenden
    90: "dan", // doksandan
    11: "den", // on birden
    13: "ten", // on üçten
    26: "dan", // yirmi altıdan
    45: "ten", // kırk beşten
    53: "ten", // elli üçten
    59: "dan", // elli dokuzdan
    100: "den", // yüzden
    1000: "den", // binden
    1000000: "dan", // milyondan
    1000000000: "dan", // milyardan
    2026: "dan", // iki bin yirmi altıdan
  };
  for (const [n, ending] of Object.entries(want)) assert.equal(trAblative(Number(n)), ending, n);
  assert.equal(trAblative("53"), "ten", "a text of digits works too");
  assert.equal(trAblative("05"), "ten", "a leading zero does not matter");
  assert.equal(trAblative(""), "dan");
});

test("after a clock time the minutes are read last; a full hour is read without them", () => {
  assert.equal(trAblativeTime(17, 53), "ten", "on yedi elli üçten");
  assert.equal(trAblativeTime(9, 6), "dan", "dokuz sıfır altıdan");
  assert.equal(trAblativeTime(17, 0), "den", "on yediden");
  assert.equal(trAblativeTime(16, 0), "dan", "on altıdan");
  assert.equal(trAblativeTime(13, 0), "ten", "on üçten");
  assert.equal(trAblativeTime(10, 40), "tan", "on kırktan");
  assert.equal(trAblativeTime(0, 0), "dan", "sıfır sıfırdan");
  assert.equal(trAblativeTime(0, 30), "dan", "sıfır otuzdan");
  // every minute of the day gets one of the four endings
  for (let h = 0; h < 24; h++) for (let m = 0; m < 60; m++) assert.match(trAblativeTime(h, m), /^[dt][ae]n$/);
});

test("a time span is told in its largest whole unit: days, else hours, else minutes", () => {
  assert.deepEqual(wholeSpan(7 * DAY + 5 * HOUR), { n: 7, unit: "day" });
  assert.deepEqual(wholeSpan(DAY), { n: 1, unit: "day" });
  assert.deepEqual(wholeSpan(DAY - 1), { n: 23, unit: "hour" });
  assert.deepEqual(wholeSpan(HOUR), { n: 1, unit: "hour" });
  assert.deepEqual(wholeSpan(HOUR - 1), { n: 59, unit: "minute" });
  assert.deepEqual(wholeSpan(90), { n: 1, unit: "minute" });
  assert.deepEqual(wholeSpan(5), { n: 0, unit: "minute" });
  assert.deepEqual(wholeSpan(-3), { n: 0, unit: "minute" }, "a clock that jumped never gives a negative span");
});

test("the start of the PC reads as day, short month and time in both languages", () => {
  const boot = at(2026, 11, 29, 17, 53);
  const tr = bootMoment(boot, "tr");
  assert.equal(tr.when, "29 Kas 17:53");
  assert.equal(tr.suffix, "ten");
  assert.match(tr.full, /29 Kasım 2026/);
  assert.match(tr.full, /Pazar/);
  assert.match(tr.full, /17:53$/);
  const en = bootMoment(boot, "en");
  assert.equal(en.when, "29 Nov 17:53", "day first, like the Turkish line");
  assert.match(en.full, /Sunday/);
  assert.match(en.full, /29 November 2026/);
  // single digits: no leading zero on the day, two digits on the clock
  assert.equal(bootMoment(at(2026, 12, 8, 9, 5), "tr").when, "8 Ara 09:05");
  assert.equal(bootMoment(at(2026, 12, 8, 9, 5), "en").when, "8 Dec 09:05");
  // a short month never ends in a full stop ("Sept." / "Kas.")
  for (let mo = 1; mo <= 12; mo++) {
    for (const lang of ["tr", "en"]) assert.doesNotMatch(bootMoment(at(2026, mo, 15, 12, 30), lang).when, /\./);
  }
});

test("the line under the network totals: since when the computer is on, and for how long", () => {
  const boot = at(2026, 11, 29, 17, 53);
  assert.equal(bootSinceLine(boot, 7 * DAY + 3 * HOUR, "tr").text, "Bilgisayar 29 Kas 17:53'ten beri açık (7 gün)");
  assert.equal(bootSinceLine(boot, 7 * DAY + 3 * HOUR, "en").text, "Computer on since 29 Nov 17:53 (7 days)");
  // hours and minutes, singular and plural
  assert.equal(bootSinceLine(boot, 5 * HOUR + 59 * MIN, "tr").text, "Bilgisayar 29 Kas 17:53'ten beri açık (5 saat)");
  assert.equal(bootSinceLine(boot, 5 * HOUR, "en").text, "Computer on since 29 Nov 17:53 (5 hours)");
  assert.equal(bootSinceLine(boot, 12 * MIN, "tr").text, "Bilgisayar 29 Kas 17:53'ten beri açık (12 dakika)");
  assert.equal(bootSinceLine(boot, 12 * MIN, "en").text, "Computer on since 29 Nov 17:53 (12 minutes)");
  assert.equal(bootSinceLine(boot, DAY, "en").text, "Computer on since 29 Nov 17:53 (1 day)");
  assert.equal(bootSinceLine(boot, HOUR, "en").text, "Computer on since 29 Nov 17:53 (1 hour)");
  assert.equal(bootSinceLine(boot, MIN, "en").text, "Computer on since 29 Nov 17:53 (1 minute)");
  assert.equal(bootSinceLine(boot, DAY, "tr").text, "Bilgisayar 29 Kas 17:53'ten beri açık (1 gün)");
  // the ending follows the minute (or the hour of a full hour)
  assert.equal(bootSinceLine(at(2026, 12, 1, 8, 6), 2 * DAY, "tr").text, "Bilgisayar 1 Ara 08:06'dan beri açık (2 gün)");
  assert.equal(bootSinceLine(at(2026, 12, 1, 17, 0), 2 * DAY, "tr").text, "Bilgisayar 1 Ara 17:00'den beri açık (2 gün)");
  assert.equal(bootSinceLine(at(2026, 12, 1, 10, 40), 2 * DAY, "tr").text, "Bilgisayar 1 Ara 10:40'tan beri açık (2 gün)");
});

test("the tooltip carries the full date, and an unknown start shows no line at all", () => {
  const boot = at(2026, 11, 29, 17, 53);
  const tr = bootSinceLine(boot, 7 * DAY, "tr").tip;
  assert.match(tr, /"Açılıştan Beri"/);
  assert.match(tr, /29 Kasım 2026 Pazar 17:53\. Uyku sayacı sıfırlamaz\.$/);
  const en = bootSinceLine(boot, 7 * DAY, "en").tip;
  assert.match(en, /"Since Boot"/);
  assert.match(en, /29 November 2026 17:53\. Sleep does not reset it\.$/);
  assert.equal(bootSinceLine(0, 500, "tr"), null);
  assert.equal(bootSinceLine(undefined, 500, "en"), null);
});

test("the network tile shows the line under the totals table, with the app's tooltip (not a native title)", () => {
  const tile = read("src/lib/tiles/NetworkTile.svelte");
  // inside the advanced view's totals block, after the table, not appended to a row
  assert.match(tile, /<div class="totals">[\s\S]*\{\/each\}\s*<\/div>\s*\{#if boot\}<p class="since" use:tip=\{boot\.tip\}>\{boot\.text\}<\/p>\{\/if\}/);
  assert.doesNotMatch(tile, /class="since"[^>]*title=/);
  // the label column keeps its width: the rows are still label + three numbers
  assert.match(tile, /grid-template-columns: auto 1fr 1fr 1fr;/);
  // the backend sends the start of the PC with every sample
  assert.match(read("src-tauri/src/metrics.rs"), /boot_time: System::boot_time\(\)/);
  assert.match(read("src/lib/metrics.svelte.ts"), /bootTime\?: number;/);
});
