/**
 * Numbers the way the language writes them, as in the other apps: "47,3 MB/sn" and "%38" in Turkish, "47.3 MB/s" and
 * "38%" in English. The functions here take the language; components use the ones of the same name in tr.ts, which know it.
 */
const SIZE = ["B", "KB", "MB", "GB", "TB"];

/** A number with its decimals: "12,3" / "12.3". */
export function num(v: number, digits = 0, lang: string = "en"): string {
  const s = v.toFixed(digits);
  return lang === "tr" ? s.replace(".", ",") : s;
}

/** The second in "MB/s" / "MB/sn". */
const per = (lang: string) => (lang === "tr" ? "/sn" : "/s");

export function bytes(n: number, digits = 1, lang: string = "en"): string {
  let v = n;
  let i = 0;
  while (v >= 1024 && i < SIZE.length - 1) {
    v /= 1024;
    i++;
  }
  return `${num(v, i === 0 ? 0 : digits, lang)} ${SIZE[i]}`;
}

export function rate(n: number, lang: string = "en"): string {
  return bytes(n, 1, lang) + per(lang);
}

/** A rate for a place of a fixed width: at most four characters and the unit ("9.6", "KB/s"; "128", "MB/s"). */
export function rateParts(n: number, lang: string = "en"): [string, string] {
  let v = Math.max(0, n);
  let i = 0;
  while (v >= 999.5 && i < SIZE.length - 1) {
    v /= 1024;
    i++;
  }
  return [num(v, i === 0 || v >= 99.95 ? 0 : 1, lang), SIZE[i] + per(lang)];
}

/** Is a drive short of space: under a tenth of it, and under 50 GB (a tenth of a 2 TB drive is still plenty). */
export const spaceLow = (free: number, total: number): boolean => free < total * 0.1 && free < 50 * 1024 ** 3;

export function pct(used: number, total: number): number {
  return total > 0 ? Math.min(100, (used / total) * 100) : 0;
}

export interface Units {
  d: string;
  h: string;
  m: string;
}

export function duration(secs: number, u: Units = { d: "d", h: "h", m: "m" }): string {
  const d = Math.floor(secs / 86400);
  const h = Math.floor((secs % 86400) / 3600);
  const m = Math.floor((secs % 3600) / 60);
  if (d > 0) return `${d}${u.d} ${h}${u.h}`;
  if (h > 0) return `${h}${u.h} ${m}${u.m}`;
  return `${m}${u.m}`;
}

/** "5.6 / 7.2 GB": one shared unit, picked from the total, so it fits narrow tiles. */
export function pairBytes(used: number, total: number, compact = false, lang: string = "en"): string {
  let i = 0;
  let t = total;
  while (t >= 1024 && i < SIZE.length - 1) {
    t /= 1024;
    i++;
  }
  const div = 1024 ** i;
  const sep = compact ? "/" : " / ";
  return `${num(used / div, 1, lang)}${sep}${num(total / div, 1, lang)} ${SIZE[i]}`;
}

/** Drive sizes with as many decimals as it takes to tell them apart: "46 GB", "4.5 GB", "1.8 TB". */
export function size(n: number, lang: string = "en"): string {
  let v = n;
  let i = 0;
  while (v >= 1024 && i < SIZE.length - 1) {
    v /= 1024;
    i++;
  }
  return `${num(v, i > 0 && v < 10 ? 1 : 0, lang)} ${SIZE[i]}`;
}

/**
 * Used / total of a drive in the total's unit, precise enough that a nearly full drive doesn't read
 * "2 TB / 2 TB": "1.77 / 1.82 TB", "43.6 / 54.1 GB", "695 / 931 GB".
 */
export function sizePair(used: number, total: number, lang: string = "en"): string {
  let i = 0;
  let t = total;
  while (t >= 1024 && i < SIZE.length - 1) {
    t /= 1024;
    i++;
  }
  const div = 1024 ** i;
  const digits = i === 0 ? 0 : t < 10 ? 2 : t < 100 ? 1 : 0;
  return `${num(used / div, digits, lang)} / ${num(t, digits, lang)} ${SIZE[i]}`;
}

