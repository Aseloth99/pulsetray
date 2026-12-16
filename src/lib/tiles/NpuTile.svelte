<script lang="ts">
  import Tile from "../Tile.svelte";
  import Donut from "../Donut.svelte";
  import Spark from "../Spark.svelte";
  import Bar from "../Bar.svelte";
  import Kv from "../Kv.svelte";
  import ChartStack, { type ChartDef } from "../ChartStack.svelte";
  import { tr, pc } from "../tr";
  import { bytes, pct, pairBytes, shortName } from "../format";
  import { store, npuMem, type Metrics, type Npu } from "../metrics.svelte";
  import { settings } from "../settings.svelte";
  import { caps } from "../caps.svelte";
  import { tip } from "../tipstate.svelte";
  import { gpuLabels } from "../gpus";
  import { inBadge } from "../tiledetail";

  let { m, adv, span }: { m: Metrics; adv: boolean; span: number } = $props();

  // Only on a PC with an NPU (the main view leaves the tile out otherwise). Two would get tabs, like two GPUs.
  const npus = $derived(m.npus ?? []);
  let chosen = $state<string | null>(null);
  const npu = $derived(npus.find((n) => n.luid === chosen) ?? npus[0]);
  const labels = $derived(gpuLabels(npus));

  const show = (row: string) => settings.shown("npu", row);
  const badgeKind = $derived(caps.badge("npu"));
  // Ayrıntılı görünümde değer "72.0 KB / 18 GB" halkanın yanındaki dar sütuna sığsın: GPU kutucuğu ve kompakt görünümle
  // aynı kısa etiket ("Paylaşılan" / "Bellek"); uzun ad ("Paylaşılan bellek") değeri kesiyordu (gerçek Intel NPU, %150).
  const memLabel = (n: Npu) => (npuMem(n).shared ? tr("sharedMem") : tr("npuMemory"));
  const memTip = (n: Npu) => (npuMem(n).shared ? tr("npuShared") : tr("npuDedicated"));

  /** Header badge in the advanced view: the load (default) or the memory in use. */
  function badgeOf(n: Npu): string | undefined {
    if (badgeKind === "none") return undefined;
    const mm = npuMem(n);
    if (badgeKind === "memory" && mm.total > 0) return pairBytes(mm.used, mm.total);
    return pc(n.usage);
  }

  /** What the badge really shows (memory without a known size gives way to the load): that row is left out. */
  const badgeShows = (n: Npu) => (badgeKind === "none" ? "none" : badgeKind === "memory" && npuMem(n).total > 0 ? "memory" : "usage");
  /** A memory chart needs a known size. */
  const canDraw = (n: Npu) => (id: string) => (id === "memory" ? npuMem(n).total > 0 : true);
  const chartDefs = (n: Npu): Record<string, ChartDef> => ({
    usage: { series: `npu.${n.luid}.usage`, fmt: pc, max: 100, label: tr("usage"), color: "var(--npu)" },
    memory: { series: `npu.${n.luid}.mem`, fmt: pc, max: 100, label: tr("npuMemory"), color: "var(--npu)" },
  });

  /** The apps using it, busiest first (the backend lists only apps with some load). */
  const apps = $derived((m.topNpu ?? []).filter((p) => (p.npu ?? 0) > 0).slice(0, 3));
  const clean = (n: string) => n.replace(/\.exe$/i, "");
</script>

{#if npu}
  {@const mm = npuMem(npu)}
  <Tile
    title={tr("npu")}
    icon="npu"
    color="var(--npu)"
    {span}
    badge={adv ? badgeOf(npu) : undefined}
    badgePick={caps.quick("npu", "badge")}
  >
    {#if npus.length > 1}
      <div class="seg">
        {#each npus as n, i (n.luid)}
          <button class:on={n.luid === npu.luid} use:tip={n.name} onclick={() => (chosen = n.luid)}>
            {labels[i]}
          </button>
        {/each}
      </div>
    {/if}

    {#if adv}
      {#if show("model")}<p class="model" use:tip={npu.name}>{npu.name}</p>{/if}
      <div class="split">
        <div class="vis" use:tip={tr("npuTip")}><Donut value={npu.usage} color="var(--npu)" size={96} /></div>
        <div class="kv">
          {#if show("usage") && !inBadge("npu", badgeShows(npu), "usage")}
            <Kv label={tr("usage")} value={pc(npu.usage)} />
          {/if}
          {#if mm.total > 0 && show("memory")}
            <Kv label={memLabel(npu)} value="{bytes(mm.used)} / {bytes(mm.total, 0)}" title="{memTip(npu)}: {bytes(mm.used)} / {bytes(mm.total, 0)}" />
          {/if}
        </div>
      </div>
      <ChartStack tile="npu" defs={chartDefs(npu)} has={canDraw(npu)} height={64} />
      {#if show("apps")}
        <div class="divider"></div>
        <div class="apps">
          <span class="sub">{tr("npuApps")}</span>
          {#each apps as p (p.name)}
            <div class="app">
              <span class="name" use:tip={p.name}>{clean(p.name)}</span>
              <span class="v">{pc(p.npu ?? 0)}</span>
            </div>
          {:else}
            <p class="sub idle">{tr("npuIdle")}</p>
          {/each}
        </div>
      {/if}
    {:else}
      <div class="center" use:tip={tr("npuTip")}><Donut value={npu.usage} color="var(--npu)" size={72} /></div>
      <Spark data={store.series[`npu.${npu.luid}.usage`] ?? []} times={store.times} color="var(--npu)" max={100} fmt={pc} height={22} />
      <p class="sub c" use:tip={npu.name}>{shortName(npu.name)}</p>
      {#if mm.total > 0}
        <div class="memrow">
          <div class="mh">
            <span class="sub">{mm.shared ? tr("sharedMem") : tr("npuMemory")}</span>
            <span class="sub nowrap">{pairBytes(mm.used, mm.total, true)}</span>
          </div>
          <Bar value={pct(mm.used, mm.total)} color="var(--npu)" height={8} />
        </div>
      {/if}
    {/if}
  </Tile>
{/if}

<style>
  .c {
    text-align: center;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .seg {
    display: flex;
    flex-wrap: wrap;
    padding: 3px;
    border-radius: 11px;
    box-shadow: var(--inset-sm);
    gap: 2px;
    align-self: flex-start;
    max-width: 100%;
  }
  .seg button {
    padding: 3px 9px;
    border-radius: 8px;
    font-size: 11px;
    color: var(--muted);
    max-width: 100%;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .seg button.on {
    box-shadow: var(--raised-sm);
    color: var(--text);
    font-weight: 600;
  }
  .memrow {
    display: flex;
    flex-direction: column;
    gap: 4px;
  }
  .mh {
    display: flex;
    justify-content: space-between;
    gap: 6px;
  }
  .nowrap {
    white-space: nowrap;
  }
  .apps {
    display: flex;
    flex-direction: column;
    gap: 4px;
  }
  .app {
    display: flex;
    justify-content: space-between;
    gap: 10px;
    font-size: 11.5px;
    min-width: 0;
  }
  .app .name {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
    min-width: 0;
  }
  .app .v {
    font-weight: 600;
    flex: none;
    font-variant-numeric: tabular-nums;
  }
  .idle {
    margin: 0;
  }
</style>
