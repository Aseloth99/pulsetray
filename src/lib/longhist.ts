/** The History page's data (longhist.rs `View`) and the small calculations behind its charts. */
export type HistRange = "6h" | "24h" | "7d" | "30d";
export const HIST_RANGES: HistRange[] = ["6h", "24h", "7d", "30d"];

export type Measure =
  | "cpu"
  | "ram"
  | "gpu"
  | "vram"
  | "cpuTemp"
  | "gpuTemp"
  | "cpuPower"
  | "gpuPower"
  | "down"
  | "up"
  | "read"
  | "write"
  | "battery";

export interface HistView {
  /** Start of the first slot and the length of a slot (ms). */
  start: number;
  step: number;
  /** Minutes recorded per slot; 0 = the PC was off or asleep, or PulseTray was not running. */
  minutes: number[];
  series: Partial<Record<Measure, { avg: (number | null)[]; max: (number | null)[] }>>;
  tops: Partial<Record<"cpu" | "ram" | "gpu", ({ name: string; value: number } | null)[]>>;
  peaks: Partial<Record<Measure, { t: number; value: number; app: string | null }>>;
  /** The oldest minute on disk (ms); null = nothing recorded yet. */
  oldest: number | null;
}

/** The lists behind a click on a moment (longhist.rs `Moment`). */
export type MomentKey = "cpu" | "ram" | "gpu" | "disk";
export const MOMENT_LISTS: MomentKey[] = ["cpu", "ram", "gpu", "disk"];
export interface MomentApp {
  name: string;
  /** Over the whole moment, and its busiest minute with the time of it (ms). */
  avg: number;
  max: number;
  at: number;
  /** Its processes right now; empty = it does not run any more. */
  pids: number[];
}
export interface Moment {
  minutes: number;
  lists: Partial<Record<MomentKey, MomentApp[]>>;
  /** Partly from before the lists were kept: only the first app is known. */
  firstOnly: boolean;
}

/** The lists there are, that of the clicked chart first. */
export function orderLists(m: Moment, first: string): MomentKey[] {
  const there = MOMENT_LISTS.filter((k) => m.lists[k]?.length);
  return [...there.filter((k) => k === first), ...there.filter((k) => k !== first)];
}

/** The slot of a moment that was picked earlier: the charts move on by a slot now and then. null = it left them. */
export function slotOfTime(view: HistView, t: number): number | null {
  const i = Math.floor((t - view.start) / view.step);
  return i >= 0 && i < view.minutes.length ? i : null;
}

/** Stretches of slots with a value: [first, last]. */
export function stretches(v: (number | null)[]): [number, number][] {
  const out: [number, number][] = [];
  let from = -1;
  for (let i = 0; i <= v.length; i++) {
    const has = i < v.length && v[i] != null;
    if (has && from < 0) from = i;
    else if (!has && from >= 0) {
      out.push([from, i - 1]);
      from = -1;
    }
  }
  return out;
}

/** Stretches with nothing recorded, since the first recording: before it PulseTray simply had no history yet. */
export function blanks(view: HistView): [number, number][] {
  const first = view.minutes.findIndex((m) => m > 0);
  if (first < 0) return [];
  const known = view.oldest != null && view.oldest < view.start ? 0 : first;
  return stretches(view.minutes.map((m, i) => (m > 0 || i < known ? null : 1)));
}

/** Minutes with a recording in the whole range. */
export const recorded = (view: HistView): number => view.minutes.reduce((a, b) => a + b, 0);

/** Time labels under the charts: round local clock times (6 h, 24 h) or midnights (7 and 30 days), as slot positions 0..1. */
export function ticks(view: HistView, range: HistRange): { x: number; t: number }[] {
  const span = view.step * view.minutes.length;
  const end = view.start + span;
  const out: { x: number; t: number }[] = [];
  const d = new Date(view.start);
  d.setMinutes(0, 0, 0);
  const hours = range === "6h" ? 1 : range === "24h" ? 4 : 0;
  const days = range === "30d" ? 5 : 1;
  if (hours) {
    while (d.getTime() < view.start || d.getHours() % hours) d.setHours(d.getHours() + 1);
    // setHours keeps local time right across a clock change; the guard keeps a repeated hour from looping for ever
    for (let i = 0; d.getTime() < end && i < 48; i++) {
      out.push({ x: (d.getTime() - view.start) / span, t: d.getTime() });
      d.setHours(d.getHours() + hours);
    }
  } else {
    d.setHours(0);
    if (d.getTime() < view.start) d.setDate(d.getDate() + 1);
    for (let i = 0; d.getTime() < end && i < 40; i++) {
      out.push({ x: (d.getTime() - view.start) / span, t: d.getTime() });
      d.setDate(d.getDate() + days);
    }
  }
  return out;
}

/** Labels too close to the chart's edges or to each other are left out (`min` = the least distance, 0..1). */
export function spaced<T extends { x: number }>(list: T[], min: number): T[] {
  const out: T[] = [];
  for (const l of list) {
    if (l.x < min / 2 || l.x > 1 - min / 2) continue;
    if (out.length && l.x - out[out.length - 1].x < min) continue;
    out.push(l);
  }
  return out;
}

/** The slot under a pointer at `x` (0..1); the nearest one with a recording within `reach` slots, else none. */
export function slotAt(view: HistView, x: number, reach = 3): number | null {
  const n = view.minutes.length;
  if (!n || !Number.isFinite(x)) return null;
  const at = Math.min(n - 1, Math.max(0, Math.floor(x * n)));
  for (let d = 0; d <= reach; d++) {
    for (const i of [at - d, at + d]) if (i >= 0 && i < n && view.minutes[i] > 0) return i;
  }
  return null;
}

/** The highest value drawn, for the charts whose scale follows the data. */
export function ceiling(...lists: ((number | null)[] | undefined)[]): number {
  let top = 0;
  for (const l of lists) for (const v of l ?? []) if (v != null && v > top) top = v;
  return top;
}
