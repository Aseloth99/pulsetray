<script lang="ts">
  import Tile from "../Tile.svelte";
  import Donut from "../Donut.svelte";
  import Spark from "../Spark.svelte";
  import Bar from "../Bar.svelte";
  import Kv from "../Kv.svelte";
  import { twoCols } from "../kvcols";
  import ChartStack, { type ChartDef } from "../ChartStack.svelte";
  import { tr, pc, pcText, bytes, pairBytes, wattsNum, ghz } from "../tr";
  import { pct, shortName, celsius } from "../format";
  import { store, type Metrics, type Gpu } from "../metrics.svelte";
  import { settings } from "../settings.svelte";
  import { caps } from "../caps.svelte";
  import { tip } from "../tipstate.svelte";
  import { gpuBadgeShows, gpuLabels, gpuPowerSaysMore, shownGpu } from "../gpus";
  import { offerKind } from "../sensors";
  import SensorOffer from "../SensorOffer.svelte";
  import { inBadge } from "../tiledetail";
  import { gpuLine, gpuLineText, gpuLineTip, limitTone } from "../limits";

  let { m, adv, span }: { m: Metrics; adv: boolean; span: number } = $props();
  const GIB = 1024 ** 3;

  // Several GPUs (iGPU + dGPU, or two identical cards): one tab each, like the top-apps tile. The selected one is in
  // the store, so Customize judges the same card.
  const gpu = $derived(shownGpu(m.gpus, store.gpuTab));

  /** Short tab names; identical cards get a number so they can be told apart. */
  const labels = $derived(gpuLabels(m.gpus));

  /** Integrated GPUs have a tiny dedicated pool and live in shared system memory instead. */
  function mem(g: Gpu) {
    return g.vramTotal >= GIB
      ? { label: tr("vram"), used: g.vramUsed, total: g.vramTotal }
      : { label: tr("sharedMem"), used: g.sharedUsed, total: g.sharedTotal };
  }


  /** A card's name in a narrow row: "RTX 5050" says it all. */
  const cardName = (name: string) => shortName(name).replace(/^GeForce (?=[RG]TX)/, "").replace(/ (Laptop|Mobile) GPU$/, "");

  const show = (row: string) => settings.shown("gpu", row);
  const badgeKind = $derived(caps.badge("gpu"));
  // Values Windows does not give here can come from sensor support: a small offer where one is missing (sensors.ts).
  const offer = $derived(
    adv
      ? offerKind({
          tile: "gpu",
          missing: caps.missing,
          shown: (opt) => show(opt) || settings.badgeOf("gpu") === opt,
          lhmOn: settings.lhm,
          report: m.sensors,
          hidden: { install: settings.sensorOfferHidden, migrate: settings.sensorMigrateHidden, awake: settings.sensorAwakeHidden },
        })
      : null,
  );
  /** Header badge in the advanced view; the temperature (default) falls back to the load when this card has no such
   *  sensor (gpus.ts `gpuBadgeShows`, which also tells the row it makes redundant). */
  function badgeOf(g: Gpu): { text?: string; hot: boolean } {
    const s = g.sensors;
    const k = gpuBadgeShows(badgeKind, s);
    if (k === "none") return { hot: false };
    if (g.asleep) return { text: tr("gpuAsleep"), hot: false };
    if (k === "power") return { text: wattsNum(s.powerW as number), hot: false };
    if (k === "vram") {
      const mm = mem(g);
      return { text: pairBytes(mm.used, mm.total), hot: false };
    }
    if (k === "temp") return { text: celsius(s.tempC as number), hot: true };
    return { text: pc(g.usage), hot: false };
  }
  /** What the advanced charts can draw; the power chart's top is the card's own limit. */
  /** A card only offers the charts it has a reading for (an iGPU without a power sensor has no power chart). */
  const canDraw = (g: Gpu) => (id: string) =>
    id === "power" ? g.sensors.powerW != null : id === "temp" ? g.sensors.tempC != null : id === "vram" ? g.vramTotal > 0 : true;
  /** Why this card runs below full clock, as its driver reports it (limits.ts, kept a moment after it ends so the line
   *  doesn't flicker); "None" while the driver says nothing limits it, no line where the driver doesn't say. */
  const limitOf = (g: Gpu) => gpuLine(store.limits.gpus[g.luid]?.value ?? null, g.sensors.limitReasons);
  const chartDefs = (g: Gpu): Record<string, ChartDef> => {
    const def = (id: string, fmt: (v: number) => string, label: string, max?: number): ChartDef => ({
      series: `gpu.${g.luid}.${id}`,
      fmt,
      max,
      label,
      color: "var(--gpu)",
    });
    return {
      usage: def("usage", pc, tr("usage"), 100),
      temp: def("temp", celsius, tr("temperature")),
      vram: def("vram", pc, tr("vram"), 100),
      power: def("power", wattsNum, tr("power"), g.sensors.powerLimitW || undefined),
    };
  };
</script>

