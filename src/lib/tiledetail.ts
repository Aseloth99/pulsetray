import type { Key } from "./i18n";

/**
 * What the user can tailor per tile in the advanced view (Settings > Modules > Customize): which rows are shown,
 * what the header badge says and what the chart draws. The first badge / chart option is the default.
 */
export interface DetailDef {
  rows: [string, Key][];
  badges?: [string, Key][];
  charts?: [string, Key][];
  /** More one-of choices (the first option is the default), e.g. the app list's opening tab. */
  picks?: PickDef[];
  /**
   * Header badge -> the row that says the same thing. While the badge shows it the tile leaves that row out (the
   * value is right above it), and the row's chip in Customize says so: otherwise switching the badge to something
   * else would make a row turn up "out of nowhere". The one list the tiles and the chips both go by (`inBadge`).
   */
  badgeRows?: Record<string, string>;
  /** Row -> another row that already shows its value (the drives' temperatures are in the health list): while that
   *  one is on, this one is left out, and its chip says so (`coveredBy`). */
  coveredBy?: Record<string, string>;
  /** Rows that appear only now and then (while something limits the CPU): their chip's tooltip says when. */
  rowTips?: Record<string, Key>;
}

export interface PickDef {
  id: string;
  label: Key;
  options: [string, Key][];
}

export const DETAIL: Record<string, DetailDef> = {
  cpu: {
    rows: [
      ["model", "model"],
      ["cores", "coresLabel"],
      ["clock", "clock"],
      ["cache", "cache"],
      ["temp", "temperature"],
      ["power", "cpuPower"],
      ["limit", "limitRow"],
      ["perCore", "perCore"],
    ],
    badges: [
      ["temp", "temperature"],
      ["clock", "clock"],
      ["usage", "usage"],
      ["power", "cpuPower"],
      ["none", "none"],
    ],
    // the clock row also names the base clock, so it stays under a clock badge
    badgeRows: { temp: "temp", power: "power" },
    rowTips: { limit: "limitRowCpuTip" },
    charts: [
      ["usage", "usage"],
      ["temp", "temperature"],
      ["power", "cpuPower"],
      ["clock", "clock"],
      ["none", "none"],
    ],
  },
  memory: {
    rows: [
      ["swap", "swap"],
      ["used", "used"],
      ["available", "available"],
      ["cached", "cachedMem"],
      ["modified", "modifiedMem"],
      ["commit", "commit"],
      ["type", "memType"],
      ["modules", "memModules"],
      ["maker", "maker"],
    ],
    badges: [
      ["combined", "memCombined"],
      ["commit", "commit"],
      ["ram", "ram"],
      ["swap", "swap"],
      ["none", "none"],
    ],
    badgeRows: { commit: "commit" },
    // not a familiar figure: the chip says what it is
    rowTips: { modified: "modifiedMemTip" },
    charts: [
      ["ram", "ram"],
      ["swap", "swap"],
      ["none", "none"],
    ],
  },
  gpu: {
    rows: [
      ["model", "model"],
      ["usage", "usage"],
      ["temp", "temperature"],
      ["power", "power"],
      ["coreClock", "coreClock"],
      ["memClock", "memClock"],
      ["fan", "fan"],
      ["limit", "limitRow"],
      ["vram", "vram"],
      ["shared", "sharedMem"],
    ],
    badges: [
      ["temp", "temperature"],
      ["usage", "usage"],
      ["power", "power"],
      ["vram", "vram"],
      ["none", "none"],
    ],
    // (a power row that also names the card's limit, "120 / 200 W", says more than the badge and stays: `inBadge`)
    badgeRows: { usage: "usage", temp: "temp", power: "power" },
    rowTips: { limit: "limitRowGpuTip" },
    charts: [
      ["usage", "usage"],
      ["temp", "temperature"],
      ["vram", "vram"],
      ["power", "power"],
      ["none", "none"],
    ],
  },
  npu: {
    rows: [
      ["model", "model"],
      ["usage", "usage"],
      ["memory", "npuMemory"],
      ["apps", "npuApps"],
    ],
    badges: [
      ["usage", "usage"],
      ["memory", "npuMemory"],
      ["none", "none"],
    ],
    badgeRows: { usage: "usage" },
    charts: [
      ["usage", "usage"],
      ["memory", "npuMemory"],
      ["none", "none"],
    ],
  },
  network: {
    rows: [
      ["adapter", "adapter"],
      ["ip", "ip"],
      ["linkSpeed", "linkSpeed"],
      ["totals", "netTotals"],
    ],
    badges: [
      ["rates", "netRates"],
      ["total", "netTotalRate"],
      ["today", "netToday"],
      ["link", "linkSpeed"],
      ["none", "none"],
    ],
    badgeRows: { link: "linkSpeed" },
    charts: [
      ["down", "download"],
      ["up", "upload"],
      ["total", "netTotalRate"],
      ["none", "none"],
    ],
  },
  disk: {
    rows: [
      ["tabs", "diskTabs"],
      ["drives", "drives"],
      ["active", "active"],
      ["read", "read"],
      ["write", "write"],
      ["temp", "temperature"],
      ["perDisk", "perDisk"],
      ["models", "diskModels"],
      ["health", "diskHealth"],
      ["throttle", "diskThrottle"],
    ],
    badges: [
      ["active", "active"],
      ["temp", "driveTemp"],
      ["none", "none"],
    ],
    badgeRows: { active: "active", temp: "temp" },
    // the health list names every drive's temperature and whether it slows down because of heat
    coveredBy: { temp: "health", throttle: "health" },
    rowTips: { throttle: "throttleRowTip" },
    charts: [
      ["active", "active"],
      ["read", "read"],
      ["write", "write"],
      ["none", "none"],
    ],
  },
  battery: {
    rows: [
      ["health", "health"],
      ["capacity", "energyLeft"],
      ["power", "power"],
      ["time", "timeLeft"],
      ["voltage", "voltage"],
      ["cycles", "cycles"],
      ["powerChart", "powerChart"],
      ["chargeChart", "chargeChart"],
    ],
    badges: [
      ["state", "power"],
      ["none", "none"],
    ],
  },
  wifi: {
    rows: [
      ["ssid", "ssid"],
      ["signal", "signal"],
      ["standard", "standard"],
      ["rate", "rate"],
    ],
    badges: [
      ["signal", "signal"],
      ["none", "none"],
    ],
  },
  ping: {
    rows: [
      ["chart", "detailChart"],
      ["stats", "pingStats"],
      ["ip", "ip"],
    ],
    badges: [
      ["avg", "pingAvg"],
      ["latest", "latest"],
      ["jitter", "jitter"],
      ["loss", "loss"],
      ["none", "none"],
    ],
  },
  processes: {
    rows: [
      ["tabs", "procTabs"],
      ["icons", "procIcons"],
      ["multi", "procMulti"],
    ],
    badges: [
      ["procs", "procCount"],
      ["threads", "threadCount"],
      ["none", "none"],
    ],
    picks: [
      {
        id: "tab",
        label: "pickTab",
        options: [
          ["cpu", "sortCpu"],
          ["mem", "sortMem"],
          ["disk", "sortDisk"],
          ["gpu", "sortGpu"],
          ["last", "lastUsed"],
        ],
      },
      {
        id: "length",
        label: "pickLength",
        options: [
          ["auto", "lenAuto"],
          ["3", "len3"],
          ["5", "len5"],
          ["10", "len10"],
        ],
      },
    ],
  },
  system: {
    rows: [
      ["os", "os"],
      ["build", "buildNo"],
      ["board", "board"],
      ["uptime", "uptimeFull"],
      ["procs", "procCount"],
      ["threads", "threadCount"],
      ["handles", "handles"],
    ],
    badges: [
      ["uptime", "uptimeFull"],
      ["none", "none"],
    ],
    badgeRows: { uptime: "uptime" },
  },
};

