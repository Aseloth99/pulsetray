/**
 * Temperatures and fans (the Temperatures tile): what the app reads by itself (CPU, GPU, drives) together with what
 * LibreHardwareMonitor adds while it is running (the real CPU temperature where Windows has none, motherboard
 * sensors, fan speeds; see lhm.rs). Pure functions, checked by tests/sensors.test.mjs.
 */
import type { Key } from "./i18n";
import { shortName, pctText } from "./format";
import { gpuLabels } from "./gpus";

export interface LhmTemp {
  name: string;
  /** The hardware the sensor sits on (the motherboard's name, say). */
  group: string;
  tempC: number;
}

export interface LhmFan {
  name: string;
  group: string;
  rpm: number;
}

export interface LhmGpu {
  name: string;
  tempC: number | null;
  hotSpotC: number | null;
  fanRpm: number | null;
  /** The adapter of `Metrics.gpus` this is (its readings are already filled in there); null = none matched. */
  luid: string | null;
}

/** "off": switched off in Settings; "waiting": the first answer is still to come; "unavailable": it does not answer. */
export type SensorStatus = "off" | "waiting" | "unavailable" | "ok";

/** lhm.rs `Report`. */
export interface SensorReport {
  status: SensorStatus;
  cpuTempC: number | null;
  gpus: LhmGpu[];
  board: LhmTemp[];
  drives: LhmTemp[];
  fans: LhmFan[];
}

/** The port LibreHardwareMonitor's Remote Web Server listens on unless the user changed it there. */
export const LHM_DEFAULT_PORT = 8085;

/** A stored port worth keeping; anything else is the default. */
export function cleanPort(v: unknown): number {
  return typeof v === "number" && Number.isInteger(v) && v >= 1 && v <= 65535 ? v : LHM_DEFAULT_PORT;
}

/** What was typed into the port box: a port, or null when it is none (the box then goes back to the old one). */
export function parsePort(text: string): number | null {
  const t = text.trim();
  if (!/^\d{1,5}$/.test(t)) return null;
  const n = Number(t);
  return n >= 1 && n <= 65535 ? n : null;
}

/** What switching the feature on finds (lhmsetup.rs `Setup`). */
export type LhmSetup = "reachable" | "installed" | "missing";

/**
 * What switching "Temperature and Fan Sensors" on leads to: reading at once (LibreHardwareMonitor answers), or a
 * question first: start the installed program, or download and set it up. Nothing is started or downloaded
 * without that question being answered with yes. Anything unexpected is a failure (the switch stays off).
 */
export function setupStep(state: unknown): "enable" | "start" | "install" | "fail" {
  return state === "reachable" ? "enable" : state === "installed" ? "start" : state === "missing" ? "install" : "fail";
}

/** The one message for a set-up or start that did not work (the backend's short code -> a text). */
export function setupErrorKey(code: unknown): Key {
  switch (code) {
    case "network":
      return "lhmErrNetwork";
    case "checksum":
      return "lhmErrChecksum";
    case "exists":
      return "lhmErrExists";
    case "declined":
      return "lhmErrDeclined";
    case "launch":
      return "lhmErrLaunch";
    default:
      return "lhmErrFailed";
  }
}

/** The tooltip saying which running tool a CPU reading comes from (none for Windows' own sources). */
export function toolSourceKey(src: string | undefined): Key | undefined {
  return src === "afterburner" ? "srcAfterburner" : src === "hwinfo" ? "srcHwinfo" : src === "lhm" ? "srcLhm" : undefined;
}

export type Tone = "" | "warn" | "bad";

export interface TempRow {
  id: string;
  label: string;
  /** Tooltip: the full name, the hardware it sits on. */
  tip: string;
  tempC: number;
  tone: Tone;
}

export interface FanRow {
  id: string;
  label: string;
  tip: string;
  /** One of the two is set: LibreHardwareMonitor and some drivers give the speed, NVIDIA's own interface a share. */
  rpm: number | null;
  pct: number | null;
}

