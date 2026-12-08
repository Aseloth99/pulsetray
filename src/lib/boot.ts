import { t, type Key, type Lang } from "./i18n";
import { bootMoment, wholeSpan } from "./format";

const ONE: Record<"day" | "hour" | "minute", Key> = { day: "spanDay", hour: "spanHour", minute: "spanMinute" };
const MANY: Record<"day" | "hour" | "minute", Key> = { day: "spanDays", hour: "spanHours", minute: "spanMinutes" };

/**
 * The line under the network totals that says since when "Since Boot" counts: "Computer on since 29 Nov 17:53
 * (7 days)" / "Bilgisayar 29 Kas 17:53'ten beri açık (7 gün)", and the tooltip with the full date. `bootSecs` is the
 * start of the PC (unix seconds), `uptimeSecs` how long it has been on; null while the start is not known.
 */
export function bootSinceLine(bootSecs: number, uptimeSecs: number, lang: Lang): { text: string; tip: string } | null {
  if (!(bootSecs > 0)) return null;
  const at = bootMoment(bootSecs, lang);
  const span = wholeSpan(uptimeSecs);
  const lasted = span.n === 1 ? t(lang, ONE[span.unit]) : t(lang, MANY[span.unit]).replace("{n}", String(span.n));
  return {
    text: t(lang, "bootSince").replace("{t}", at.when).replace("{s}", at.suffix).replace("{d}", lasted),
    tip: t(lang, "bootSinceTip").replace("{t}", at.full),
  };
}
