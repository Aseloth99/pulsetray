<script lang="ts">
  /** An opened row of the Apps page: what the app is, its load over the last minutes, its processes (appdetail.rs). */
  import { invoke } from "@tauri-apps/api/core";
  import { untrack } from "svelte";
  import Icon from "./Icon.svelte";
  import Spark from "./Spark.svelte";
  import { apps } from "./apps.svelte";
  import { shortCommand, type AppRow } from "./applist";
  import type { Connection } from "./connections";
  import { bytes } from "./format";
  import { settings } from "./settings.svelte";
  import { tip } from "./tipstate.svelte";
  import { pcText, spanText, tr } from "./tr";

  interface One {
    pid: number;
    mem: number;
    cpuSecs: number;
    threads: number;
    started: number | null;
    parent: string;
    command: string | null;
  }
  interface Detail {
    path: string | null;
    description: string;
    company: string;
    version: string;
    started: number | null;
    threads: number;
    handles: number;
    processes: One[];
    more: number;
  }

  let {
    app,
    times,
    trail,
    conns,
    onmenu,
    onconns,
  }: {
    app: AppRow;
    times: number[];
    trail: { cpu: number[]; mem: number[] };
    conns: Connection[] | null;
    onmenu: (e: MouseEvent) => void;
    onconns: () => void;
  } = $props();

  let d = $state.raw<Detail | null>(null);
  let everyProc = $state(false);
  const FIRST = 6;

  const name = $derived(app.name);
  $effect(() => {
    const of = name;
    let alive = true;
    // untracked: `app` is a new object with every sample, and must not start this over each time
    const read = () =>
      invoke<Detail>("app_detail", { name: of, pids: untrack(() => app.pids) })
        .then((got) => alive && (d = got))
        .catch(() => {});
    // the processes come and go: read again every few seconds (not on every sample)
    const timer = setInterval(() => document.visibilityState === "visible" && read(), 4000);
    read();
    return () => {
      alive = false;
      clearInterval(timer);
    };
  });

  const loc = $derived(settings.lang === "tr" ? "tr-TR" : "en-GB");
  function since(t: number | null): string {
    if (t === null) return "";
    const at = new Date(t);
    const today = at.toDateString() === new Date().toDateString();
    const clock = at.toLocaleTimeString(loc, { hour: "2-digit", minute: "2-digit" });
    return today ? clock : `${at.toLocaleDateString(loc, { day: "numeric", month: "short" })} ${clock}`;
  }
  const facts = $derived(
    d
      ? ([
          [tr("appStarted"), d.started ? `${since(d.started)} (${spanText(Math.max(0, Math.round((Date.now() - d.started) / 1000)))})` : ""],
          // some add the whole commit id ("9.0.1+abc…", "9.0.1 @Commit: …")
          [tr("version"), d.version.split(/\+| @/)[0]],
          [tr("appPublisher"), d.company],
          [tr("threadCount"), d.threads ? String(d.threads) : ""],
          [tr("handles"), d.handles ? String(d.handles) : ""],
        ].filter(([, v]) => v) as [string, string][])
      : [],
  );
  const pids = $derived(new Set(app.pids));
  const mine = $derived((conns ?? []).filter((c) => pids.has(c.pid)));
  const listening = $derived([...new Set(mine.filter((c) => c.kind === "listening" && c.proto === "tcp").map((c) => c.localPort))].sort((a, b) => a - b));
  const open = $derived(mine.filter((c) => c.kind === "open" && !c.thisPc).length);
  /** The charts begin with the time the page has been open: a fresh one is not an empty box with a dot. */
  const span = $derived(Math.min(180, Math.max(20, times.length ? (times[times.length - 1] - times[0]) / 1000 : 0)));
  const shown = $derived(d ? (everyProc ? d.processes : d.processes.slice(0, FIRST)) : []);
</script>

