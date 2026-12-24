/**
 * Sensor support (Settings > General): values Windows does not give on every PC (the CPU temperature and power, a
 * graphics card's temperature, power, fan and clocks, drive temperatures, the motherboard's name) are read from
 * LibreHardwareMonitor while it runs (lhm.rs) and shown in the tiles they belong to, never next to a value Windows
 * gives (metrics.rs). PulseTray can set it up to run invisibly (lhmsetup.rs). Pure functions, checked by
 * tests/sensors.test.mjs.
 */
import type { Key } from "./i18n";

/** "off": switched off in Settings; "waiting": the first answer is still to come; "unavailable": it does not answer;
 *  "denied": it answers but refuses the password (PulseTray's own set-up needs a repair). */
export type SensorStatus = "off" | "waiting" | "unavailable" | "denied" | "ok";

/** Which set-up this PC has: PulseTray's invisible one ("service"), the visible one of earlier versions ("legacy"),
 *  or none of PulseTray's ("none": an LHM the user runs is read when it answers). */
export type SensorInstall = "none" | "legacy" | "service";

/** lhm.rs `Report`: the readings themselves are already in the tiles' values. */
export interface SensorReport {
  status: SensorStatus;
  install: SensorInstall;
  /** The motherboard's name when Windows has none. */
  board: string | null;
  /** The CPU's own limiters through Sensor Support's SMU helper (lhm.rs `Report::smu`): "missing" = a Ryzen 9000
   *  whose set-up predates the helper; "failed" (see `smuWhy`); "na", "stale", "unknown", "ok"; "" / absent while off
   *  or from an older backend. */
  smu?: string;
  /** Why the helper reads nothing ("failed"): "module", "pawnio", "refused", "cpu", "start". */
  smuWhy?: string;
  /** This PulseTray version set the helper up already: the update is not offered again until the next version. */
  smuTried?: boolean;
  /** PulseTray's own set-up of an earlier version keeps this laptop's graphics card awake (lhmsetup.rs). */
  gpuAwake?: boolean;
}

/** The line for a helper that reads nothing, by its reason. */
const SMU_WHY: Record<string, Key> = {
  module: "lhmSmuModule",
  pawnio: "lhmSmuPawnio",
  refused: "lhmSmuRefused",
  cpu: "lhmSmuCpu",
  start: "lhmSmuStart",
};

/** The port LibreHardwareMonitor's web server listens on unless the user changed it. */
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
export type LhmSetup = "reachable" | "legacy" | "service" | "missing";

/**
 * What switching "Sensor Support" on leads to: reading at once (PulseTray's set-up is there, or an LHM answers), or
 * the question first (download and set it up). Nothing is downloaded without that question being answered with yes.
 * Anything unexpected is a failure (the switch stays off).
 */
export function setupStep(state: unknown): "enable" | "install" | "fail" {
  return state === "reachable" || state === "legacy" || state === "service" ? "enable" : state === "missing" ? "install" : "fail";
}

/** The one message for a set-up or removal that did not work (the backend's short code -> a text). */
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
    case "driver":
      return "lhmErrDriver";
    case "unsupported":
      return "lhmErrUnsupported";
    default:
      return "lhmErrFailed";
  }
}

/** The tooltip saying which running tool a reading comes from (none for Windows' own sources). */
export function toolSourceKey(src: string | undefined): Key | undefined {
  return src === "afterburner" ? "srcAfterburner" : src === "hwinfo" ? "srcHwinfo" : src === "lhm" ? "srcLhm" : undefined;
}

/** What Settings says under the switch while it is on, and the one button that goes with it. */
export interface SensorLine {
  key: Key;
  /** "install": set it up; "migrate": switch the old visible set-up over; "repair": set PulseTray's up again;
   *  "update": the same set-up again, for the CPU's own limiters (the SMU helper). */
  action: "install" | "migrate" | "repair" | "update" | null;
  bad: boolean;
}

export function statusLine(r: SensorReport | null | undefined): SensorLine | null {
  if (!r || r.status === "off") return null;
  const install = r.install ?? "none";
  // the old visible set-up: whether it answers or not, the switch is what helps
  if (install === "legacy") return { key: "lhmLegacy", action: "migrate", bad: false };
  switch (r.status) {
    case "waiting":
      return { key: "lhmWaiting", action: null, bad: false };
    case "ok":
      // a laptop whose second graphics card can never sleep: before everything else, it empties the battery
      if (install === "service" && r.gpuAwake) return { key: "lhmGpuAwake", action: "update", bad: true };
      // PulseTray's own, set up before it could read a Ryzen 9000's own limiters: setting it up again adds that
      if (install === "service" && r.smu === "missing") return { key: "lhmUpdateLimits", action: "update", bad: false };
      // the helper is there but reads nothing: why, and the update once per PulseTray version
      if (install === "service" && r.smu === "failed") {
        return { key: SMU_WHY[r.smuWhy ?? ""] ?? "lhmSmuStart", action: r.smuTried ? null : "update", bad: false };
      }
      return { key: install === "service" ? "lhmRunning" : "lhmReadingOther", action: null, bad: false };
    case "denied":
      // PulseTray's own: set up again with a new password; somebody else's: nothing PulseTray may change
      return install === "service" ? { key: "lhmDenied", action: "repair", bad: true } : { key: "lhmDeniedOther", action: null, bad: true };
    default:
      return install === "service" ? { key: "lhmNotAnswering", action: "repair", bad: true } : { key: "lhmNotFound", action: "install", bad: true };
  }
}

/** The values each tile shows that sensor support can fill (caps.svelte.ts names them `tile.option`). */
export const OFFER_CAPS = {
  cpu: ["temp", "power"],
  gpu: ["temp", "power", "fan", "coreClock", "memClock"],
  disk: ["temp"],
} as const;
export type OfferTile = keyof typeof OFFER_CAPS;

/**
 * The small offer in a tile: "Install Sensor Support" where one of its values cannot be read (and the user shows
 * that value), "Switch to Invisible Mode" where the old visible set-up runs (the CPU tile only: one place is
 * enough), "Update" where PulseTray's own set-up keeps a laptop's graphics card awake (the GPU tile). Never while the feature is on and working, never after it was dismissed, never on a PC where everything
 * is read without it.
 */
export function offerKind(o: {
  tile: OfferTile;
  /** caps.missing: "tile.option" -> why. */
  missing: Record<string, unknown>;
  /** The tile shows this option (Settings > Modules > Customize). */
  shown: (option: string) => boolean;
  lhmOn: boolean;
  report: SensorReport | null | undefined;
  hidden: { install: boolean; migrate: boolean; awake?: boolean };
}): "install" | "migrate" | "update" | null {
  if (o.lhmOn) {
    if (o.tile === "gpu" && o.report?.install === "service" && o.report.gpuAwake && !o.hidden.awake) return "update";
    return o.tile === "cpu" && o.report?.install === "legacy" && !o.hidden.migrate ? "migrate" : null;
  }
  if (o.hidden.install) return null;
  const gap = OFFER_CAPS[o.tile].some((opt) => `${o.tile}.${opt}` in o.missing && o.shown(opt));
  return gap ? "install" : null;
}

/** The motherboard's name: Windows' own, or the one sensor support read where Windows has none. */
export function boardName(own: string | null | undefined, report: SensorReport | null | undefined): string {
  return own || (report?.status === "ok" ? report.board || "" : "");
}
