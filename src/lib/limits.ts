/**
 * Why a part runs below its full speed right now, and the words for it (the CPU, GPU and Disk tiles).
 *
 * * CPU: measured only (cpulimit.rs): an AMD Ryzen's own limiters (PPT, TDC, EDC, temperature) or the CPU's throttle
 *   status bits, as Sensor Support or HWiNFO read them; Windows' processor power management (pdh.rs `CpuLimit`) when
 *   it reports a limit. Nothing measured: no line, nothing guessed.
 * * GPU: what the driver reports: NVIDIA (NVML), AMD (ADL's throttler status), Intel (Level Zero); other cards say
 *   nothing, and nothing is guessed.
 * * Disk: an NVMe drive slowing itself down to cool off (diskhealth.rs `mark_throttling`), or at its warning
 *   temperature.
 *
 * Where a part's limit is measured the line is always there ("None" while nothing limits it), so the tile doesn't
 * grow and shrink with every heavy load; where it isn't, there is no line (Windows' own CPU limit and the drives'
 * slowdowns appear only while they happen).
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

/** The GPU's reasons (NVML's clock event reasons that are a limit worth showing; ADL's and Level Zero's map onto them). */
export const GPU_REASONS: Record<string, Reason> = {
  power: { label: "limPower", tip: "limGpuPowerTip" },
  current: { label: "limCurrent", tip: "limGpuCurrentTip" },
  thermal: { label: "limHeat", tip: "limGpuHeatTip" },
  voltage: { label: "limVoltage", tip: "limGpuVoltageTip" },
  hwThermal: { label: "limHwHeat", tip: "limHwHeatTip" },
  hwSlowdown: { label: "limHwSlowdown", tip: "limHwSlowdownTip" },
  powerBrake: { label: "limPowerBrake", tip: "limPowerBrakeTip" },
  dependency: { label: "limDependency", tip: "limGpuDependencyTip" },
};

/** Reasons that mean the hardware protects itself (heat, a brake): the line takes the warning colour. A power plan's
 *  cap or a card running at its power limit is normal work and stays in the normal colour. */
const PROTECTIVE = new Set(["thermal", "hwThermal", "hwSlowdown", "powerBrake"]);

export const limitTone = (reasons: readonly string[]): "warn" | undefined =>
  reasons.some((r) => PROTECTIVE.has(r)) ? "warn" : undefined;

/** The CPU limit worth a line: only while something limits it. */
export const cpuLimited = (l: CpuLimit | null | undefined): CpuLimit | null => (l && l.reasons.length ? l : null);

/** One measured limiter of the CPU (cpulimit.rs `Pair`): its value, its limit and the share of the limit used (%). A
 *  tool may give only the share. */
export interface LimiterPair {
  value: number | null;
  limit: number | null;
  pct: number;
}

/** The CPU's measured limiters (cpulimit.rs `Limiters`). */
export interface Limiters {
  /** Package power (W), sustained and peak current (A), temperature (°C). */
  ppt?: LimiterPair | null;
  tdc?: LimiterPair | null;
  edc?: LimiterPair | null;
  thm?: LimiterPair | null;
  powerFlag?: boolean;
  thermalFlag?: boolean;
  currentFlag?: boolean;
  /** "smu" (an AMD Ryzen's own limiters) / "msr" (throttle status bits). */
  source: string;
  /** "sensors" (Sensor Support's own SMU helper), "lhm" (Sensor Support's LibreHardwareMonitor) / "hwinfo". */
  origin: string;
}

/** What a sample says about the CPU's limit, measured only (cpulimit.rs). */
export interface CpuMeasured {
  /** "power", "current", "thermal", "os"; [] = the source shows no limit reached; null = nothing measures it. */
  cpuLimitReasons?: string[] | null;
  /** "smu" / "msr" / "os"; null with the reasons. */
  cpuLimitSource?: string | null;
  cpuLimiters?: Limiters | null;
}

