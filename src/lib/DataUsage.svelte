<script lang="ts">
  import { invoke } from "@tauri-apps/api/core";
  import { listen } from "@tauri-apps/api/event";
  import { onMount } from "svelte";
  import Icon from "./Icon.svelte";
  import UsageBars from "./UsageBars.svelte";
  import { tr } from "./tr";
  import { bytes } from "./format";
  import { settings } from "./settings.svelte";
  import { tip } from "./tipstate.svelte";
  import {
    DATA_RANGES,
    RANGE_KEY,
    appName,
    appTip,
    dayDate,
    missingDays,
    totals,
    type DataApps,
    type DataDay,
    type DataRange,
  } from "./datausage";

  /** The data usage page: per day (PulseTray's own count, Windows' records before it counted) and per app
   *  (Windows' records), opened from the Network tile. Everything is read when the page opens, nothing in the
   *  background otherwise. */
  let days = $state.raw<DataDay[]>([]);
  let reading = $state(false);
  let range = $state<DataRange>("today");
  let apps = $state.raw<DataApps | null>(null);
  let appsError = $state("");
  let appsLoading = $state(false);
  /** The 30-day list was asked for once already (the first one reads every remembered network). */
  let monthAsked = $state(false);

  async function loadDays() {
    const r = await invoke<{ days: DataDay[]; reading: boolean }>("data_usage_days").catch(() => null);
    if (!r) return;
    days = r.days;
    reading = r.reading;
  }

  /** The newest answer wins: a slow 30-day read finishing after a quick "today" must not replace it. */
  let asked = 0;
  async function loadApps(r: DataRange) {
    const n = ++asked;
    appsLoading = true;
    appsError = "";
    try {
      const got = await invoke<DataApps>("data_usage_apps", { range: r });
      if (n === asked) apps = got;
    } catch (e) {
      if (n === asked) {
        apps = null;
        appsError = String(e);
      }
    }
    if (n === asked) appsLoading = false;
    if (r === "month") monthAsked = true;
  }

  function choose(r: DataRange) {
    if (range === r) return;
    range = r;
    loadApps(r);
  }

  onMount(() => {
    let alive = true;
    // the listener first, then the days: a fill-in that ends while they load is not missed
    const off = listen("data-usage", () => loadDays());
    const first = () => {
      if (alive) loadDays();
    };
    off.then(first, first);
    loadApps(range);
    return () => {
      alive = false;
      off.then(
        (f) => f(),
        () => {},
      );
    };
  });

  const loc = $derived(settings.lang === "tr" ? "tr-TR" : "en-GB");
  const dayShort = (date: string) => dayDate(date).toLocaleDateString(loc, { day: "numeric", month: "short" });
  const sum = $derived(totals(days));
  const rows = $derived([
    { label: tr("today"), ...sum.today },
    { label: tr("dataThisMonth"), ...sum.month },
    { label: tr("dataLast30"), ...sum.last30 },
  ]);
  const bars = $derived(days.map((d) => ({ label: dayShort(d.date), a: d.rx, b: d.tx })));
  const missing = $derived(missingDays(days.slice(0, -1)));
  /** Each row's share of the biggest one (the bar under the numbers). */
  const top = $derived(apps?.apps.length ? Math.max(...apps.apps.map((a) => a.rx + a.tx)) : 0);
  const first = (s: string) => s.charAt(0).toUpperCase();
</script>