<!-- cards that are in the PC but switched off in Windows: nothing else tells of them -->
{#snippet switchedOff()}
  {#each m.gpusOff ?? [] as name, i (i)}
    <div class="off" use:tip={tr("gpuDisabledTip").replace("{name}", name)}><span>{cardName(name)}</span><b>{tr("gpuDisabled")}</b></div>
  {/each}
{/snippet}

{#if gpu}
  {@const s = gpu.sensors}
  {@const mm = mem(gpu)}
  {@const hot = s.tempC}
  {@const b = badgeOf(gpu)}
  {@const shows = gpuBadgeShows(badgeKind, s)}
  {@const lim = limitOf(gpu)}
  {@const word = gpu.asleep ? tr("gpuAsleep") : undefined}
  <Tile
    title={tr("gpu")}
    icon="gpu"
    color="var(--gpu)"
    {span}
    badge={adv ? b.text : undefined}
    badgePick={caps.quick("gpu", "badge")}
    badgeTone={!b.hot || hot == null ? "neutral" : hot < 80 ? "ok" : hot < 90 ? "warn" : "bad"}
  >
    {#if m.gpus.length > 1}
      <div class="seg">
        {#each m.gpus as g, i (g.luid)}
          <button class:on={g.luid === gpu.luid} use:tip={g.name} onclick={() => (store.gpuTab = g.luid)}>
            {labels[i]}
          </button>
        {/each}
      </div>
    {/if}

    {#if adv}
      {#if show("model")}<p class="model" use:tip={gpu.name}>{gpu.name}</p>{/if}
      <div class="split">
        <div class="vis" use:tip={word ? tr("gpuAsleepTip") : ""}><Donut value={gpu.usage} text={word} color="var(--gpu)" size={96} /></div>
        <div class="kv">
          {#if show("usage") && !inBadge("gpu", shows, "usage")}<Kv label={tr("usage")} value={word ?? pc(gpu.usage)} title={word && tr("gpuAsleepTip")} />{/if}
          {#if s.tempC != null && show("temp") && !inBadge("gpu", shows, "temp")}<Kv label={tr("temperature")} value={celsius(s.tempC)} />{/if}
          {#if s.powerW != null && show("power") && !inBadge("gpu", shows, "power", gpuPowerSaysMore(s))}
            <Kv label={tr("power")} value={s.powerLimitW ? `${s.powerW.toFixed(0)} / ${s.powerLimitW.toFixed(0)} W` : `${s.powerW.toFixed(0)} W`} />
          {/if}
          {#if s.coreMhz != null && show("coreClock")}<Kv label={tr("coreClock")} value={ghz(s.coreMhz)} />{/if}
          {#if s.memMhz != null && show("memClock")}<Kv label={tr("memClock")} value={ghz(s.memMhz)} />{/if}
          {#if show("fan")}
            {#if s.fanPct != null}
              <Kv label={tr("fan")} value={pcText(s.fanPct)} />
            {:else if s.fanRpm != null}
              <Kv label={tr("fan")} value="{s.fanRpm} rpm" />
            {/if}
          {/if}
          {#if lim?.length && show("limit")}
            <Kv label={tr("limitShort")} value={gpuLineText(lim, tr)} title={gpuLineTip(lim, gpu.name, tr)} tone={limitTone(lim)} />
          {/if}
        </div>
      </div>
      <ChartStack tile="gpu" defs={chartDefs(gpu)} has={canDraw(gpu)} height={64} who="gpu" />
      {#if (gpu.vramTotal && show("vram")) || (gpu.sharedTotal && show("shared"))}
        <div class="divider"></div>
        <div class="kv" use:twoCols>
          {#if gpu.vramTotal && show("vram")}
            <Kv label={tr("vram")} value="{bytes(gpu.vramUsed)} / {bytes(gpu.vramTotal, 0)}" />
          {/if}
          {#if gpu.sharedTotal && show("shared")}
            <Kv label={tr("sharedMem")} value="{bytes(gpu.sharedUsed)} / {bytes(gpu.sharedTotal, 0)}" />
          {/if}
        </div>
      {/if}
      {@render switchedOff()}
      {#if offer}<SensorOffer kind={offer} />{/if}
    {:else}
      <div class="center" use:tip={word ? tr("gpuAsleepTip") : ""}><Donut value={gpu.usage} text={word} color="var(--gpu)" size={72} /></div>
      <Spark data={store.series[`gpu.${gpu.luid}.usage`] ?? []} times={store.times} color="var(--gpu)" max={100} fmt={pc} height={22} who="gpu" />
      <p class="sub c" use:tip={gpu.name}>{shortName(gpu.name)}</p>
      <div class="memrow">
        <div class="mh">
          <span class="sub">{mm.label}</span>
          <span class="sub nowrap">{pairBytes(mm.used, mm.total, true)}</span>
        </div>
        <Bar value={pct(mm.used, mm.total)} color="var(--gpu)" height={8} />
      </div>
      {@render switchedOff()}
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
  .off {
    display: flex;
    justify-content: space-between;
    gap: 8px;
    font-size: 11.5px;
    white-space: nowrap;
  }
  .off span {
    color: var(--muted);
    overflow: hidden;
    text-overflow: ellipsis;
  }
  .off b {
    font-weight: 600;
  }
</style>
