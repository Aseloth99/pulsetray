import { t, type Key } from "./i18n";
import { duration, percent, pctText } from "./format";
import { span } from "./limits";
import { settings } from "./settings.svelte";

/** Translate in the currently selected language (reactive when called from a component template). */
export const tr = (key: Key): string => t(settings.lang, key);

/** Uptime-style duration with day/hour/minute letters of the selected language (4d 21h / 4g 21sa); the hour is
 *  "sa" like in `spanText`. */
export const dur = (secs: number): string =>
  duration(secs, settings.lang === "tr" ? { d: "g", h: "sa", m: "dk" } : { d: "d", h: "h", m: "m" });

/** A span of seconds with the selected language's units, down to seconds (45 sn / 5 dk 55 sn / 18 sa 12 dk). */
export const spanText = (secs: number): string =>
  span(secs, settings.lang === "tr" ? { d: "g", h: "sa", m: "dk", s: "sn" } : { d: "d", h: "h", m: "min", s: "s" });

/** A reading as a whole-number percentage in the selected language: "41%" / "%41" (also as a chart's `fmt`). */
export const pc = (v: number): string => percent(v, settings.lang);

/** The percent sign around a number that is already written out ("12.3", 80): "12.3%" / "%12.3". */
export const pcText = (value: number | string): string => pctText(value, settings.lang);

/** Lower case by the rules of the selected language: plain toLowerCase made "İşlem" "i̇şlem" (a dotted i plus a
 *  combining dot, shown as "İşlem") and would turn "I" into "i" instead of "ı". */
export const lower = (s: string): string => s.toLocaleLowerCase(settings.lang === "tr" ? "tr-TR" : "en-US");
