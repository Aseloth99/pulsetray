/**
 * "Why Is It Slow?" in words: turns the findings the backend measured (diagnose.rs) into sentences. No Svelte in here, so
 * tests/diagnose.test.mjs checks every kind of finding in both languages.
 */
import { dict, t, type Key, type Lang } from "./i18n";
import { bytes, num, percent, rate, size } from "./format";

export type Level = "bad" | "warn" | "info";

export type AppShare = {
  name: string;
  pids: number[];
  /** Its part: CPU / GPU %, bytes of memory or disk bytes per second, by the finding's id. */
  value: number;
  /** A part of Windows with a known task ("defender", "update" ...): explained, never offered for ending. */
  job: string | null;
  window: boolean;
};

export type Finding = { id: string; level: Level; value: number; of: number; what: string; apps: AppShare[] };

export type Report = {
  seconds: number;
  tsMs: number;
  /** Worst first. */
  findings: Finding[];
  cpu: number;
  memUsedPct: number;
  disk: number;
  gpu: number | null;
};

/** What the page can open in Windows' Settings for a finding (lib.rs `windows_page`). */
const PAGE: Record<string, "storage" | "power" | "update"> = { space: "storage", saver: "power", plan: "power", limited: "power", restart: "update" };
export const pageOf = (f: Finding) => PAGE[f.id];

const has = (key: string): key is Key => key in dict.en;
/** "4" / "1.5": without a decimal that says nothing. */
const short = (v: number, lang: Lang) => num(v, Math.abs(v - Math.round(v)) < 0.05 ? 0 : 1, lang);
export const cleanName = (n: string) => n.replace(/\.exe$/i, "");

/** Which of a finding's wordings fits: a plain busy drive reads differently from one that can't keep up. */
function variant(f: Finding): string {
  switch (f.id) {
    case "memory":
      return f.what === "paging" ? "memoryPaging" : "memory";
    case "cpu":
      return f.level === "bad" ? "cpuFull" : "cpu";
    case "disk":
      return f.level === "bad" ? "diskSlow" : "disk";
    case "heat":
      return f.value > 0 ? "heat" : "heatUnknown";
    case "app":
      return f.apps[0]?.window || f.apps[0]?.job ? "appBusy" : "appHidden";
    default:
      return f.id;
  }
}

export type Words = { title: string; detail: string; tip: string };

/** A finding as a title, a sentence with the numbers, and what helps ("" where nothing does). */
export function describe(f: Finding, lang: Lang): Words {
  const kind = variant(f);
  const app = f.apps[0];
  const fill: Record<string, string> = {
    app: app ? cleanName(app.name) : "",
    what: f.what,
    p: percent(f.of > 0 ? (f.value / f.of) * 100 : f.value, lang),
    n: short(f.value, lang),
  };
  if (["memory", "commit", "vram", "space"].includes(f.id)) {
    fill.a = size(f.value, lang);
    fill.b = size(f.of, lang);
  } else if (f.id === "disk") {
    fill.p = percent(f.value, lang);
    fill.ms = num(f.of, f.of < 10 ? 1 : 0, lang);
  } else if (f.id === "heat") {
    fill.t = `${f.value.toFixed(0)} °C`;
  } else if (f.id === "app") {
    fill.p = percent(app?.value ?? 0, lang);
  }
  const say = (key: string) => (has(key) ? t(lang, key).replace(/\{(\w+)\}/g, (m, k) => fill[k] ?? m) : "");
  let detail = say(`dg_${kind}_d`);
  if (f.id === "disk" && f.of > 0) detail += ` ${say("dg_diskWait")}`;
  if (f.id === "heat" && f.level === "bad") detail += ` ${say("dg_heatSlows")}`;
  // Heat is only read from a sensor here; the tip for a stuck app only fits one that does real damage.
  const tip = f.id === "app" && f.level === "info" ? "" : say(`dg_${kind}_t`);
  return { title: say(`dg_${kind}`), detail: detail.trim(), tip };
}

/** An app's number in a finding, in the finding's own unit. */
export function shareText(f: Finding, a: AppShare, lang: Lang): string {
  if (f.id === "memory") return bytes(a.value, 1, lang);
  if (f.id === "disk") return rate(a.value, lang);
  return percent(a.value, lang);
}

/** What stands under an app's name: the known task of a part of Windows, or that nothing of it is on the screen. */
export function appNote(a: AppShare, lang: Lang): string {
  if (a.job) return has(`dg_job_${a.job}`) ? t(lang, `dg_job_${a.job}` as Key) : "";
  return a.window ? "" : t(lang, "dg_noWindow");
}

/** Ending parts of Windows (or a virtual machine under its owner's feet) is never the advice; sync tools are the user's. */
export const canEnd = (a: AppShare) => a.job === null || a.job === "sync";

export type Verdict = { level: Level | "good"; title: string; text: string };

/** The line on top: the most likely reason, or honestly that nothing was found. */
export function verdict(r: Report, lang: Lang): Verdict {
  const worst = r.findings[0];
  if (!worst || worst.level === "info") {
    return { level: "good", title: t(lang, "dg_none"), text: t(lang, worst ? "dg_noneBut" : "dg_noneText") };
  }
  return {
    level: worst.level,
    title: t(lang, worst.level === "bad" ? "dg_found" : "dg_maybe"),
    text: describe(worst, lang).title,
  };
}

/** The report as plain text, to send to somebody who helps. */
export function reportText(r: Report, lang: Lang, version: string): string {
  const v = verdict(r, lang);
  const lines = [`PulseTray ${version} · ${t(lang, "diagnose")}`, `${v.title}: ${v.text}`, measuredLine(r, lang)];
  for (const f of r.findings) {
    const w = describe(f, lang);
    lines.push("", `- ${w.title}`, `  ${w.detail}`);
    for (const a of f.apps) {
      const note = appNote(a, lang);
      lines.push(`  · ${cleanName(a.name)}: ${shareText(f, a, lang)}${note ? ` (${note})` : ""}`);
    }
    if (w.tip) lines.push(`  → ${w.tip}`);
  }
  return lines.join("\n");
}

export function measuredLine(r: Report, lang: Lang): string {
  const parts = [`${t(lang, "cpu")} ${percent(r.cpu, lang)}`, `${t(lang, "memory")} ${percent(r.memUsedPct, lang)}`, `${t(lang, "disk")} ${percent(r.disk, lang)}`];
  if (r.gpu != null) parts.push(`${t(lang, "gpu")} ${percent(r.gpu, lang)}`);
  return parts.join(" · ");
}