/** A drive model that already names its size ("Samsung SSD 990 PRO 2TB") doesn't need it again. */
export function namesSize(model: string): boolean {
  return /\d+(?:[.,]\d+)?\s?(?:TB|GB)\b/i.test(model);
}

export function ghz(mhz: number, lang: string = "en"): string {
  return mhz >= 1000 ? `${num(mhz / 1000, 2, lang)} GHz` : `${mhz} MHz`;
}

/** Cache sizes arrive in KB. */
export function cacheSize(kb: number, lang: string = "en"): string {
  return kb >= 1024 ? `${num(kb / 1024, kb % 1024 === 0 ? 0 : 1, lang)} MB` : `${kb} KB`;
}

export function wh(mwh: number, lang: string = "en"): string {
  return `${num(mwh / 1000, 1, lang)} Wh`;
}

export function watts(mw: number, lang: string = "en"): string {
  return `${num(Math.abs(mw) / 1000, 1, lang)} W`;
}

/** Drop vendor noise so long CPU/GPU names fit: "AMD Ryzen 5 7520U with Radeon Graphics" -> "Ryzen 5 7520U". */
export function shortName(name: string): string {
  return name
    .replace(/\(R\)|\(TM\)|\(tm\)|\(r\)/g, "")
    .replace(/\s+with\s+Radeon.*$/i, "")
    .replace(/\s+\d+-Core Processor$/i, "")
    .replace(/\b(Processor|CPU)\b/gi, "")
    .replace(/^(AMD|Intel|NVIDIA)\s+/i, "")
    .replace(/\s+/g, " ")
    .trim();
}

/** Wall-clock time of a unix timestamp: "14:32" today, "12 Oct 14:32" on another day. */
export function clock(unixSecs: number, lang: string): string {
  const d = new Date(unixSecs * 1000);
  const loc = lang === "tr" ? "tr-TR" : "en-US";
  const time = d.toLocaleTimeString(loc, { hour: "2-digit", minute: "2-digit", hour12: false });
  if (d.toDateString() === new Date().toDateString()) return time;
  return `${d.toLocaleDateString(loc, { day: "numeric", month: "short" })} ${time}`;
}

/**
 * The Turkish possessive ending after a number as it is read out: %2'si (ikisi), %5'i (beşi), %10'u (onu),
 * %40'ı (kırkı), %100'ü (yüzü). A fixed "'i" made "Ömrün %2'i kullanıldı".
 */
export function trPossessive(n: number | string): string {
  const digits = String(n).replace(/[^0-9]/g, "");
  if (!digits || /^0+$/.test(digits)) return "ı"; // sıfırı
  const ONES = ["", "i", "si", "ü", "ü", "i", "sı", "si", "i", "u"]; // bir iki üç dört beş altı yedi sekiz dokuz
  const TENS = ["", "u", "si", "u", "ı", "si", "ı", "i", "i", "ı"]; // on yirmi otuz kırk elli altmış yetmiş seksen doksan
  const last = Number(digits[digits.length - 1]);
  if (last) return ONES[last];
  const tens = digits.length > 1 ? Number(digits[digits.length - 2]) : 0;
  if (tens) return TENS[tens];
  const zeros = digits.length - digits.replace(/0+$/, "").length;
  // 100, 1100 ... yüzü; 1000, 20 000, 300 000 ... bini; milyonu; milyarı
  return zeros === 2 ? "ü" : zeros <= 5 ? "i" : zeros <= 8 ? "u" : "ı";
}

/**
 * The Turkish "from / since" ending (-den, -dan, -ten, -tan) after a number as it is read out: 1'den (birden),
 * 3'ten (üçten), 6'dan (altıdan), 40'tan (kırktan), 53'ten (elli üçten), 100'den (yüzden). The vowel follows the last
 * vowel of the word, and the d hardens to t after ç, k, ş, t.
 */
export function trAblative(n: number | string): string {
  const digits = String(n).replace(/[^0-9]/g, "");
  if (!digits || /^0+$/.test(digits)) return "dan"; // sıfırdan
  const ONES = ["", "den", "den", "ten", "ten", "ten", "dan", "den", "den", "dan"]; // bir iki üç dört beş altı yedi sekiz dokuz
  const TENS = ["", "dan", "den", "dan", "tan", "den", "tan", "ten", "den", "dan"]; // on yirmi otuz kırk elli altmış yetmiş seksen doksan
  const last = Number(digits[digits.length - 1]);
  if (last) return ONES[last];
  const tens = digits.length > 1 ? Number(digits[digits.length - 2]) : 0;
  if (tens) return TENS[tens];
  const zeros = digits.length - digits.replace(/0+$/, "").length;
  // 100 ... yüzden; 1000 ... binden; milyondan; milyardan
  return zeros <= 5 ? "den" : "dan";
}