<section class="card">
  <h3>{tr("dataTotals")}</h3>
  <div class="totals">
    <span></span>
    <span class="sub h"><Icon name="arrowDown" size={11} />{tr("download")}</span>
    <span class="sub h"><Icon name="arrowUp" size={11} />{tr("upload")}</span>
    <span class="sub h">↕ {tr("total")}</span>
    {#each rows as r (r.label)}
      <span class="sub">{r.label}</span>
      <b>{bytes(r.rx)}</b>
      <b>{bytes(r.tx)}</b>
      <b>{bytes(r.rx + r.tx)}</b>
    {/each}
  </div>
</section>

{#if bars.length}
  <section class="card">
    <h3>{tr("dataDaily").replace("{n}", String(bars.length))}</h3>
    {#if reading}<p class="sub hint">{tr("dataReading")}</p>{/if}
    <UsageBars days={bars} colorA="var(--net)" colorB="var(--disk)" labelA={tr("download")} labelB={tr("upload")} fmt={(v) => bytes(v)} />
    {#if missing > 0 && !reading}
      <p class="sub">{missing === 1 ? tr("dataMissing1") : tr("dataMissing").replace("{n}", String(missing))}</p>
    {/if}
  </section>
{/if}

<section class="card">
  <h3>{tr("dataApps")}</h3>
  <div class="seg" role="group" aria-label={tr("dataApps")}>
    {#each DATA_RANGES as r (r)}
      <button class:on={range === r} aria-pressed={range === r} onclick={() => choose(r)}>{tr(RANGE_KEY[r])}</button>
    {/each}
  </div>
  {#if appsLoading && (!apps || apps.range !== range)}
    <p class="sub">{tr("dataAppsLoading")}</p>
    {#if range === "month" && !monthAsked}<p class="sub hint2">{tr("dataAppsLong")}</p>{/if}
  {:else if appsError}
    <p class="sub">{tr("dataAppsFailed")} {appsError}</p>
  {:else if apps && apps.apps.length === 0}
    <p class="sub">{tr("dataNoApps")}</p>
  {:else if apps}
    <div class="list" class:stale={appsLoading}>
      {#each apps.apps as a (a.kind + a.id)}
        {@const name = appName(a, tr)}
        <div class="row">
          <div class="line">
            <span class="name" use:tip={appTip(a, tr)}>
              {#if a.icon}
                <img class="ic" src={a.icon} alt="" width="16" height="16" />
              {:else}
                <span class="ic ph" aria-hidden="true">{a.kind === "unattributed" ? "?" : first(name)}</span>
              {/if}
              <span class="n">{name}</span>
            </span>
            <b class="io"><span class="rw">↓ {bytes(a.rx)}</span><span class="rw">↑ {bytes(a.tx)}</span></b>
          </div>
          <!-- its share of the biggest one: download and upload in their colours -->
          <span class="share" aria-hidden="true"
            ><i style="width:{top ? (a.rx / top) * 100 : 0}%;background:var(--net)"></i><i
              style="width:{top ? (a.tx / top) * 100 : 0}%;background:var(--disk)"
            ></i></span
          >
        </div>
      {/each}
      {#if apps.restCount > 0}
        <p class="sub more">
          {tr("dataMore").replace("{n}", String(apps.restCount))}: ↓ {bytes(apps.restRx)} · ↑ {bytes(apps.restTx)}
        </p>
      {/if}
    </div>
  {/if}
</section>

<section class="card">
  <p class="sub">{tr("dataSource")}</p>
  <button
    class="small-btn"
    onclick={() => {
      loadDays();
      loadApps(range);
    }}>{tr("batHistRefresh")}</button
  >
</section>

<style>
  /* the same cards as the Settings page (its styles are local to it) */
  .card {
    background: var(--bg);
    border-radius: 20px;
    box-shadow: var(--raised);
    padding: 13px 14px;
    display: flex;
    flex-direction: column;
    gap: 10px;
  }
  .card h3 {
    font-size: 12px;
    font-weight: 650;
    color: var(--muted);
  }
  .hint {
    margin-top: -6px;
  }
  .hint2 {
    margin-top: -6px;
    font-size: 11px;
  }
  .small-btn {
    align-self: flex-start;
  }
  /* the Network tile's totals grid */
  .totals {
    display: grid;
    grid-template-columns: auto 1fr 1fr 1fr;
    gap: 5px 10px;
    align-items: baseline;
    font-size: 12px;
  }
  .totals b {
    font-weight: 650;
    text-align: right;
    white-space: nowrap;
    font-variant-numeric: tabular-nums;
  }
  .totals .h {
    display: inline-flex;
    align-items: center;
    justify-content: flex-end;
    gap: 2px;
    font-size: 10.5px;
  }
  .seg {
    display: flex;
    flex-wrap: wrap;
    padding: 3px;
    border-radius: 12px;
    box-shadow: var(--inset-sm);
    gap: 2px;
    align-self: flex-start;
  }
  .seg button {
    padding: 5px 10px;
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
  .list {
    display: flex;
    flex-direction: column;
    gap: 7px;
    transition: opacity 0.2s;
  }
  .list.stale {
    opacity: 0.55;
  }
  .row {
    display: flex;
    flex-direction: column;
    gap: 4px;
    font-size: 12px;
  }
  .line {
    display: flex;
    justify-content: space-between;
    align-items: center;
    gap: 10px;
  }
  .name {
    display: flex;
    align-items: center;
    gap: 6px;
    min-width: 0;
    flex: 1;
  }
  .ic {
    flex: none;
    width: 16px;
    height: 16px;
  }
  .ph {
    display: grid;
    place-items: center;
    border-radius: 5px;
    box-shadow: var(--inset-sm);
    font-size: 9px;
    font-weight: 700;
    color: var(--muted);
  }
  .n {
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  b.io {
    display: flex;
    gap: 6px;
    flex: none;
    font-weight: 650;
  }
  b.io .rw {
    min-width: 5.2em;
    text-align: right;
    white-space: nowrap;
    font-variant-numeric: tabular-nums;
  }
  /* a thin track under each row (like the mini gauge's bars), from under the name to the end */
  .share {
    display: flex;
    margin-left: 22px;
    height: 3px;
    border-radius: 2px;
    overflow: hidden;
    background: color-mix(in srgb, var(--muted) 16%, transparent);
  }
  .share i {
    flex: none;
    height: 100%;
  }
  .more {
    font-size: 11px;
  }
</style>
