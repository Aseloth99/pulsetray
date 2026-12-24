<script lang="ts">
  import { invoke } from "@tauri-apps/api/core";
  import { onMount } from "svelte";
  import { fly } from "svelte/transition";
  import Bar from "./Bar.svelte";
  import Icon from "./Icon.svelte";
  import { apps } from "./apps.svelte";
  import { appNote, canEnd, cleanName, describe, pageOf, reportText, shareText, verdict, type AppShare, type Finding } from "./diagnose";
  import { diag, LONG, SHORT } from "./diagnose.svelte";
  import type { Key } from "./i18n";
  import { ms } from "./motion.svelte";
  import type { Proc } from "./metrics.svelte";
  import { settings } from "./settings.svelte";
  import { pc, tr } from "./tr";
  import { tip } from "./tipstate.svelte";

  let { version, copy }: { version: string; copy: (text: string) => Promise<boolean> } = $props();

  onMount(() => {
    if (diag.phase === "idle") diag.start();
  });

  const lang = $derived(settings.lang);
  const r = $derived(diag.phase === "done" ? diag.report : null);
  const v = $derived(r && verdict(r, lang));
  const LEVEL_ICON = { bad: "alert", warn: "alert", info: "info", good: "check" } as const;

  $effect(() => {
    if (r) apps.request(r.findings.flatMap((f) => f.apps) as unknown as Proc[]);
  });

  /** Seconds left, counted down while it measures. */
  let left = $state(0);
  $effect(() => {
    if (diag.phase !== "running") return;
    const end = Date.now() + diag.seconds * 1000;
    const step = () => (left = Math.max(0, Math.ceil((end - Date.now()) / 1000)));
    step();
    const timer = setInterval(step, 200);
    return () => clearInterval(timer);
  });

  const bars = $derived(
    r
      ? ([
          ["cpu", r.cpu, "var(--cpu)"],
          ["memory", r.memUsedPct, "var(--mem)"],
          ["disk", r.disk, "var(--disk)"],
          ...(r.gpu != null ? [["gpu", r.gpu, "var(--gpu)"]] : []),
        ] as [Key, number, string][])
      : [],
  );

  // ---- ending an app: asks once more first, then says how it went in its row
  let asking = $state("");
  let said = $state<Record<string, { text: string; bad: boolean }>>({});
  $effect(() => {
    diag.phase; // a new measurement starts clean
    asking = "";
    said = {};
  });
  async function end(key: string, a: AppShare) {
    if (asking !== key) {
      asking = key;
      return;
    }
    asking = "";
    const res = await invoke<{ ended: number; failed: number; own: number }>("end_app", { name: a.name, pids: a.pids }).catch(
      () => ({ ended: 0, failed: a.pids.length, own: 0 }),
    );
    const all = res.ended + res.failed + res.own;
    const text =
      res.ended > 0 && res.ended === all
        ? tr("appEnded")
        : res.ended > 0
          ? tr("appEndedSome").replace("{n}", String(res.ended)).replace("{m}", String(all))
          : res.own > 0 && res.failed === 0
            ? tr("appEndOwn")
            : tr("appEndFailed");
    said = { ...said, [key]: { text, bad: res.ended === 0 } };
  }

  let copied = $state(false);
  async function copyReport() {
    if (!r) return;
    copied = await copy(reportText(r, lang, version));
    setTimeout(() => (copied = false), 1600);
  }
  const PAGE_LABEL = { storage: "dg_openStorage", power: "dg_openPower", update: "dg_openUpdate" } as const satisfies Record<string, Key>;
</script>

