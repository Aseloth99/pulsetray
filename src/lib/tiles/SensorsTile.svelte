<script lang="ts">
  import Tile from "../Tile.svelte";
  import { tr } from "../tr";
  import { celsius } from "../format";
  import { store, type Metrics } from "../metrics.svelte";
  import { settings } from "../settings.svelte";
  import { tip } from "../tipstate.svelte";
  import { sensorView, classicRows, fanText, toolSourceKey, type TempRow, type FanRow } from "../sensors";

  let { m, adv, span }: { m: Metrics; adv: boolean; span: number } = $props();
  const show = (row: string) => !adv || settings.shown("sensors", row);

  // What the app reads by itself (CPU, GPU, drives) plus what LibreHardwareMonitor adds while it runs (sensors.ts).
  const v = $derived(
    sensorView(m, store.hw?.drives ?? [], { cpu: tr("cpu"), gpu: tr("gpu"), drive: tr("drives"), hotSpot: tr("hotSpot") }),
  );
  /** Where the CPU temperature comes from (the same tooltip as on the CPU tile). */
  const cpuTip = $derived.by(() => {
    if (m.cpuTempSrc === "acpi") return tr("tempAcpi");
    const key = toolSourceKey(m.cpuTempSrc);
    return key ? tr(key) : "";
  });
  const tipOf = (r: TempRow) => (r.id === "cpu" ? cpuTip : r.tip);

  /** The advanced view: one block per kind, each with its rows; a block the user hid or that has nothing is left out. */
  type Block = { id: string; title: string; temps: TempRow[]; fans: FanRow[] };
  const blocks = $derived(
    (
      [
        { id: "main", title: "", temps: [...(v.cpu && show("cpu") ? [v.cpu] : []), ...(show("gpu") ? v.gpus : [])], fans: [] },
        { id: "board", title: tr("board"), temps: show("board") ? v.board : [], fans: [] },
        { id: "drives", title: tr("drives"), temps: show("drives") ? v.drives : [], fans: [] },
        { id: "fans", title: tr("fans"), temps: [], fans: show("fans") ? v.fans : [] },
      ] as Block[]
    ).filter((b) => b.temps.length || b.fans.length),
  );
  const small = $derived(classicRows(v));

  const badgeOn = $derived(adv && settings.badgeOf("sensors") !== "none" && v.hottest != null);
  const badgeTone = $derived(v.hottest?.tone === "bad" ? "bad" : v.hottest?.tone === "warn" ? "warn" : "ok");
</script>

{#snippet tempRow(r: TempRow)}
  <div class="srow" use:tip={tipOf(r)}>
    <span class="k">{r.label}</span>
    <span class="v {r.tone}">{celsius(r.tempC)}</span>
  </div>
{/snippet}

{#snippet fanRow(f: FanRow)}
  <div class="srow" use:tip={f.tip}>
    <span class="k">{f.label}</span>
    <span class="v">{fanText(f, tr("fanStopped"), settings.lang)}</span>
  </div>
{/snippet}

<Tile
  title={tr("sensors")}
  icon="sensors"
  color="var(--disk)"
  {span}
  badge={badgeOn && v.hottest ? celsius(v.hottest.tempC) : undefined}
  badgeTone={badgeTone}
  badgeTip={v.hottest?.label ?? ""}
>
  {#if adv}
    {#each blocks as b, i (b.id)}
      {#if i > 0}<div class="divider"></div>{/if}
      {#if b.title}<span class="sub">{b.title}</span>{/if}
      <div class="kv">
        {#each b.temps as r (r.id)}{@render tempRow(r)}{/each}
        {#each b.fans as f (f.id)}{@render fanRow(f)}{/each}
      </div>
    {/each}
  {:else if v.hottest}
    <div class="stack c">
      <b class="big {v.hottest.tone}">{celsius(v.hottest.tempC)}</b>
      <span class="sub name" use:tip={tipOf(v.hottest)}>{v.hottest.label}</span>
    </div>
    {#if small.temps.length || small.fan}
      <div class="kv">
        {#each small.temps as r (r.id)}{@render tempRow(r)}{/each}
        {#if small.fan}{@render fanRow(small.fan)}{/if}
      </div>
    {/if}
  {:else if v.fans.length}
    <div class="kv">
      {#each v.fans.slice(0, 3) as f (f.id)}{@render fanRow(f)}{/each}
    </div>
  {/if}
  <!-- One quiet line: LibreHardwareMonitor is wanted but not running (what the app reads by itself stays above it). -->
  {#if v.missing}
    <p class="sub note" use:tip={tr("lhmMissingTip").replace("{n}", String(settings.lhmPort))}>{tr("lhmMissing")}</p>
  {:else if v.empty && m.sensors?.status !== "waiting"}
    <p class="sub note">{tr("sensorsEmpty")}</p>
  {/if}
</Tile>

<style>
  .srow {
    display: flex;
    justify-content: space-between;
    gap: 10px;
    font-size: 11.5px;
    min-width: 0;
  }
  .k {
    color: var(--muted);
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .v {
    flex: none;
    font-weight: 600;
    white-space: nowrap;
  }
  .warn {
    color: var(--warn-text);
  }
  .bad {
    color: var(--bad-text);
  }
  .c {
    align-items: center;
    text-align: center;
    gap: 3px;
  }
  .big {
    font-size: 22px;
    font-weight: 650;
  }
  .name {
    max-width: 100%;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .note {
    text-align: center;
  }
</style>