/** The measured reasons the tile names (Windows' own, "os", is shown from its counters instead). */
export const CPU_MEASURED: Record<string, Reason> = {
  power: { label: "limAtPower", tip: "limCpuPowerMeasuredTip" },
  current: { label: "limAtCurrent", tip: "limCpuCurrentTip" },
  thermal: { label: "limAtHeat", tip: "limCpuHeatMeasuredTip" },
};

/** What the CPU tile's limit line shows. */
export interface CpuLimitView {
  /** The measured reasons other than Windows' ("power", "current", "thermal"); [] = none reached. */
  reasons: string[];
  /** "smu" / "msr": a tool measures the limiters, the line is always there; "os": only Windows' counters. */
  source: string;
  /** Windows' limit while it limits the CPU, else null. */
  os: CpuLimit | null;
  limiters: Limiters | null;
}

/** The CPU line: null when nothing measures the CPU's limit (no line at all, never a guess). */
export function cpuLimitView(os: CpuLimit | null | undefined, m: CpuMeasured): CpuLimitView | null {
  const r = m.cpuLimitReasons;
  const source = m.cpuLimitSource;
  if (r == null || !source) return null;
  const on = r.includes("os") ? cpuLimited(os) : null;
  if (source === "os" && !on) return null;
  return { reasons: r.filter((x) => x in CPU_MEASURED), source, os: on, limiters: m.cpuLimiters ?? null };
}

/** Is something limiting the CPU in this view (held on screen a moment, see `hold`)? */
export const cpuViewLimited = (v: CpuLimitView | null): boolean => !!v && (v.reasons.length > 0 || v.os != null);

/** Two views that read the same (the store keeps the old object then, nothing recomputes). */
export const sameCpuView = (a: CpuLimitView | null, b: CpuLimitView | null): boolean =>
  a === b || (!!a && !!b && JSON.stringify(a) === JSON.stringify(b));

const num = (v: number) => (Math.abs(v) >= 100 || Number.isInteger(v) ? String(Math.round(v)) : v.toFixed(1));

/** "PPT 87.6 / 88 W", or the share alone where the tool gives only that: "PPT 99%". */
function pairText(name: string, p: LimiterPair | null | undefined, unit: string, pc: (v: number) => string): string {
  if (!p) return "";
  if (p.value != null && p.limit != null) return `${name} ${num(p.value)} / ${num(p.limit)} ${unit}`;
  return `${name} ${pc(p.pct)}`;
}

/** The short form on the line: "PPT 88/88 W". */
function pairShort(name: string, p: LimiterPair | null | undefined, unit: string, pc: (v: number) => string): string {
  if (!p) return "";
  if (p.value != null && p.limit != null) return `${name} ${Math.round(p.value)}/${Math.round(p.limit)} ${unit}`;
  return `${name} ${pc(p.pct)}`;
}

/** The current limiter closer to its limit. */
const currentPair = (l: Limiters | null): ["TDC" | "EDC", LimiterPair] | null => {
  const tdc = l?.tdc ?? null;
  const edc = l?.edc ?? null;
  if (tdc && (!edc || tdc.pct >= edc.pct)) return ["TDC", tdc];
  return edc ? ["EDC", edc] : null;
};

/** The line's value: "At power limit · PPT 88/88 W", "At current limit · TDC 75/75 A", Windows' "85% · Heat", "None". */
export function cpuViewText(v: CpuLimitView, t: (k: Key) => string, pc: (v: number) => string): string {
  const parts: string[] = [];
  for (const r of v.reasons) {
    parts.push(t(CPU_MEASURED[r].label));
    if (r === "power") parts.push(pairShort("PPT", v.limiters?.ppt, "W", pc));
    if (r === "current") {
      const c = currentPair(v.limiters);
      if (c && c[1].pct >= 97) parts.push(pairShort(c[0], c[1], "A", pc));
    }
    if (r === "thermal" && v.limiters?.thm?.value != null && v.limiters.thm.limit != null) {
      parts.push(`${Math.round(v.limiters.thm.value)}/${Math.round(v.limiters.thm.limit)} °C`);
    }
  }
  if (v.os) parts.push(cpuLimitText(v.os, t, pc));
  const text = parts.filter(Boolean).join(" · ");
  return text || t("limNone");
}