{#snippet appRow(f: Finding, a: AppShare)}
  {@const key = `${f.id}${f.what}/${a.name}`}
  {@const info = apps.info[a.name]}
  {@const note = appNote(a, lang)}
  <li>
    {#if info?.icon}<img src={info.icon} alt="" width="18" height="18" />{:else}<span class="noicon"></span>{/if}
    <div class="who">
      <span class="name">{cleanName(a.name)}{#if a.pids.length > 1}<i>×{a.pids.length}</i>{/if}</span>
      {#if said[key]}
        <span class="note" class:bad={said[key].bad} aria-live="polite">{said[key].text}</span>
      {:else if note}
        <span class="note">{note}</span>
      {/if}
    </div>
    <b>{shareText(f, a, lang)}</b>
    {#if canEnd(a) && !said[key]}
      <button class="small-btn end" class:sure={asking === key} onclick={() => end(key, a)} onblur={() => asking === key && (asking = "")}>
        {asking === key ? tr("appEndConfirm") : tr("appEnd")}
      </button>
    {/if}
  </li>
{/snippet}

{#snippet body(f: Finding, w: ReturnType<typeof describe>)}
  {@const page = pageOf(f)}
  <p>{w.detail}</p>
  {#if f.apps.length}
    <ul>
      {#each f.apps as a (a.name)}{@render appRow(f, a)}{/each}
    </ul>
  {/if}
  {#if w.tip}<p class="advice">{w.tip}</p>{/if}
  {#if page}
    <button class="small-btn" onclick={() => invoke("open_windows_page", { page })}>{tr(PAGE_LABEL[page])}</button>
  {/if}
{/snippet}

{#if diag.phase === "running" || diag.phase === "idle"}
  <section class="card measuring">
    <div class="ring" style="--secs:{diag.seconds}s" aria-hidden="true">
      <svg viewBox="0 0 64 64" width="64" height="64">
        <circle class="track" cx="32" cy="32" r="27" />
        {#key diag.seconds}<circle class="run" cx="32" cy="32" r="27" pathLength="100" />{/key}
      </svg>
      <b>{left || ""}</b>
    </div>
    <h2 aria-live="polite">{tr("dg_measuring")}</h2>
    <p class="sub">{tr("dg_measuringHint")}</p>
    {#if diag.seconds < LONG}
      <button class="small-btn" onclick={() => diag.start(LONG)}>{tr("dg_longer").replace("{n}", String(LONG))}</button>
    {/if}
  </section>
{:else if diag.phase === "failed"}
  <section class="card measuring">
    <h2>{tr("dg_failed")}</h2>
    <button class="small-btn" onclick={() => diag.start(SHORT)}>{tr("dg_again")}</button>
  </section>
{:else if r && v}
  <!-- the most likely reason is the headline, with what is behind it in the same card -->
  {@const first = v.level === "good" ? 0 : 1}
  <section class="card {v.level}" in:fly={{ y: 8, duration: ms(180) }}>
    <div class="head">
      <span class="badge"><Icon name={LEVEL_ICON[v.level]} size={22} /></span>
      <div class="grow">
        {#if v.level === "good"}
          <h2>{v.title}</h2>
          <p>{v.text}</p>
        {:else}
          <p class="lead">{v.title}</p>
          <h2>{v.text}</h2>
        {/if}
      </div>
    </div>
    {#if first}{@render body(r.findings[0], describe(r.findings[0], lang))}{/if}
  </section>

  {#each r.findings.slice(first) as f, i (f.id + f.what + i)}
    {@const w = describe(f, lang)}
    <section class="card {f.level}" in:fly={{ y: 8, duration: ms(180), delay: ms(40 * (i + 1)) }}>
      <h3><span class="dot"></span>{w.title}</h3>
      {@render body(f, w)}
    </section>
  {/each}

  <section class="card" in:fly={{ y: 8, duration: ms(180), delay: ms(40 * (r.findings.length + 1)) }}>
    <h3>{tr("dg_measured").replace("{n}", r.seconds.toFixed(0))}</h3>
    <div class="bars">
      {#each bars as [key, value, color] (key)}
        <span>{tr(key)}</span>
        <Bar {value} {color} height={9} />
        <b>{pc(value)}</b>
      {/each}
    </div>
    <p class="sub">{tr("dg_note")}</p>
    <div class="row">
      <button class="small-btn" onclick={() => diag.start(SHORT)}>{tr("dg_again")}</button>
      <button class="small-btn" use:tip={tr("dg_longerTip")} onclick={() => diag.start(LONG)}>{tr("dg_longer").replace("{n}", String(LONG))}</button>
      <button class="small-btn" onclick={copyReport}>{copied ? tr("tileCopied") : tr("dg_copy")}</button>
    </div>
  </section>
{/if}

<style>
  /* the same cards as Battery History and Data Usage */
  .card {
    background: var(--bg);
    border-radius: 20px;
    box-shadow: var(--raised);
    padding: 13px 14px;
    display: flex;
    flex-direction: column;
    gap: 9px;
    --level: var(--cpu);
  }
  .bad {
    --level: var(--danger);
  }
  .warn {
    --level: var(--disk);
  }
  .good {
    --level: var(--bat);
  }
  h2 {
    font-size: 15px;
    font-weight: 700;
  }
  h3 {
    font-size: 13px;
    font-weight: 650;
    display: flex;
    align-items: center;
    gap: 8px;
  }
  p {
    font-size: 12.5px;
    line-height: 1.45;
  }
  .dot {
    width: 9px;
    height: 9px;
    border-radius: 50%;
    background: var(--level);
    flex: none;
  }
  .head {
    display: flex;
    align-items: center;
    gap: 12px;
  }
  .head p {
    color: var(--muted);
    margin-top: 2px;
  }
  .head .lead {
    margin: 0 0 1px;
    font-size: 12px;
  }
  .grow {
    flex: 1;
    min-width: 0;
  }
  .badge {
    width: 42px;
    height: 42px;
    border-radius: 14px;
    display: grid;
    place-items: center;
    flex: none;
    color: var(--level);
    box-shadow: var(--inset-sm);
  }
  .advice {
    color: var(--muted);
  }
  .card > .small-btn {
    align-self: flex-start;
  }

  .measuring {
    align-items: center;
    text-align: center;
    padding: 26px 22px;
    gap: 12px;
  }
  .measuring > .small-btn {
    align-self: center;
  }
  .measuring .sub {
    max-width: 380px;
  }
  .ring {
    position: relative;
    display: grid;
    place-items: center;
  }
  .ring b {
    position: absolute;
    font-size: 19px;
    font-weight: 700;
    font-variant-numeric: tabular-nums;
  }
  circle {
    fill: none;
    stroke-width: 6;
  }
  .track {
    stroke: color-mix(in srgb, var(--text) 10%, transparent);
  }
  .run {
    stroke: var(--cpu);
    stroke-linecap: round;
    stroke-dasharray: 100;
    transform: rotate(-90deg);
    transform-origin: center;
    animation: fill var(--secs) linear both;
  }
  @keyframes fill {
    from {
      stroke-dashoffset: 100;
    }
    to {
      stroke-dashoffset: 0;
    }
  }

  ul {
    list-style: none;
    margin: 0;
    padding: 0;
    display: flex;
    flex-direction: column;
    gap: 7px;
  }
  li {
    display: flex;
    align-items: center;
    gap: 9px;
    font-size: 12.5px;
  }
  li img,
  .noicon {
    width: 18px;
    height: 18px;
    flex: none;
  }
  .noicon {
    border-radius: 6px;
    background: color-mix(in srgb, var(--text) 9%, transparent);
  }
  .who {
    flex: 1;
    min-width: 0;
    display: flex;
    flex-direction: column;
  }
  .name {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
    font-weight: 600;
  }
  .name i {
    font-style: normal;
    font-weight: 400;
    color: var(--muted);
    margin-left: 5px;
  }
  .note {
    font-size: 11.5px;
    color: var(--muted);
  }
  .note.bad {
    color: var(--danger);
  }
  li b {
    font-variant-numeric: tabular-nums;
    font-weight: 650;
  }
  .end {
    padding: 5px 10px;
  }
  .end.sure {
    color: var(--danger);
  }
  .bars {
    display: grid;
    grid-template-columns: max-content 1fr max-content;
    align-items: center;
    gap: 8px 10px;
    font-size: 12px;
  }
  .bars b {
    text-align: right;
    font-variant-numeric: tabular-nums;
  }
  .row {
    display: flex;
    flex-wrap: wrap;
    gap: 8px;
  }
</style>
