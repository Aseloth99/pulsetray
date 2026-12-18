<script lang="ts">
  import Tile from "../Tile.svelte";
  import Spark from "../Spark.svelte";
  import Icon from "../Icon.svelte";
  import Kv from "../Kv.svelte";
  import { twoCols } from "../kvcols";
  import ChartStack, { type ChartDef } from "../ChartStack.svelte";
  import { caps } from "../caps.svelte";
  import { tr } from "../tr";
  import { bytes, rate } from "../format";
  import { store, type Metrics } from "../metrics.svelte";
  import { settings } from "../settings.svelte";
  import { tip } from "../tipstate.svelte";
  import { bootSinceLine } from "../boot";
  import { inBadge } from "../tiledetail";

  let { m, adv, span, onHistory }: { m: Metrics; adv: boolean; span: number; onHistory?: () => void } = $props();

  const info = $derived.by(() => {
    const n = m.netAdapter;
    if (!n) return null;
    const hw = store.hw?.adapters.find((a) => a.description === n.name || a.name === n.name);
    const speed = hw?.linkMbps
      ? hw.linkMbps >= 1000
        ? `${hw.linkMbps / 1000} Gbps`
        : `${hw.linkMbps} Mbps`
      : "";
    const kind = hw?.kind === "wifi" ? "Wi-Fi" : hw?.kind === "ethernet" ? "Ethernet" : "";
    return { label: hw?.name ?? n.name, ip: n.ip, speed, badge: [kind, speed].filter(Boolean).join(" · ") };
  });
  const totals = $derived([
    { label: tr("today"), down: m.netTodayDown, up: m.netTodayUp },
    { label: tr("session"), down: m.netSessionDown, up: m.netSessionUp },
    { label: tr("sinceBoot"), down: m.netBootDown, up: m.netBootUp },
  ]);
  /** Since when "Since Boot" counts, as a line of its own under the totals (not in the narrow label column). The
   *  start of the PC is one fixed number, so the date is only worked out again when it or the language changes. */
  const bootSecs = $derived(m.bootTime ?? 0);
  const uptimeMins = $derived(Math.floor(m.uptimeSecs / 60));
  const boot = $derived(bootSinceLine(bootSecs, uptimeMins * 60, settings.lang));
  const show = (row: string) => settings.shown("network", row);
  /** Header badge: the live rates (default), their sum, today's traffic or the link. */
  const badgeKind = $derived(caps.badge("network"));
  const badge = $derived.by(() => {
    if (badgeKind === "rates") return `↓ ${rate(m.netDown)} · ↑ ${rate(m.netUp)}`;
    if (badgeKind === "total") return `↕ ${rate(m.netDown + m.netUp)}`;
    if (badgeKind === "today") return `${tr("today")} ${bytes(m.netTodayDown + m.netTodayUp)}`;
    if (badgeKind === "link") return info?.badge || undefined;
    return undefined;
  });
  const badgeTip = $derived(
    badgeKind === "today" ? `↓ ${bytes(m.netTodayDown)} · ↑ ${bytes(m.netTodayUp)}` : undefined,
  );
  // The download chart by default; upload and the total are a "+ Add chart" away (same words as the rows above).
  const CHARTS = $derived.by<Record<string, ChartDef>>(() => ({
    down: { series: "net.down", fmt: rate, bytes: true, floor: 1024, label: tr("download"), color: "var(--net)" },
    up: { series: "net.up", fmt: rate, bytes: true, floor: 1024, label: tr("upload"), color: "var(--disk)" },
    total: { series: "net.total", fmt: rate, bytes: true, floor: 1024, label: tr("netTotalRate"), color: "var(--net)" },
  }));
  /** The link speed is in the badge already when it shows the link (tiledetail.ts `badgeRows`). */
  const linkRow = $derived(show("linkSpeed") && !!info?.speed && !inBadge("network", badgeKind, "linkSpeed"));
  const kvShown = $derived(info != null && (show("adapter") || show("ip") || linkRow));
</script>

<Tile
  title={tr("network")}
  icon="network"
  color="var(--net)"
  {span}
  badge={adv ? badge : undefined}
  badgeTip={adv ? badgeTip : undefined}
  badgePick={adv ? caps.quick("network", "badge") : undefined}
