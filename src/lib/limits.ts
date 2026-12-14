/**
 * Why a part runs below its full speed right now, and the words for it (the CPU, GPU and Disk tiles).
 *
 * * CPU: Windows' processor power management (pdh.rs `CpuLimit`): "% Performance Limit" and its reasons.
 * * GPU: NVIDIA's driver (gpusensors.rs `nvml_limit_reasons`); other cards say nothing, and nothing is guessed.
 * * Disk: an NVMe drive slowing itself down to cool off (diskhealth.rs `mark_throttling`), or at its warning
 *   temperature.
 *
 * A line is only shown while something limits the part; nothing changes on screen otherwise.
 */
import type { Key } from "./i18n";

/** How far Windows lets the CPU run and why not further (pdh.rs `CpuLimit`). */
export interface CpuLimit {
  /** "% Performance Limit": the share of its full performance the CPU may use (100 = not limited). */
  pct: number;
  /** "Performance Limit Flags" as read. */
  flags: number;
  /** "thermal", "power", "dependency", "other" or "policy" (no flag: the power plan / battery); empty = not limited. */
  reasons: string[];
}

export interface Reason {
  /** Its short name on the tile. */
  label: Key;
  /** What it means, for the tooltip. */
  tip: Key;
}

/** The CPU's reasons. Microsoft documents no meaning for the flag bits of this counter: the names follow its
 *  processor power management's limit reasons, and the tooltip says where they come from. */
export const CPU_REASONS: Record<string, Reason> = {
  thermal: { label: "limHeat", tip: "limCpuHeatTip" },
  power: { label: "limPower", tip: "limCpuPowerTip" },
  dependency: { label: "limDependency", tip: "limDependencyTip" },
  other: { label: "limOther", tip: "limOtherTip" },
  policy: { label: "limPolicy", tip: "limPolicyTip" },
};

/** The GPU's reasons (NVML's clock event reasons that are a limit worth showing). */
export const GPU_REASONS: Record<string, Reason> = {
  power: { label: "limPower", tip: "limGpuPowerTip" },
  thermal: { label: "limHeat", tip: "limGpuHeatTip" },
  hwThermal: { label: "limHwHeat", tip: "limHwHeatTip" },
  hwSlowdown: { label: "limHwSlowdown", tip: "limHwSlowdownTip" },
  powerBrake: { label: "limPowerBrake", tip: "limPowerBrakeTip" },
};

/** Reasons that mean the hardware protects itself (heat, a brake): the line takes the warning colour. A power plan's
 *  cap or a card running at its power limit is normal work and stays in the normal colour. */
const PROTECTIVE = new Set(["thermal", "hwThermal", "hwSlowdown", "powerBrake"]);

export const limitTone = (reasons: readonly string[]): "warn" | undefined =>
  reasons.some((r) => PROTECTIVE.has(r)) ? "warn" : undefined;

/** The CPU limit worth a line: only while something limits it. */
export const cpuLimited = (l: CpuLimit | null | undefined): CpuLimit | null => (l && l.reasons.length ? l : null);

/** A card's reasons worth a line (known ones only), or null while nothing limits it / it can't say. */
export function gpuLimited(reasons: readonly string[] | null | undefined): string[] | null {
  const known = (reasons ?? []).filter((r) => r in GPU_REASONS);
  return known.length ? known : null;
}

/** "Heat · Power limit" (unknown ids are left out). */
export function reasonLabels(reasons: readonly string[], table: Record<string, Reason>, t: (k: Key) => string): string {
  return reasons
    .filter((r) => r in table)
    .map((r) => t(table[r].label))
    .join(" · ");
}

/** The CPU line's value: "85% · Heat". */
export function cpuLimitText(l: CpuLimit, t: (k: Key) => string, pc: (v: number) => string): string {
  return [pc(l.pct), reasonLabels(l.reasons, CPU_REASONS, t)].filter(Boolean).join(" · ");
}

/** A tooltip: what is happening, one line per reason, then where it is read from. */
export function limitTip(head: string, reasons: readonly string[], table: Record<string, Reason>, t: (k: Key) => string, source: Key): string {
  return [head, ...reasons.filter((r) => r in table).map((r) => t(table[r].tip)), t(source)].join("\n");
}

// ---- keeping a line on screen a moment longer

/** A limit that comes and goes every second (a card hovering at its power limit) would make the line, and with it the
 *  tile's height, flicker: a limit stays on screen this long after it ends. */
export const HOLD_MS = 4000;