export interface SensorView {
  cpu: TempRow | null;
  gpus: TempRow[];
  board: TempRow[];
  drives: TempRow[];
  fans: FanRow[];
  /** The hottest of CPU and GPUs, or of the other temperatures where there is neither (the tile's badge and its big number). */
  hottest: TempRow | null;
  /** LibreHardwareMonitor is wanted but does not answer: the tile says so in one quiet line. */
  missing: boolean;
  /** Nothing at all to show. */
  empty: boolean;
}

/** What the view needs of a sample (`Metrics`) and of the hardware facts. */
export interface SensorSource {
  cpuTempC: number | null;
  gpus: { luid: string; name: string; sensors: { tempC: number | null; fanRpm: number | null; fanPct: number | null } }[];
  diskHealth?: { index: number; tempC: number | null; warnC: number | null; critC: number | null }[];
  sensors?: SensorReport | null;
}

export interface SensorNames {
  cpu: string;
  gpu: string;
  /** In front of a drive's number when its model is not known. */
  drive: string;
  hotSpot: string;
}

const tone = (t: number, warn: number, bad: number): Tone => (t >= bad ? "bad" : t >= warn ? "warn" : "");
const degrees = (t: number) => `${t.toFixed(0)} °C`;

/**
 * Everything the Temperatures tile shows. The app's own readings come first and stay when LibreHardwareMonitor is
 * not running; it only adds what the app cannot read (and has already filled the CPU / GPU gaps in the sample).
 */
