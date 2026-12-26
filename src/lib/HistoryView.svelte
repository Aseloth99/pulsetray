<script lang="ts">
  /** The History page: the last 6 hours, 24 hours, 7 or 30 days from the minutes PulseTray keeps on disk (longhist.rs).
   *  One pointer for all charts: the same moment everywhere, with who used the most then. */
  import { invoke } from "@tauri-apps/api/core";
  import { onMount } from "svelte";
  import { slide } from "svelte/transition";
  import LongChart, { type LongLine } from "./LongChart.svelte";
  import MomentList from "./MomentList.svelte";
  import { niceTop } from "./Spark.svelte";
  import type { Key } from "./i18n";
  import { bytes, rate } from "./format";
  import { ms } from "./motion.svelte";
  import { settings } from "./settings.svelte";
  import { pc, spanText, tr } from "./tr";
  import { HIST_RANGES, blanks, ceiling, recorded, slotAt, slotOfTime, spaced, ticks, type HistRange, type HistView, type Measure } from "./longhist";

  const RANGE: Record<HistRange, Key> = { "6h": "hist6h", "24h": "hist24h", "7d": "hist7d", "30d": "hist30d" };

  let range = $state<HistRange>("24h");
  let view = $state.raw<HistView | null>(null);
  let failed = $state(false);
  let width = $state(0);
  let hover = $state<number | null>(null);

  /** The clicked moment: its time (the charts move on), and the chart whose card the list opens under. */
  let picked = $state.raw<{ from: number; to: number; chart: string } | null>(null);
  const pin = $derived(view && picked ? slotOfTime(view, picked.from) : null);

  let asked = 0;
  async function load() {
    const n = ++asked;
    const wanted = range;
    const got = await invoke<HistView>("long_history", { range: wanted, offsetMin: -new Date().getTimezoneOffset() }).catch(() => null);
    if (n !== asked) return;
    failed = got === null;
    if (got) view = got;
  }
  function choose(r: HistRange) {
    if (r === range) return;
    range = r;
    hover = null;
    picked = null;
    load();
  }
  onMount(() => {
    load();
    // a new point comes once a minute
    const timer = setInterval(() => document.visibilityState === "visible" && load(), 60_000);
    return () => {
      asked++;
      clearInterval(timer);
    };
  });

  const loc = $derived(settings.lang === "tr" ? "tr-TR" : "en-GB");
  const clock = (t: number) => new Date(t).toLocaleTimeString(loc, { hour: "2-digit", minute: "2-digit" });
  const day = (t: number) => new Date(t).toLocaleDateString(loc, { day: "numeric", month: "short" });
  /** A moment in the range on screen: the clock alone while it is unmistakable, else with its day. */
  const when = (t: number) => (range === "6h" ? clock(t) : range === "24h" && new Date(t).getDate() === new Date().getDate() ? clock(t) : `${day(t)} ${clock(t)}`);
  const label = (t: number) =>
    range === "6h" || range === "24h" ? clock(t) : range === "7d" ? new Date(t).toLocaleDateString(loc, { weekday: "short" }) : day(t);

  const holes = $derived(view ? blanks(view) : []);
  const marks = $derived(view && width ? spaced(ticks(view, range), 46 / width).map((t) => ({ x: t.x, text: label(t.t) })) : []);
  const total = $derived(view ? recorded(view) : 0);

  const deg = (v: number) => `${Math.round(v)} °C`;
  const watt = (v: number) => `${v < 10 ? v.toFixed(1) : Math.round(v)} W`;

  interface Part {
    key: Measure;
    name: string;
    color: string;
  }
  interface Chart {
    id: string;
    title: string;
    parts: Part[];
    fmt: (v: number) => string;
    /** Fixed ceiling (percentages), else it follows the data; `bytes`: rounded within KB / MB / GB. */
    top?: number;
    bytes?: boolean;
    /** One measure: its average filled, its highest values as a thin line. */
    who?: "cpu" | "ram" | "gpu";
  }
  const all = $derived<Chart[]>([
    { id: "cpu", title: tr("cpu"), parts: [{ key: "cpu", name: tr("usage"), color: "var(--cpu)" }], fmt: pc, top: 100, who: "cpu" },
    { id: "ram", title: tr("memory"), parts: [{ key: "ram", name: "RAM", color: "var(--mem)" }], fmt: pc, top: 100, who: "ram" },
    { id: "gpu", title: tr("gpu"), parts: [{ key: "gpu", name: tr("usage"), color: "var(--gpu)" }], fmt: pc, top: 100, who: "gpu" },
    {
      id: "temp",
      title: tr("temperature"),
      parts: [
        { key: "cpuTemp", name: tr("cpu"), color: "var(--cpu)" },
        { key: "gpuTemp", name: tr("gpu"), color: "var(--gpu)" },
      ],
      fmt: deg,
      top: 100,
    },
    {
      id: "net",
      title: tr("network"),
      parts: [
        { key: "down", name: tr("download"), color: "var(--net)" },
        { key: "up", name: tr("upload"), color: "var(--disk)" },
      ],
      fmt: rate,
      bytes: true,
    },
    {
      id: "disk",
      title: tr("disk"),
      parts: [
        { key: "read", name: tr("read"), color: "var(--disk)" },
        { key: "write", name: tr("write"), color: "var(--mem)" },
      ],
      fmt: rate,
      bytes: true,
    },
    {
      id: "power",
      title: tr("power"),
      parts: [
        { key: "cpuPower", name: tr("cpu"), color: "var(--cpu)" },
        { key: "gpuPower", name: tr("gpu"), color: "var(--gpu)" },
      ],
      fmt: watt,
    },
    { id: "battery", title: tr("battery"), parts: [{ key: "battery", name: tr("charge"), color: "var(--bat)" }], fmt: pc, top: 100 },
  ]);
  /** Only what this PC measured in the range. */
  const charts = $derived(
    view === null
      ? []
      : all
          .map((c) => ({ ...c, parts: c.parts.filter((p) => view!.series[p.key]) }))
          .filter((c) => c.parts.length > 0)
          .map((c) => {
            const own = c.parts.map((p) => view!.series[p.key]!);
            const single = c.parts.length === 1;
            const top = c.top ?? niceTop(Math.max(1, ceiling(...own.map((s) => s.avg)) * 1.05), c.bytes);
            const lines: LongLine[] = c.parts.map((p, i) => ({ avg: own[i].avg, peak: single && c.id !== "battery" ? own[i].max : undefined, color: p.color, area: single }));
            return { ...c, top, lines, single };
          }),
  );
  type Shown = (typeof charts)[number];
  const clean = (n: string) => n.replace(/\.exe$/i, "");

  /** What a chart's header says about the pointed moment, or about the highest value of the range without one. */
  function readout(c: Shown): string {
    if (!view) return "";
    if (hover !== null) {
      const values = c.parts.flatMap((p) => {
        const s = view!.series[p.key]!;
        const v = s.avg[hover!];
        if (v == null) return [];
        const max = s.max[hover!];
        const peak = c.single && c.id !== "battery" && max != null && c.fmt(max) !== c.fmt(v) ? ` (${tr("histMax")} ${c.fmt(max)})` : "";
        return [`${c.single ? "" : `${p.name} `}${c.fmt(v)}${peak}`];
      });
      const top = c.who ? view.tops[c.who]?.[hover] : null;
      if (top) values.push(`${clean(top.name)} ${c.who === "ram" ? bytes(top.value) : c.fmt(top.value)}`);
      return values.join(" · ");
    }
    if (c.id === "battery") return "";
    const best = c.parts
      .map((p) => ({ p, k: view!.peaks[p.key] }))
      .filter((x) => x.k)
      .sort((a, b) => b.k!.value - a.k!.value)[0];
    if (!best?.k || best.k.value <= 0) return "";
    const who = best.k.app ? ` · ${clean(best.k.app)}` : "";
    return `${tr("histPeak")}: ${c.single ? "" : `${best.p.name} `}${c.fmt(best.k.value)} · ${when(best.k.t)}${who}`;
  }
  const spell = (from: number, to: number) => (to - from > 60_000 ? `${when(from)}–${clock(to)}` : when(from));
  const moment = $derived(view && hover !== null ? spell(view.start + hover * view.step, view.start + (hover + 1) * view.step) : "");
  function point(x: number | null) {
    hover = x === null || !view ? null : slotAt(view, x);
  }
  /** The list of a slot, under the chart it was picked on; the same slot again closes it. */
  function pick(chart: string, slot: number | null) {
    if (!view || slot === null) return;
    const from = view.start + slot * view.step;
    picked = pin === slot && picked?.chart === chart ? null : { from, to: from + view.step, chart };
  }
  // Capture phase: Escape closes the list first, the next one leaves the page.
  $effect(() => {
    if (pin === null) return;
    const onEscape = (e: KeyboardEvent) => {
      if (e.key !== "Escape") return;
      e.stopImmediatePropagation();
      e.preventDefault();
      picked = null;
    };
    window.addEventListener("keydown", onEscape, true);
    return () => window.removeEventListener("keydown", onEscape, true);
  });
  function onKey(e: KeyboardEvent) {
    if (e.key === "Enter" && hover !== null && charts.length && !(e.target as HTMLElement | null)?.closest?.("input, button")) {
      e.preventDefault();
      pick(picked?.chart ?? charts[0].id, hover);
      return;
    }
    if (!view || (e.key !== "ArrowLeft" && e.key !== "ArrowRight")) return;
    if ((e.target as HTMLElement | null)?.closest?.("input, .seg")) return;
    e.preventDefault();
    const n = view.minutes.length;
    const step = e.key === "ArrowLeft" ? -1 : 1;
    for (let i = (hover ?? (step < 0 ? n : -1)) + step; i >= 0 && i < n; i += step) {
      if (view.minutes[i] > 0) {
        hover = i;
        return;
      }
    }
  }