export interface Held<T> {
  value: T;
  /** When it was last seen (ms). */
  at: number;
}

/** The limit to show at `now`: the current one, or the last one for `ms` after it ended. */
export function hold<T>(prev: Held<T> | null, cur: T | null, now: number, ms = HOLD_MS): Held<T> | null {
  if (cur != null) return { value: cur, at: now };
  return prev && now - prev.at >= 0 && now - prev.at < ms ? prev : null;
}

// ---- drives

/** What diskhealth.rs reports of an NVMe drive's thermal management (lifetime; fields missing in an older backend). */
/** An NVMe drive's lifetime heat figures; null: the drive doesn't report that one (diskhealth.rs `reported`,
 *  `tmt_time`: a short log, all ones, a placeholder); missing: an older backend. */
export interface TmtFields {
  warnTempMinutes?: number | null;
  critTempMinutes?: number | null;
  tmt1Count?: number | null;
  tmt2Count?: number | null;
  tmt1Secs?: number | null;
  tmt2Secs?: number | null;
}

export interface ThrottleRef {
  tempC: number | null;
  warnC: number | null;
  nvme: TmtFields | null;
  /** "heavy" / "light" / "none" since the previous health read; null = not known (yet). */
  throttle?: string | null;
}

/** "heavy" / "light": the drive slowed itself down because of heat since the previous read (30 s on screen); "hot":
 *  an NVMe drive at or above its own warning temperature, where drives start to do that. null: neither. */
export type DriveThrottle = "heavy" | "light" | "hot";

export function driveThrottle(h: ThrottleRef): DriveThrottle | null {
  if (h.throttle === "heavy" || h.throttle === "light") return h.throttle;
  if (h.nvme && h.tempC != null && h.warnC != null && h.tempC >= h.warnC) return "hot";
  return null;
}

export const THROTTLE_TEXT: Record<DriveThrottle, Key> = {
  heavy: "throttleHeavy",
  light: "throttleLight",
  hot: "throttleHot",
};

/** A span of seconds in the selected language's units: "45 s" / "5 min 55 s" / "18 h 12 min" / "3 d 4 h"; none at
 *  all is "0 min" (it sits next to minute counts). */
export function span(secs: number, u: { d: string; h: string; m: string; s: string }): string {
  const s = Math.max(0, Math.round(secs));
  if (s === 0) return `0 ${u.m}`;
  const d = Math.floor(s / 86400);
  const h = Math.floor((s % 86400) / 3600);
  const m = Math.floor((s % 3600) / 60);
  if (d > 0) return `${d} ${u.d} ${h} ${u.h}`;
  if (h > 0) return `${h} ${u.h} ${m} ${u.m}`;
  if (m > 0) return `${m} ${u.m}${s % 60 ? ` ${s % 60} ${u.s}` : ""}`;
  return `${s} ${u.s}`;
}

/** The lifetime lines of the health tooltip: how often and how long the drive slowed down because of heat (both
 *  levels together, then each), and how long it ran above its warning / critical temperature. Empty for a drive
 *  without these fields. */
export function tmtLines(
  n: TmtFields,
  t: (k: Key) => string,
  fmt: (secs: number) => string,
  count: (n: number) => string,
): string[] {
  const has = (v: number | null | undefined): v is number => typeof v === "number";
  const fill = (k: Key, a: string, b = "") => t(k).replace("{n}", a).replace("{m}", b);
  const part = (v: number | null | undefined, scale = 1) => (has(v) ? fmt(v * scale) : "—");
  const lines: string[] = [];
  if ([n.tmt1Count, n.tmt2Count, n.tmt1Secs, n.tmt2Secs].some(has)) {
    const total = [n.tmt1Secs, n.tmt2Secs].filter(has).reduce((a, b) => a + b, 0);
    const transitions = [n.tmt1Count, n.tmt2Count].filter(has).reduce((a, b) => a + b, 0);
    if (!transitions && !total) lines.push(t("tmtNone"));
    else if (transitions) lines.push(fill("tmtTotals", count(transitions), fmt(total)));
    // a drive that keeps the times but doesn't count the transitions
    else lines.push(fill("tmtTime", fmt(total)));
    if (total) lines.push(fill("tmtSplit", part(n.tmt1Secs), part(n.tmt2Secs)));
  }
  if (n.warnTempMinutes || n.critTempMinutes) {
    lines.push(fill("tempTime", part(n.warnTempMinutes, 60), part(n.critTempMinutes, 60)));
  }
  return lines;
}