/** The measured limiters in one line, like Ryzen Master: "PPT 87.6 / 88 W · TDC 61 / 75 A · EDC 90 / 150 A · Temperature 64 / 95 °C". */
export function limitersLine(l: Limiters | null, t: (k: Key) => string, pc: (v: number) => string): string {
  if (!l) return "";
  return [
    pairText("PPT", l.ppt, "W", pc),
    pairText("TDC", l.tdc, "A", pc),
    pairText("EDC", l.edc, "A", pc),
    pairText(t("temperature"), l.thm, "°C", pc),
  ]
    .filter(Boolean)
    .join(" · ");
}

/** Where the measured limit comes from (the tooltip's last line: measured, and by what). */
export function cpuSourceKey(v: CpuLimitView): Key | null {
  if (v.source === "smu") {
    const origin = v.limiters?.origin;
    return origin === "hwinfo" ? "limSrcSmuHwinfo" : origin === "sensors" ? "limSrcSmuSensors" : "limSrcSmuLhm";
  }
  if (v.source === "msr") return "limSrcMsr";
  return null;
}

/** The tooltip: what is reached (or that nothing is), the limiters' values and limits, Windows' limit, the source. */
export function cpuViewTip(v: CpuLimitView, t: (k: Key) => string, pc: (v: number) => string): string {
  const lines: string[] = v.reasons.map((r) => t(CPU_MEASURED[r].tip));
  if (!v.reasons.length && !v.os) lines.push(t("limCpuNone"));
  const values = limitersLine(v.limiters, t, pc);
  if (values) lines.push(values);
  if (v.os) lines.push(limitTip(t("cpuLimitHead").replace("{n}", pc(v.os.pct)), v.os.reasons, CPU_REASONS, t, "limCpuSource"));
  const src = cpuSourceKey(v);
  if (src) lines.push(t(src));
  return lines.join("\n");
}

/** Heat (measured or Windows') takes the warning colour; a power or current limit is normal work. */
export const cpuViewTone = (v: CpuLimitView): "warn" | undefined => limitTone([...v.reasons, ...(v.os?.reasons ?? [])]);

/** Which driver interface a card's reasons come from, for the tooltip's source line. */
export function gpuSourceKey(name: string): Key {
  const n = name.toLowerCase();
  if (n.includes("nvidia")) return "limGpuSource";
  if (n.includes("radeon") || n.startsWith("amd") || n.includes(" amd ")) return "limGpuSourceAmd";
  if (n.includes("intel")) return "limGpuSourceIntel";
  return "limGpuSource";
}

/** A card's line: its reasons while limited, [] ("None") while its driver says nothing limits it, null when the driver
 *  doesn't say (no line). `held`: the reasons kept on screen a moment after they ended. */
export function gpuLine(held: string[] | null, reasons: readonly string[] | null | undefined): string[] | null {
  if (held) return held;
  return reasons == null ? null : [];
}

/** The card line's value: "Power limit · Heat", or "None". */
export const gpuLineText = (reasons: readonly string[], t: (k: Key) => string): string =>
  reasonLabels(reasons, GPU_REASONS, t) || t("limNone");

/** The card line's tooltip. */
export function gpuLineTip(reasons: readonly string[], name: string, t: (k: Key) => string): string {
  const known = reasons.filter((r) => r in GPU_REASONS);
  if (!known.length) return [t("limGpuNone"), t(gpuSourceKey(name))].join("\n");
  return limitTip(t("gpuLimitHead"), known, GPU_REASONS, t, gpuSourceKey(name));
}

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