/** The row a header badge makes redundant (`DetailDef.badgeRows`), if any. `badge` is what the badge really shows
 *  (a tile whose chosen value can't be read shows another one instead). */
export function badgeRow(tile: string, badge: string): string | undefined {
  return DETAIL[tile]?.badgeRows?.[badge];
}

/**
 * Is `row` left out of the tile because the badge shows the same value? `saysMore`: the row adds something the
 * badge doesn't (the GPU's power row with the card's limit, "120 / 200 W") and stays.
 */
export function inBadge(tile: string, badge: string, row: string, saysMore = false): boolean {
  return !saysMore && badgeRow(tile, badge) === row;
}

/** The row that already shows `row`'s value (`DetailDef.coveredBy`), if any. */
export function coveredBy(tile: string, row: string): string | undefined {
  return DETAIL[tile]?.coveredBy?.[row];
}

/**
 * How a row's chip looks in Settings > Modules > Customize:
 * * "missing": this PC can't measure it (greyed out, the tooltip says why);
 * * "off": turned off;
 * * "badge": on, but the card leaves it out because the header badge shows the same value;
 * * "covered": on, but the card leaves it out because another row that is on shows it;
 * * "on": on the card (when there is something to show).
 */
export type RowChip = "missing" | "off" | "badge" | "covered" | "on";

export interface RowChipCtx {
  /** Why an option can't be shown on this PC (`caps.why`), falsy when it can. */
  why: (option: string) => unknown;
  /** Is the row switched on (`settings.shown`)? */
  shown: (row: string) => boolean;
  /** What the header badge really shows. */
  badge: string;
  /** The row says more than the badge (see `inBadge`). */
  saysMore?: (row: string) => boolean;
}

export function rowChip(tile: string, row: string, c: RowChipCtx): RowChip {
  if (c.why(row)) return "missing";
  if (!c.shown(row)) return "off";
  if (inBadge(tile, c.badge, row, c.saysMore?.(row) ?? false)) return "badge";
  const by = coveredBy(tile, row);
  if (by && c.shown(by) && !c.why(by)) return "covered";
  return "on";
}