<div class="detail">
  <div class="top">
    <div class="what">
      {#if d?.description}<b>{d.description}</b>{/if}
      {#if d?.path}<span class="path" use:tip={d.path}>{d.path}</span>{:else if d}<span class="sub">{tr("appNoInfo")}</span>{/if}
    </div>
    <button class="small-btn act" onclick={onmenu}>{tr("appActions")}<Icon name="down" size={12} /></button>
  </div>
  <div class="pair">
    <div>
      <p class="cap"><span>{tr("sortCpu")}</span><b>{pcText(app.cpu.toFixed(1))}</b></p>
      <Spark data={trail.cpu} {times} windowSecs={span} color="var(--cpu)" height={34} floor={5} fmt={(v) => pcText(v.toFixed(1))} />
    </div>
    <div>
      <p class="cap"><span>{tr("sortMem")}</span><b>{bytes(app.mem)}</b></p>
      <Spark data={trail.mem} {times} windowSecs={span} color="var(--mem)" height={34} bytes fmt={(v) => bytes(v)} />
    </div>
  </div>
  {#if facts.length}
    <dl>
      {#each facts as [k, v] (k)}<div><dt>{k}</dt><dd>{v}</dd></div>{/each}
    </dl>
  {/if}
  {#if open || listening.length}
    <button class="conns" onclick={onconns}>
      <Icon name="globe" size={13} />
      <span>
        {#if open}{tr(open === 1 ? "appConn1" : "appConns").replace("{n}", String(open))}{/if}{#if open && listening.length}&nbsp;·&nbsp;{/if}{#if listening.length}{tr("appPorts")}: {listening.slice(0, 6).join(", ")}{listening.length > 6 ? "…" : ""}{/if}
      </span>
      <Icon name="next" size={12} />
    </button>
  {/if}
  {#if d && d.processes.length}
    <div class="procs" role="table" aria-label={tr("procCount")}>
      <div class="p h" role="row">
        <span role="columnheader">PID</span><span role="columnheader">{tr("sortMem")}</span><span role="columnheader">{tr("appCpuTime")}</span><span role="columnheader">{tr("appCommand")}</span>
      </div>
      {#each shown as p (p.pid)}
        <div class="p" role="row">
          <span role="cell">{p.pid}</span>
          <span role="cell">{bytes(p.mem)}</span>
          <span role="cell">{p.cpuSecs < 1 ? `0 ${tr("secShort")}` : spanText(Math.round(p.cpuSecs))}</span>
          <span
            role="cell"
            class="cmd"
            use:tip={`${p.command ?? tr("appNoCommand")}${p.parent ? `\n${tr("appParent")}: ${p.parent}` : ""}${p.started ? `\n${tr("appStarted")}: ${since(p.started)}` : ""}`}
            >{p.command ? shortCommand(p.command) : "–"}</span
          >
        </div>
      {/each}
      {#if !everyProc && d.processes.length > FIRST}
        <button class="more" onclick={() => (everyProc = true)}>{tr("appMoreProcs").replace("{n}", String(d.processes.length - FIRST + d.more))}</button>
      {:else if d.more}
        <p class="sub">{tr("appRestProcs").replace("{n}", String(d.more))}</p>
      {/if}
    </div>
  {/if}
</div>

<style>
  .detail {
    margin: 4px 4px 4px 28px;
    padding: 10px 12px;
    border-radius: 14px;
    box-shadow: var(--inset-sm);
    display: flex;
    flex-direction: column;
    gap: 10px;
    font-size: 12px;
  }
  .top {
    display: flex;
    align-items: flex-start;
    justify-content: space-between;
    gap: 12px;
  }
  .what {
    min-width: 0;
    display: flex;
    flex-direction: column;
    gap: 2px;
  }
  .path {
    font-size: 11px;
    color: var(--muted);
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .act {
    flex: none;
    display: inline-flex;
    align-items: center;
    gap: 5px;
  }
  .pair {
    display: grid;
    grid-template-columns: 1fr 1fr;
    gap: 14px;
  }
  .pair > div {
    min-width: 0;
  }
  .cap {
    display: flex;
    justify-content: space-between;
    font-size: 11px;
    color: var(--muted);
    margin-bottom: 2px;
  }
  .cap b {
    color: var(--text);
    font-variant-numeric: tabular-nums;
  }
  dl {
    display: flex;
    flex-wrap: wrap;
    gap: 6px 20px;
    margin: 0;
  }
  dt {
    font-size: 10.5px;
    color: var(--muted);
  }
  dd {
    margin: 0;
    font-variant-numeric: tabular-nums;
  }
  .conns {
    display: flex;
    align-items: center;
    gap: 7px;
    align-self: flex-start;
    max-width: 100%;
    padding: 4px 8px;
    margin: 0 -8px;
    border-radius: 8px;
    font-size: 12px;
    text-align: left;
    color: var(--text);
  }
  .conns:hover {
    background: color-mix(in srgb, var(--muted) 14%, transparent);
  }
  .conns :global(svg) {
    flex: none;
    color: var(--net-text);
  }
  .procs {
    display: flex;
    flex-direction: column;
    gap: 2px;
  }
  .p {
    display: grid;
    grid-template-columns: 52px 72px 78px minmax(0, 1fr);
    gap: 8px;
    font-size: 11px;
    line-height: 18px;
    font-variant-numeric: tabular-nums;
  }
  .p.h {
    color: var(--muted);
    font-size: 10.5px;
  }
  .p span {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .cmd {
    color: var(--muted);
  }
  .more {
    align-self: flex-start;
    padding: 3px 0;
    font-size: 11px;
    color: var(--muted);
    text-decoration: underline;
    text-underline-offset: 2px;
  }
</style>