export function sensorView(m: SensorSource, drives: { index?: number | null; model: string }[], names: SensorNames): SensorView {
  const report = m.sensors ?? null;
  const lhm = report?.status === "ok" ? report : null;

  // the same limits as the CPU and GPU tiles' badges
  const cpu: TempRow | null =
    m.cpuTempC == null ? null : { id: "cpu", label: names.cpu, tip: "", tempC: m.cpuTempC, tone: tone(m.cpuTempC, 80, 92) };

  const labels = m.gpus.length > 1 ? gpuLabels(m.gpus) : m.gpus.map(() => names.gpu);
  const gpus: TempRow[] = [];
  m.gpus.forEach((g, i) => {
    const t = g.sensors.tempC;
    if (t == null) return;
    const spot = lhm?.gpus.find((x) => x.luid === g.luid)?.hotSpotC;
    const tip = spot != null ? `${g.name}\n${names.hotSpot}: ${degrees(spot)}` : g.name;
    gpus.push({ id: `gpu:${g.luid}`, label: labels[i], tip, tempC: t, tone: tone(t, 80, 90) });
  });
  // Cards LibreHardwareMonitor reads that could not be tied to one of the app's: a card the app does not list, or
  // identical cards (which is which cannot be told, so they keep their own name). Of identical cards only as many
  // are added as the app has no temperature for: the same card must not be listed twice.
  const same = (a: string, b: string) => shortName(a).toLowerCase() === shortName(b).toLowerCase();
  const loose = (lhm?.gpus ?? [])
    .map((g, i) => ({ g, i }))
    .filter(({ g }) => g.tempC != null && !m.gpus.some((x) => x.luid === g.luid));
  loose.forEach(({ g, i }) => {
    const mine = m.gpus.filter((x) => same(x.name, g.name));
    const theirs = loose.filter((o) => same(o.g.name, g.name));
    const pos = theirs.findIndex((o) => o.i === i);
    // as many such cards on both sides: card by card (both lists usually follow the adapters' order); else by count
    const listed =
      mine.length === theirs.length ? mine[pos].sensors.tempC != null : pos < mine.filter((x) => x.sensors.tempC != null).length;
    if (listed) return;
    const t = g.tempC as number;
    gpus.push({ id: `lhm-gpu:${i}`, label: shortName(g.name) || names.gpu, tip: g.name, tempC: t, tone: tone(t, 80, 90) });
  });

  // Motherboard sensors are shown as they are read, never marked: what each one sits on and what is too warm for
  // it differs from board to board, and an input nothing is connected to can read a steady 80 °C.
  const board: TempRow[] = (lhm?.board ?? []).map((s, i) => ({ id: `board:${i}`, label: s.name, tip: s.group, tempC: s.tempC, tone: "" }));

  // the drives' own readings (no admin rights needed, with each drive's own limits); LibreHardwareMonitor's only
  // where Windows gave none
  const own: TempRow[] = [];
  for (const h of m.diskHealth ?? []) {
    if (h.tempC == null) continue;
    const model = drives.find((d) => d.index === h.index)?.model || `${names.drive} ${h.index}`;
    const t = h.tempC;
    own.push({
      id: `drive:${h.index}`,
      label: model,
      tip: model,
      tempC: t,
      tone: h.critC != null && t >= h.critC ? "bad" : h.warnC != null && t >= h.warnC ? "warn" : "",
    });
  }
  const driveRows: TempRow[] = own.length
    ? own
    : (lhm?.drives ?? []).map((s, i) => ({ id: `lhm-drive:${i}`, label: s.name, tip: s.name, tempC: s.tempC, tone: tone(s.tempC, 60, 70) }));

  let fans: FanRow[] = (lhm?.fans ?? []).map((f, i) => ({ id: `fan:${i}`, label: f.name, tip: f.group, rpm: f.rpm, pct: null }));
  if (!fans.length) {
    // without LibreHardwareMonitor the graphics card's fan is the only one a driver tells about
    fans = m.gpus.flatMap((g, i) => {
      const { fanRpm, fanPct } = g.sensors;
      if (fanRpm == null && fanPct == null) return [];
      return [{ id: `gpu-fan:${g.luid}`, label: labels[i], tip: g.name, rpm: fanRpm, pct: fanRpm == null ? fanPct : null }];
    });
  }

  const temps = [...(cpu ? [cpu] : []), ...gpus, ...board, ...driveRows];
  const top = (rows: TempRow[]) => rows.reduce<TempRow | null>((best, r) => (!best || r.tempC > best.tempC ? r : best), null);
  // the CPU and the graphics cards are what "how hot is the PC" means; the rest only where there is neither
  const hottest = top([...(cpu ? [cpu] : []), ...gpus]) ?? top(temps);
  return {
    cpu,
    gpus,
    board,
    drives: driveRows,
    fans,
    hottest,
    missing: report?.status === "unavailable",
    empty: temps.length === 0 && fans.length === 0,
  };
}

/** "1200 rpm", `stopped` for a fan that stands still (a resting graphics card), or "45%" where only the share is known
 *  ("%45" in Turkish). */
export function fanText(f: Pick<FanRow, "rpm" | "pct">, stopped: string, lang: string = "en"): string {
  if (f.rpm != null) return f.rpm > 0 ? `${f.rpm} rpm` : stopped;
  return f.pct != null ? pctText(f.pct, lang) : "";
}

/**
 * The classic (small) tile: the hottest reading is the big number; below it the next temperatures, hottest first,
 * and the fastest fan. `max` rows in all.
 */
export function classicRows(v: SensorView, max = 3): { temps: TempRow[]; fan: FanRow | null } {
  const fan = v.fans.reduce<FanRow | null>((best, f) => (!best || (f.rpm ?? f.pct ?? 0) > (best.rpm ?? best.pct ?? 0) ? f : best), null);
  const rest = [...(v.cpu ? [v.cpu] : []), ...v.gpus, ...v.board, ...v.drives]
    .filter((r) => r !== v.hottest)
    .sort((a, b) => b.tempC - a.tempC);
  return { temps: rest.slice(0, Math.max(0, max - (fan ? 1 : 0))), fan };
}