/**
 * The same ending after a clock time as it is read out: "17:53" is "on yedi elli üç" (53'ten), a full hour is read
 * without its minutes ("17:00" = "on yedi": 17:00'den), and midnight "00:00" is "sıfır sıfır" (00:00'dan).
 */
export function trAblativeTime(hour: number, minute: number): string {
  return trAblative(minute ? minute : hour);
}

/** How long something has lasted in its largest sensible unit, rounded down: days, else hours, else minutes. */
export function wholeSpan(secs: number): { n: number; unit: "day" | "hour" | "minute" } {
  const s = Math.max(0, Math.floor(secs));
  if (s >= 86400) return { n: Math.floor(s / 86400), unit: "day" };
  if (s >= 3600) return { n: Math.floor(s / 3600), unit: "hour" };
  return { n: Math.floor(s / 60), unit: "minute" };
}

/**
 * When the PC was started, for the line under the network totals: "29 Kas 17:53" / "29 Nov 17:53" (always with the
 * day, also today: the line must read the same every day), the Turkish ending that follows it ("ten"), and the full
 * date for the tooltip.
 */
export function bootMoment(unixSecs: number, lang: string): { when: string; suffix: string; full: string } {
  const d = new Date(unixSecs * 1000);
  const loc = lang === "tr" ? "tr-TR" : "en-GB";
  const two = (n: number) => String(n).padStart(2, "0");
  const time = `${two(d.getHours())}:${two(d.getMinutes())}`;
  const day = `${d.getDate()} ${d.toLocaleDateString(loc, { month: "short" }).replace(/\.$/, "")}`;
  const full = `${d.toLocaleDateString(loc, { weekday: "long", day: "numeric", month: "long", year: "numeric" })} ${time}`;
  return { when: `${day} ${time}`, suffix: trAblativeTime(d.getHours(), d.getMinutes()), full };
}

/** Chemistry codes from the battery report (4 letters from the firmware) in words: "Li-I" / "LION" -> "Li-ion". */
export function chemistryName(code: string): string {
  const k = code.toLowerCase().replace(/[^a-z]/g, "");
  if (["lion", "lii", "liion", "li"].includes(k)) return "Li-ion";
  if (["lip", "lipo", "lipoly", "lipolymer", "lpol"].includes(k)) return "Li-polymer";
  if (k === "nimh") return "NiMH";
  if (k === "nicd") return "NiCd";
  if (k === "nizn") return "NiZn";
  if (k === "pbac") return "Pb-acid";
  return code.trim();
}

/** mm:ss for a countdown. */
export function mmss(secs: number): string {
  return `${Math.floor(secs / 60)}:${String(secs % 60).padStart(2, "0")}`;
}

// Chart readouts (values as the store keeps them).
/** Mean of the numbers in a series; `null` entries (no reading) don't count. `null` when there is nothing to average. */
export function mean(values: readonly (number | null)[]): number | null {
  let sum = 0;
  let n = 0;
  for (const v of values) {
    if (v == null || !Number.isFinite(v)) continue;
    sum += v;
    n++;
  }
  return n ? sum / n : null;
}

/**
 * A percentage the way the language writes it: "41%" in English, "%41" in Turkish. `value` is the number as it should
 * read (already rounded, or a text such as "12.3").
 */
export function pctText(value: number | string, lang: string = "en"): string {
  return lang === "tr" ? `%${value}` : `${value}%`;
}

/** A reading as a whole-number percentage in `lang` (components use `pc` from tr.ts, which knows the language). */
export const percent = (v: number, lang: string = "en"): string => pctText(v.toFixed(0), lang);
export const celsius = (v: number): string => `${v.toFixed(0)} °C`;
export const wattsNum = (w: number, lang: string = "en"): string => `${num(w, w < 10 ? 1 : 0, lang)} W`;
