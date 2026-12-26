<script lang="ts">
  /** Under a chart of the History page: who used the PC in the moment that was clicked (longhist.rs `moment`). */
  import { invoke } from "@tauri-apps/api/core";
  import { onMount } from "svelte";
  import Icon from "./Icon.svelte";
  import { apps } from "./apps.svelte";
  import { appLabel } from "./applist";
  import { bytes, rate } from "./format";
  import { orderLists, type Moment, type MomentApp, type MomentKey } from "./longhist";
  import { settings } from "./settings.svelte";
  import { tip } from "./tipstate.svelte";
  import { pcText, tr } from "./tr";

  let {
    from,
    to,
    when,
    clock,
    first,
    recorded,
    onclose,
  }: {
    /** The moment (ms), `to` not included, and how it is written. */
    from: number;
    to: number;
    when: string;
    clock: (t: number) => string;
    /** The list of the chart that was clicked comes first. */
    first: string;
    /** Minutes recorded in it: the running one still fills up. */
    recorded: number;
    onclose: () => void;
  } = $props();

  /** The answer, with the moment it is about: while the next one is on its way, heading and list still belong together. */
  let got = $state.raw<(Moment & { when: string; minutes: number; span: number }) | null>(null);
  let failed = $state(false);
  let asked = 0;
  $effect(() => {
    void recorded;
    const n = ++asked;
    const about = { when, span: Math.round((to - from) / 60_000) };
    invoke<Moment>("long_history_apps", { fromMs: from, toMs: to })
      .then((m) => {
        if (n !== asked) return;
        got = { ...m, ...about };
        failed = false;
        apps.request(Object.values(m.lists).flatMap((l) => l ?? []));
      })
      .catch(() => {
        if (n === asked) failed = true;
      });
  });
  onMount(() => () => void asked++);

  const TITLE = { cpu: "cpu", ram: "memory", gpu: "gpu", disk: "disk" } as const;
  const ICON = { cpu: "cpu", ram: "memory", gpu: "gpu", disk: "disk" } as const;
  const COLOR = { cpu: "var(--cpu)", ram: "var(--mem)", gpu: "var(--gpu)", disk: "var(--disk)" };
  const value = (k: MomentKey, v: number) => (k === "ram" ? bytes(v) : k === "disk" ? rate(v) : pcText(v >= 10 ? Math.round(v) : v.toFixed(1)));
  const lists = $derived(got ? orderLists(got, first).filter((k) => k !== "disk" || settings.diskMonitor) : []);
  const span = $derived(got?.span ?? Math.round((to - from) / 60_000));
  const long = $derived(span > 1);
  const length = $derived(span % 60 ? tr("spanMinutes").replace("{n}", String(span)) : tr("spanHours").replace("{n}", String(span / 60)));
  /** Over what the averages are: the whole span, or what there is of it (it still runs, or the PC was off for a part). */
  const over = $derived.by(() => {
    if (got?.minutes === 0) return ""; // the PC was off: the text below says so
    if (!long || got?.minutes === 1) return tr("momMinute");
    return got && got.minutes < span ? tr("momRecorded").replace("{n}", String(got.minutes)) : tr("momAverage").replace("{t}", length);
  });
  /** What a row says about its app beyond the average: its busiest minute, and that it is gone by now. */
  const about = (k: MomentKey, a: MomentApp) =>
    [
      apps.info[a.name]?.path ?? appLabel(a.name),
      long ? tr("momPeak").replace("{v}", value(k, a.max)).replace("{t}", clock(a.at)) : "",
      a.pids.length ? "" : tr("momGone"),
    ]
      .filter(Boolean)
      .join("\n");
</script>

<section class="moment-list" aria-live="polite">
  <header>
    <h4>{got?.when ?? when}</h4>
    <span class="sub">{over}</span>
    <button class="shut" aria-label={tr("momClose")} use:tip={tr("momClose")} onclick={onclose}><Icon name="x" size={13} /></button>
  </header>
  {#if failed}
    <p class="sub">{tr("histFailed")}</p>
  {:else if got && !lists.length}
    <p class="sub">{tr("momNone")}</p>
  {:else if got}
    <div class="lists">
      {#each lists as k (k)}
        {@const list = got.lists[k]!}
        <div class="list" style="--c:{COLOR[k]}">
          <h5><Icon name={ICON[k]} size={12} />{tr(TITLE[k])}</h5>
          {#each list as a (a.name)}
            {@const icon = apps.info[a.name]?.icon}
            <div class="row" class:gone={!a.pids.length} use:tip={about(k, a)}>
              <span class="fill" style="width:{Math.max(2, (a.avg / (list[0].avg || 1)) * 100)}%"></span>
              {#if icon}
                <img src={icon} alt="" width="16" height="16" />
              {:else}
                <span class="ph" aria-hidden="true">{appLabel(a.name).charAt(0).toUpperCase()}</span>
              {/if}
              <span class="n">{appLabel(a.name)}</span>
              <span class="v">{value(k, a.avg)}</span>
            </div>
          {/each}
        </div>
      {/each}
    </div>
    {#if got.firstOnly}<p class="sub">{tr("momFirstOnly")}</p>{/if}
  {:else}
    <p class="sub">{tr("appsReading")}</p>
  {/if}
</section>

<style>
  .moment-list {
    background: var(--bg);
    border-radius: 16px;
    box-shadow: var(--inset-sm);
    padding: 10px 12px 12px;
    display: flex;
    flex-direction: column;
    gap: 8px;
  }
  header {
    display: flex;
    align-items: baseline;
    gap: 8px;
  }
  h4 {
    font-size: 12.5px;
    font-weight: 650;
    font-variant-numeric: tabular-nums;
  }
  header .sub {
    flex: 1;
    font-size: 11px;
  }
  .shut {
    align-self: center;
    display: grid;
    place-items: center;
    width: 22px;
    height: 22px;
    border-radius: 7px;
    color: var(--muted);
  }
  .shut:hover {
    color: var(--text);
    background: color-mix(in srgb, var(--muted) 14%, transparent);
  }
  .lists {
    display: grid;
    grid-template-columns: repeat(auto-fit, minmax(190px, 1fr));
    gap: 10px 16px;
  }
  .list {
    display: flex;
    flex-direction: column;
    gap: 2px;
    min-width: 0;
  }
  h5 {
    display: flex;
    align-items: center;
    gap: 5px;
    font-size: 11px;
    font-weight: 600;
    color: var(--muted);
    padding: 0 0 2px 2px;
  }
  h5 :global(svg) {
    color: var(--c);
  }
  .row {
    position: relative;
    display: flex;
    align-items: center;
    gap: 7px;
    height: 24px;
    padding: 0 7px;
    border-radius: 7px;
    overflow: hidden;
    font-size: 12px;
  }
  /* how much of the first one's share it had */
  .fill {
    position: absolute;
    inset: 0 auto 0 0;
    border-radius: 7px;
    background: color-mix(in srgb, var(--c) 17%, transparent);
  }
  .row > :not(.fill) {
    position: relative;
  }
  img,
  .ph {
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
    flex: 1;
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .gone .n {
    color: var(--muted);
  }
  .v {
    font-variant-numeric: tabular-nums;
    white-space: nowrap;
  }
</style>