/** A header badge / chart that can be switched from the tile itself (see `Caps.quick`). */
export interface QuickPick {
  options: { id: string; label: string }[];
  value: string;
  set: (id: string) => void;
  /** Tooltip of the button that opens the list. */
  tip: string;
  /** A last entry that takes this chart away (only offered while another one stays). */
  remove?: { label: string; run: () => void };
}

/** The charts a tile shows when nothing was chosen: the first option, unless that is "none". */
export function defaultCharts(tile: string): string[] {
  const first = DETAIL[tile]?.charts?.[0][0];
  return first && first !== "none" ? [first] : [];
}

/** A chart list as the tile knows it: known ids only, no "none", each once, in the user's order. */
export function cleanCharts(tile: string, ids: readonly unknown[]): string[] {
  const known = new Set((DETAIL[tile]?.charts ?? []).map(([id]) => id).filter((id) => id !== "none"));
  const out: string[] = [];
  for (const id of ids) if (typeof id === "string" && known.has(id) && !out.includes(id)) out.push(id);
  return out;
}

/** What to store for a chart list: `null` when it is the default (nothing to remember). */
export function storableCharts(tile: string, ids: readonly string[]): string[] | null {
  const list = cleanCharts(tile, ids);
  const def = defaultCharts(tile);
  return list.length === def.length && list.every((id, i) => id === def[i]) ? null : list;
}

/** `id` added at the end (unchanged when it is already there). */
export const addedChart = (ids: readonly string[], id: string): string[] => (ids.includes(id) ? [...ids] : [...ids, id]);

export const removedChart = (ids: readonly string[], id: string): string[] => ids.filter((x) => x !== id);

/** `id` moved `by` places (negative = earlier), kept inside the list. */
export function movedChart(ids: readonly string[], id: string, by: number): string[] {
  const from = ids.indexOf(id);
  const to = Math.min(ids.length - 1, Math.max(0, from + by));
  if (from < 0 || to === from) return [...ids];
  const out = ids.filter((x) => x !== id);
  out.splice(to, 0, id);
  return out;
}

/** `from` replaced by `to` in the same place; when `to` is on the list already, `from` just goes. */
export function replacedChart(ids: readonly string[], from: string, to: string): string[] {
  if (from === to) return [...ids];
  if (ids.includes(to)) return removedChart(ids, from);
  return ids.map((x) => (x === from ? to : x));
}

/** One tile's choices; `null` = the default (first option). */
export interface Detail {
  hide: string[];
  badge: string | null;
  /** The charts in the order they are shown; `null` = the default, `[]` = none at all. */
  charts: string[] | null;
  /** Pick id -> chosen option; only choices other than the default are stored. */
  picks?: Record<string, string>;
}

/** Keeps only what the definitions know (an old or hand-edited setting can't break a tile). */
export function cleanDetails(raw: unknown): Record<string, Detail> {
  const out: Record<string, Detail> = {};
  if (!raw || typeof raw !== "object") return out;
  for (const [id, def] of Object.entries(DETAIL)) {
    const d = (raw as Record<string, unknown>)[id] as Partial<Detail> | undefined;
    if (!d || typeof d !== "object") continue;
    const rows = def.rows.map(([r]) => r);
    const hide = Array.isArray(d.hide) ? d.hide.filter((r): r is string => typeof r === "string" && rows.includes(r)) : [];
    const pick = (v: unknown, opts?: [string, Key][]) =>
      typeof v === "string" && opts?.some(([o]) => o === v) ? v : null;
    const picks: Record<string, string> = {};
    for (const p of def.picks ?? []) {
      const v = (d.picks as Record<string, unknown> | undefined)?.[p.id];
      if (typeof v === "string" && v !== p.options[0][0] && p.options.some(([o]) => o === v)) picks[p.id] = v;
    }
    // Before several charts were possible one was stored as `chart` ("none" = no chart); `charts` replaced it.
    const legacy = pick((d as { chart?: unknown }).chart, def.charts);
    let stored = Array.isArray(d.charts) ? d.charts : legacy ? (legacy === "none" ? [] : [legacy]) : null;
    // The network tile's two charts were rows ("downChart" / "upChart") before it had a chart list: a hidden one
    // stays hidden (the list is only written when one was turned off; the new default is the download chart alone).
    const oldRows = Array.isArray(d.hide) ? d.hide : [];
    if (id === "network" && stored == null && (oldRows.includes("downChart") || oldRows.includes("upChart"))) {
      stored = [!oldRows.includes("downChart") && "down", !oldRows.includes("upChart") && "up"].filter(
        (c): c is string => !!c,
      );
    }
    const entry: Detail = {
      hide: [...new Set(hide)],
      badge: pick(d.badge, def.badges),
      charts: stored && def.charts ? storableCharts(id, stored) : null,
    };
    if (Object.keys(picks).length) entry.picks = picks;
    if (entry.hide.length || entry.badge || entry.charts || entry.picks) out[id] = entry;
  }
  return out;
}