>
  {#snippet actions()}
    {#if onHistory}
      <button class="icon-btn sm" aria-label={tr("dataUsage")} use:tip={tr("dataUsage")} onclick={onHistory}>
        <Icon name="history" size={14} />
      </button>
    {/if}
  {/snippet}
  {#if adv}
    <div class="stack">
      <div class="pair">
        <div class="rate">
          <span class="lab"><Icon name="arrowDown" size={12} />{tr("download")}</span>
          <b>{rate(m.netDown)}</b>
        </div>
        <div class="rate">
          <span class="lab"><Icon name="arrowUp" size={12} />{tr("upload")}</span>
          <b>{rate(m.netUp)}</b>
        </div>
      </div>
      <ChartStack tile="network" defs={CHARTS} height={56} />
    </div>
    {#if kvShown && info}
      <div class="divider"></div>
      <div class="kv" use:twoCols>
        {#if show("adapter")}<Kv label={tr("adapter")} value={info.label} />{/if}
        {#if show("ip")}<Kv label={tr("ip")} value={info.ip} />{/if}
        {#if linkRow}<Kv label={tr("linkSpeed")} value={info.speed} />{/if}
      </div>
    {/if}
    {#if show("totals")}
      <div class="divider"></div>
      <div class="totbox">
        <div class="totals">
          <span></span>
          <span class="sub h"><Icon name="arrowDown" size={11} />{tr("download")}</span>
          <span class="sub h"><Icon name="arrowUp" size={11} />{tr("upload")}</span>
          <span class="sub h">↕ {tr("total")}</span>
          {#each totals as t (t.label)}
            <span class="sub">{t.label}</span>
            <b>{bytes(t.down)}</b>
            <b>{bytes(t.up)}</b>
            <b>{bytes(t.down + t.up)}</b>
          {/each}
        </div>
        {#if boot}<p class="since" use:tip={boot.tip}>{boot.text}</p>{/if}
      </div>
    {/if}
  {:else}
    <div class="stack">
      <div class="rate">
        <span class="lab"><Icon name="arrowDown" size={12} />{tr("download")}</span>
        <b>{rate(m.netDown)}</b>
      </div>
      <Spark data={store.series["net.down"] ?? []} times={store.times} color="var(--net)" fmt={rate} bytes floor={1024} />
      <div class="rate">
        <span class="lab"><Icon name="arrowUp" size={12} />{tr("upload")}</span>
        <b>{rate(m.netUp)}</b>
      </div>
      <Spark data={store.series["net.up"] ?? []} times={store.times} color="var(--disk)" fmt={rate} bytes floor={1024} />
      <div class="today">
        <span class="sub">{tr("today")}</span>
        <span class="tot">↓ {bytes(m.netTodayDown)} · ↑ {bytes(m.netTodayUp)}</span>
      </div>
    </div>
  {/if}
</Tile>

<style>
  .today {
    display: flex;
    flex-direction: column;
    align-items: center;
    gap: 1px;
    margin-top: -2px;
  }
  .tot {
    font-weight: 600;
    font-size: 10.5px;
    white-space: nowrap;
  }
  /* Download and upload side by side: the charts below say how they went. */
  .pair {
    display: grid;
    grid-template-columns: 1fr 1fr;
    gap: 16px;
  }
  .totals {
    display: grid;
    grid-template-columns: auto 1fr 1fr 1fr;
    gap: 5px 12px;
    font-size: 11.5px;
    align-items: center;
  }
  .totals b {
    font-weight: 650;
  }
  /* The totals and, close under them, since when "Since Boot" counts: one faint small line that may wrap. */
  .totbox {
    display: flex;
    flex-direction: column;
    gap: 6px;
    min-width: 0;
  }
  .since {
    margin: 0;
    font-size: 10.5px;
    line-height: 1.3;
    color: var(--muted);
    opacity: 0.85;
    overflow-wrap: anywhere;
  }
  .h {
    display: inline-flex;
    align-items: center;
    gap: 3px;
  }
</style>
