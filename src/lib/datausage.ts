/** The data usage page (pure: the page and the tests use it). The backend is datausage.rs / usage.rs. */
import type { Key } from "./i18n";

/** One day of the chart: "own" = PulseTray counted it (the Network tile's Today), "windows" = from Windows' data
 *  usage records (a day before PulseTray counted), "" = no record (an empty bar, not a guess). */
export type DataDay = { date: string; rx: number; tx: number; src: "own" | "windows" | "" };
export type DataKind = "app" | "store" | "system" | "unattributed";
export type DataApp = {
  name: string;
  kind: DataKind;
  /** What Windows calls it (the exe's device path, the Store package), for the tooltip. */
  id: string;
  path: string | null;
  icon: string | null;
  rx: number;
  tx: number;
};
export const DATA_RANGES = ["hour", "today", "month"] as const;
export type DataRange = (typeof DATA_RANGES)[number];
export type DataApps = {
  range: DataRange;
  apps: DataApp[];
  restRx: number;
  restTx: number;
  restCount: number;
  networks: number;
};
export const RANGE_KEY: Record<DataRange, Key> = { hour: "dataHour", today: "today", month: "data30d" };

type Sum = { rx: number; tx: number };
const add = (days: DataDay[]): Sum => days.reduce((s, d) => ({ rx: s.rx + d.rx, tx: s.tx + d.tx }), { rx: 0, tx: 0 });

/** Today (the last day), this calendar month (the days of today's month) and the last 30 days, today included. */
export function totals(days: DataDay[]): { today: Sum; month: Sum; last30: Sum } {
  const today = days[days.length - 1];
  if (!today) return { today: { rx: 0, tx: 0 }, month: { rx: 0, tx: 0 }, last30: { rx: 0, tx: 0 } };
  const month = today.date.slice(0, 7);
  return {
    today: { rx: today.rx, tx: today.tx },
    month: add(days.filter((d) => d.date.startsWith(month))),
    last30: add(days.slice(-30)),
  };
}

/** "YYYY-MM-DD" as a local date (at noon: no daylight-saving edge moves it to the day before). */
export function dayDate(date: string): Date {
  const [y, m, d] = date.split("-").map(Number);
  return new Date(y, (m || 1) - 1, d || 1, 12);
}

/** The name an app row shows. */
export function appName(a: DataApp, t: (k: Key) => string): string {
  if (a.kind === "unattributed") return t("dataUnattributed");
  if (a.kind === "system") return a.name ? `${t("dataSystem")} (${a.name})` : t("dataSystem");
  return a.name;
}

/** The tooltip of an app row: where it is (or what Windows calls it), and why a row has no app. */
export function appTip(a: DataApp, t: (k: Key) => string): string {
  if (a.kind === "unattributed") return t("dataUnattributedTip");
  return a.path ?? a.id;
}

/** How many of the chart's days have no record at all (PulseTray was not counting and Windows had nothing). */
export function missingDays(days: DataDay[]): number {
  return days.filter((d) => d.src === "").length;
}