</script>

<svelte:window onkeydown={onKey} />

<div class="bar">
  <div class="seg" role="group" aria-label={tr("histTitle")}>
    {#each HIST_RANGES as r (r)}
      <button class:on={range === r} aria-pressed={range === r} onclick={() => choose(r)}>{tr(RANGE[r])}</button>
    {/each}
  </div>
  <span class="sub moment" aria-live="polite">
    {#if moment}<b>{moment}</b>{:else if total}{tr("histRecorded").replace("{t}", spanText(total * 60))}{/if}
  </span>
</div>
{#if total}<p class="sub hint">{tr("histPick")}</p>{/if}

{#if !settings.keepHistory}
  <section class="card off">
    <p class="sub">{tr("histOff")}</p>
    <button
      class="small-btn"
      onclick={() => {
        settings.keepHistory = true;
        settings.save();
      }}>{tr("histTurnOn")}</button
    >
  </section>
{/if}

{#if failed}
  <section class="card"><p class="sub">{tr("histFailed")}</p></section>
{:else if view && total === 0}
  <section class="card"><p class="sub">{tr(view.oldest === null ? "histNone" : "histNothingHere")}</p></section>
{:else if view}
  <div class="charts" bind:clientWidth={width}>
    {#each charts as c (c.id)}
      <section class="card">
        <header>
          <h3>{c.title}</h3>
          <span class="keys">
            {#if c.single}
              {#if c.id !== "battery"}
                <span><i style="background:{c.parts[0].color}"></i>{tr("histAvg")}</span>
                <span><i class="thin" style="background:{c.parts[0].color}"></i>{tr("histMax")}</span>
              {/if}
            {:else}
              {#each c.parts as p (p.key)}<span><i style="background:{p.color}"></i>{p.name}</span>{/each}
            {/if}
          </span>
        </header>
        <p class="read" class:live={hover !== null}>{readout(c) || " "}</p>
        <LongChart lines={c.lines} top={c.top} scale={c.fmt(c.top)} blanks={holes} blankTip={tr("histBlank")} ticks={marks} {hover} {pin} label="{c.title}, {tr(RANGE[range])}. {readout(c)}" onhover={point} onpick={(x) => pick(c.id, slotAt(view!, x))} />
        {#if picked && pin !== null && picked.chart === c.id}
          <div class="under" transition:slide={{ duration: ms(180) }}>
            <MomentList from={picked.from} to={picked.to} when={spell(picked.from, picked.to)} {clock} first={c.id} recorded={view.minutes[pin]} onclose={() => (picked = null)} />
          </div>
        {/if}
      </section>
    {/each}
  </div>
  <p class="sub foot">{tr("histLocal")}</p>
{/if}

<style>
  .bar {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    justify-content: space-between;
    gap: 8px 12px;
  }
  .moment {
    font-variant-numeric: tabular-nums;
  }
  .moment b {
    color: var(--text);
    font-weight: 650;
  }
  .seg {
    display: flex;
    flex-wrap: wrap;
    padding: 3px;
    border-radius: 12px;
    box-shadow: var(--inset-sm);
    gap: 2px;
  }
  .seg button {
    padding: 5px 11px;
    border-radius: 9px;
    font-size: 12px;
    color: var(--muted);
    white-space: nowrap;
  }
  .seg button.on {
    box-shadow: var(--raised-sm);
    color: var(--text);
    font-weight: 600;
  }
  .charts {
    display: flex;
    flex-direction: column;
    gap: 14px;
  }
  .card {
    background: var(--bg);
    border-radius: 20px;
    box-shadow: var(--raised);
    padding: 12px 14px 10px;
    display: flex;
    flex-direction: column;
    gap: 2px;
  }
  .card.off {
    flex-direction: row;
    align-items: center;
    justify-content: space-between;
    gap: 12px;
    padding: 11px 14px;
  }
  header {
    display: flex;
    align-items: baseline;
    justify-content: space-between;
    gap: 10px;
  }
  h3 {
    font-size: 12.5px;
    font-weight: 650;
  }
  .keys {
    display: flex;
    gap: 10px;
    font-size: 10.5px;
    color: var(--muted);
  }
  .keys span {
    display: inline-flex;
    align-items: center;
    gap: 5px;
    white-space: nowrap;
  }
  .keys i {
    width: 10px;
    height: 4px;
    border-radius: 2px;
  }
  .keys i.thin {
    height: 1.5px;
    opacity: 0.6;
  }
  /* one line, always there: the chart must not jump when the pointer comes */
  .read {
    font-size: 11.5px;
    line-height: 16px;
    min-height: 16px;
    color: var(--muted);
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
    font-variant-numeric: tabular-nums;
  }
  .read.live {
    color: var(--text);
  }
  .under {
    padding: 8px 0 4px;
  }
  .hint {
    font-size: 11.5px;
    margin-top: -4px;
  }
  .foot {
    text-align: center;
    font-size: 11px;
  }
</style>
