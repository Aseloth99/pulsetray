import { t, type Key } from "./i18n";
import * as F from "./format";
import { span } from "./limits";
import { settings } from "./settings.svelte";

/** Translate in the currently selected language (reactive when called from a component template). */
export const tr = (key: Key): string => t(settings.lang, key);

/** Uptime-style duration with day/hour/minute letters of the selected language (4d 21h / 4g 21sa); the hour is
 *  "sa" like in `spanText`. */
export const dur = (secs: number): string =>
  F.duration(secs, settings.lang === "tr" ? { d: "g", h: "sa", m: "dk" } : { d: "d", h: "h", m: "m" });

/** A span of seconds with the selected language's units, down to seconds (45 sn / 5 dk 55 sn / 18 sa 12 dk). */
export const spanText = (secs: number): string =>
  span(secs, settings.lang === "tr" ? { d: "g", h: "sa", m: "dk", s: "sn" } : { d: "d", h: "h", m: "min", s: "s" });

/** A reading as a whole-number percentage in the selected language: "41%" / "%41" (also as a chart's `fmt`). */
export const pc = (v: number): string => F.percent(v, settings.lang);

/** The percent sign around a number that is already written out ("12.3", 80): "12.3%" / "%12,3". */
export const pcText = (value: number | string): string => F.pctText(value, settings.lang);

/** format.ts's numbers and sizes in the selected language ("47,3 MB/sn" / "47.3 MB/s"). */
export const num = (v: number, digits = 0): string => F.num(v, digits, settings.lang);
export const bytes = (n: number, digits = 1): string => F.bytes(n, digits, settings.lang);
export const rate = (n: number): string => F.rate(n, settings.lang);
export const rateParts = (n: number): [string, string] => F.rateParts(n, settings.lang);
export const pairBytes = (used: number, total: number, compact = false): string => F.pairBytes(used, total, compact, settings.lang);
export const size = (n: number): string => F.size(n, settings.lang);
export const sizePair = (used: number, total: number): string => F.sizePair(used, total, settings.lang);
export const ghz = (mhz: number): string => F.ghz(mhz, settings.lang);
export const cacheSize = (kb: number): string => F.cacheSize(kb, settings.lang);
export const wh = (mwh: number): string => F.wh(mwh, settings.lang);
export const watts = (mw: number): string => F.watts(mw, settings.lang);
export const wattsNum = (w: number): string => F.wattsNum(w, settings.lang);

/** Lower case by the rules of the selected language: plain toLowerCase made "İşlem" "i̇şlem" (a dotted i plus a
 *  combining dot, shown as "İşlem") and would turn "I" into "i" instead of "ı". */
export const lower = (s: string): string => s.toLocaleLowerCase(settings.lang === "tr" ? "tr-TR" : "en-US");
