<script lang="ts">
  import Tile from "../Tile.svelte";
  import Bar from "../Bar.svelte";
  import Kv from "../Kv.svelte";
  import KvPair from "../KvPair.svelte";
  import { twoCols } from "../kvcols";
  import { lower, tr, pc, spanText } from "../tr";
  import type { Key } from "../i18n";
  import ChartStack, { type ChartDef } from "../ChartStack.svelte";
  import Icon from "../Icon.svelte";
  import OptionMenu from "../OptionMenu.svelte";
  import { rate, pct, size, sizePair, namesSize, celsius, trPossessive } from "../format";
  import { MAX_TABS, ownsMount, tabLabel, fullLabel, seriesPrefix, diskKey, findDisk } from "../disks";
  import { coveredBy, inBadge, type QuickPick } from "../tiledetail";
  import { driveThrottle, tmtLines, THROTTLE_TEXT, type DriveThrottle } from "../limits";
  import { settings } from "../settings.svelte";
  import { caps } from "../caps.svelte";
  import { store, type Metrics, type DiskHealth } from "../metrics.svelte";
  import { tip } from "../tipstate.svelte";
  import { offerKind } from "../sensors";
  import SensorOffer from "../SensorOffer.svelte";

  let { m, adv, span }: { m: Metrics; adv: boolean; span: number } = $props();
  const label = (mount: string) => mount.replace(/[\\/]+$/, "") || mount;
  const show = (row: string) => !adv || settings.shown("disk", row);

  // --- Several physical disks: tabs (or a list when there are many) to look at one of them, and a line per disk
  const phys = $derived(m.physDisks ?? []);
  const modelOfDisk = (index: number) => store.hw?.drives.find((d) => d.index === index)?.model;
  const diskTab = (p: (typeof phys)[number]) => tabLabel(p, modelOfDisk(p.index), tr("disk"));
  const diskFull = (p: (typeof phys)[number]) => fullLabel(p, modelOfDisk(p.index), tr("disk"));
  const tabsOn = $derived(adv && phys.length >= 2 && settings.shown("disk", "tabs"));
  /** The disk being looked at (`diskKey`, kept in the settings so it is the same after a restart); `null` = all
   * together. A disk that is gone shows everything again. */
  const sel = $derived(tabsOn ? findDisk(phys, settings.diskTab) : undefined);
  function choose(p: (typeof phys)[number] | null) {
    const key = p ? diskKey(p) : null;
    if (settings.diskTab !== key) {
      settings.diskTab = key;
      settings.save();
    }
  }
  const diskPick = $derived<QuickPick>({
    options: [{ id: "all", label: tr("allDisks") }, ...phys.map((p) => ({ id: String(p.index), label: diskFull(p) }))],
    value: sel ? String(sel.index) : "all",
    set: (id) => choose(id === "all" ? null : (phys.find((p) => String(p.index) === id) ?? null)),
    tip: tr("pickDiskTip"),
  });
  const all = $derived(adv ? m.disks : m.disks.slice(0, 3));
  /** The volumes shown: those of the chosen disk, or all. */
  const drives = $derived(sel ? all.filter((d) => ownsMount(sel, d.mount)) : all);
  /** The numbers shown: the chosen disk's, or the sum of all. */
  const cur = $derived(sel ?? { active: m.diskActive, read: m.diskRead, write: m.diskWrite });
  /** With several disks the numbers of "all" are sums: say so on hover. */
  const sum = $derived(!sel && phys.length >= 2 ? tr("diskTotalTip") : undefined);
  const perDiskOn = $derived(show("perDisk") && !sel && phys.length >= 2);
  /** The model rows say what the per-disk list says (name, size, bus), so with that list they step aside. */
  const models = $derived(perDiskOn ? [] : (store.hw?.drives ?? []).filter((p) => !sel || p.index === sel.index));
  // chart names are the same words as the options in Settings (Active / Read / Write)
  const CHARTS = $derived.by<Record<string, ChartDef>>(() => {
    const sp = seriesPrefix(sel);
    const color = "var(--disk)";
    return {
      active: { series: `${sp}active`, fmt: pc, max: 100, label: tr("active"), color },
      read: { series: `${sp}read`, fmt: rate, bytes: true, floor: 1024, label: tr("read"), color },
      write: { series: `${sp}write`, fmt: rate, bytes: true, floor: 1024, label: tr("write"), color },
    };
  });
  /** A nearly full drive turns its bar red (Windows itself warns at 90 %). */
  const FULL_PCT = 90;

  // --- Disk sağlığı (NVMe sağlık kaydı + sıcaklık; diskhealth.rs) ---
  const health = $derived(m.diskHealth ?? []);
  const fill = (key: Key, n: string | number, m2: string | number = "") =>
    tr(key).replace("{n}", String(n)).replace("{s}", trPossessive(n)).replace("{m}", String(m2));
  const count = (n: number) => n.toLocaleString(settings.lang === "tr" ? "tr-TR" : "en-US");
  const modelOf = (h: DiskHealth) =>
    store.hw?.drives.find((d) => d.index === h.index)?.model || `${tr("drives")} ${h.index}`;
  const STATUS: Record<string, { key: Key; tone: string }> = {
    good: { key: "healthGood", tone: "ok" },
    warn: { key: "healthWarn", tone: "warn" },
    bad: { key: "healthBad", tone: "bad" },
  };
  function tempTone(h: DiskHealth): string {
    if (h.tempC == null) return "";
    if (h.critC != null && h.tempC >= h.critC) return "bad";
    if (h.warnC != null && h.tempC >= h.warnC) return "warn";
    return "";
  }
  /** Decimal units, like the drive makers (TBW warranty) and Samsung Magician / CrystalDiskInfo: 53.9 TB, not 49.0. */
  const decimal = (n: number) => (n >= 1e12 ? `${(n / 1e12).toFixed(1)} TB` : `${(n / 1e9).toFixed(0)} GB`);
  function summary(h: DiskHealth): string {
    const n = h.nvme;
    if (!n) return "";
    return [fill("wearUsed", n.usedPct), fill("dataWritten", decimal(n.writtenBytes)), fill("hoursOn", count(n.powerOnHours))].join(" · ");
  }
  function details(h: DiskHealth): string {
    const n = h.nvme;
    const lines = [modelOf(h)];
    // what the slowdown line means, while there is one (it goes with the "Heat Slowdown" row)
    const now = show("throttle") ? driveThrottle(h) : null;
    if (now) lines.push(throttleTip(h, now));
    if (n) {
      if (n.criticalWarning) lines.push(tr("criticalWarning"));
      lines.push(
        fill("spareLeft", n.sparePct, n.spareThresholdPct),
        fill("mediaErrors", n.mediaErrors),
        fill("unsafeShutdowns", n.unsafeShutdowns),
        fill("powerCycles", n.powerCycles.toLocaleString()),
        fill("dataRead", decimal(n.readBytes)),
        ...tmtLines(n, tr, spanText, count),
      );
    }
    if (h.warnC != null && h.critC != null) lines.push(fill("tempLimits", celsius(h.warnC), celsius(h.critC)));
    return lines.join("\n");
  }
  // --- Isıdan yavaşlama (limits.ts `driveThrottle`): only while it happens, in the warning colour
  function throttleTip(h: DiskHealth, k: DriveThrottle): string {
    return k === "hot" ? tr("throttleHotTip").replace("{n}", celsius(h.warnC as number)) : tr("throttleTip");
  }

  const shownHealth = $derived(sel ? health.filter((h) => h.index === sel.index) : health);
  /** The drives slowing down because of heat (or at their warning temperature) among those the tile shows. */
  const throttling = $derived(
    shownHealth.map((h) => ({ h, k: driveThrottle(h) })).filter((x): x is { h: DiskHealth; k: DriveThrottle } => x.k != null),
  );
  /** Disks that don't answer the health query (typically behind a USB bridge): named, so their absence isn't a mystery. */
  const unread = $derived(
    (store.hw?.drives ?? []).filter(
      (d) => d.index != null && !health.some((h) => h.index === d.index) && (!sel || d.index === sel.index),
    ),
  );
  /** The badge follows what the tile shows: all disks, or the chosen one. */
  const hottest = $derived(
    shownHealth.filter((h) => h.tempC != null).sort((a, b) => (b.tempC as number) - (a.tempC as number))[0],
  );
  const badgeKind = $derived(caps.badge("disk"));
  /** What the badge really shows: a drive temperature only when one is read (tiledetail.ts `badgeRows`). */
  const badgeShows = $derived(!adv ? "none" : badgeKind === "temp" && !hottest ? "none" : badgeKind);
  /** A row whose value another row that is on already shows (the drives' temperatures in the health list). */
  const covered = (row: string) => {
    const by = coveredBy("disk", row);
    return !!by && show(by);
  };
  const activeRow = $derived(show("active") && !inBadge("disk", badgeShows, "active"));
  // Only where the temperature is not already on screen: not in the badge, not in the health list below.
  const tempRow = $derived(!!hottest && show("temp") && !inBadge("disk", badgeShows, "temp") && !covered("temp"));
  /** Drives slowing down because of heat get a line of their own when the health list (which names it) is off. */
  const throttleRows = $derived(adv && show("throttle") && !covered("throttle") ? throttling : []);
  // A row that says what the header badge already says is left out (the badge is right above it).
  const kvShown = $derived(
    activeRow || show("read") || show("write") || tempRow || (show("models") && models.length > 0),
  );
  // Values Windows does not give here can come from sensor support: a small offer where one is missing (sensors.ts).
  // The drives' temperatures show in the health list and in the badge.
  const offer = $derived(
    adv
      ? offerKind({
          tile: "disk",
          missing: caps.missing,
          shown: (opt) => opt === "temp" && (show("health") || show("temp") || settings.badgeOf("disk") === "temp"),
          lhmOn: settings.lhm,
          report: m.sensors,
          hidden: { install: settings.sensorOfferHidden, migrate: settings.sensorMigrateHidden },
        })
      : null,
  );
</script>

{#snippet pdRow(p: (typeof phys)[number])}
  <span class="pdh">
    <span class="pdn"><b>{p.letters || diskTab(p)}</b>{#if p.letters && modelOfDisk(p.index)}<em>{modelOfDisk(p.index)}</em>{/if}</span>
    <span class="pda">{pc(p.active)}</span>
  </span>
  <Bar value={p.active} color="var(--disk)" height={5} />
  <span class="pdr">{tr("read")} {rate(p.read)} · {tr("write")} {rate(p.write)}</span>
{/snippet}

<Tile
  title={tr("disk")}
  icon="disk"
  color="var(--disk)"
  {span}
  badge={!adv
    ? undefined
    : badgeKind === "active"
      ? `${pc(cur.active)} ${lower(tr("active"))}`
      : badgeKind === "temp" && hottest
        ? celsius(hottest.tempC as number)
        : undefined}
  badgeTone={badgeKind === "temp" && hottest
    ? ((tempTone(hottest) || "ok") as "ok" | "warn" | "bad")
    : cur.active > 90
      ? "bad"
      : cur.active > 70
        ? "warn"
        : "neutral"}
  badgeTip={badgeKind === "temp" && hottest ? `${tr("driveTemp")} · ${modelOf(hottest)}` : undefined}
  badgePick={caps.quick("disk", "badge")}
>
  {#if tabsOn}
    {#if phys.length <= MAX_TABS}
      <div class="seg" role="group" aria-label={tr("pickDiskTip")}>
        <button class:on={!sel} use:tip={tr("allDisksTip")} onclick={() => choose(null)}>{tr("allDisks")}</button>
        {#each phys as p (p.index)}
          <button class:on={sel?.index === p.index} use:tip={diskFull(p)} onclick={() => choose(p)}>
            {diskTab(p)}
          </button>
        {/each}
      </div>
    {:else}
      <OptionMenu pick={diskPick} align="start">
        {#snippet trigger({ toggle, open })}
          <button type="button" class="drop" aria-haspopup="menu" aria-expanded={open} use:tip={diskPick.tip} onclick={toggle}>
            <span>{sel ? diskFull(sel) : tr("allDisks")}</span><Icon name="down" size={10} />
          </button>
        {/snippet}
      </OptionMenu>
    {/if}
  {/if}

  {#each show("drives") ? drives : [] as d, i (i)}
    <div class="bar-row">
      <div class="bar-head">
        <span>
          {label(d.mount)}
          {#if adv}<em>{[d.kind, d.fs].filter(Boolean).join(" · ")}</em>{/if}
        </span>
        <span class="sub">
          {adv ? `${size(d.total - d.used)} ${tr("free")} · ` : ""}{sizePair(d.used, d.total)}
        </span>
      </div>
      <Bar value={pct(d.used, d.total)} color={pct(d.used, d.total) >= FULL_PCT ? "var(--danger)" : "var(--disk)"} />
    </div>
  {/each}

  {#if adv}
    <ChartStack tile="disk" defs={CHARTS} height={56} who={sel ? undefined : "disk"} />
    {#each throttleRows as { h, k } (h.index)}
      <div class="throttle" use:tip={details(h)}>
        <span class="tname">{modelOf(h)}</span>
        <span class="tstate">{tr(THROTTLE_TEXT[k])}</span>
      </div>
    {/each}
    {#if kvShown}
      <div class="divider"></div>
      <div class="kv dense" use:twoCols>
        {#if activeRow}<Kv label={tr("active")} value={pc(cur.active)} title={sum} />{/if}
        <!-- read and write side by side on one line, whatever the width (like the classic view's line) -->
        {#if show("read") && show("write")}
          <KvPair a={[tr("read"), rate(cur.read)]} b={[tr("write"), rate(cur.write)]} title={sum} />
        {:else if show("read")}
          <Kv label={tr("read")} value={rate(cur.read)} title={sum} />
        {:else if show("write")}
          <Kv label={tr("write")} value={rate(cur.write)} title={sum} />
        {/if}
        {#if tempRow && hottest}
          <Kv label={tr("temperature")} value={celsius(hottest.tempC as number)} title={`${tr("driveTemp")} · ${modelOf(hottest)}`} />
        {/if}
        {#if show("models")}
          {#each models as p, i (i)}
            <Kv
              label={p.media || tr("drives")}
              value={[p.model, namesSize(p.model) ? "" : size(p.size), p.bus].filter(Boolean).join(" · ")}
              wrap
            />
          {/each}
        {/if}
      </div>
    {/if}
    {#if perDiskOn}
      <div class="divider"></div>
      <span class="sub">{tr("perDisk")}</span>
      {#each phys as p (p.index)}
        {#if tabsOn}
          <button type="button" class="pd" use:tip={`${diskFull(p)}\n${tr("diskOpenTip")}`} onclick={() => choose(p)}>
            {@render pdRow(p)}
          </button>
        {:else}
          <div class="pd" use:tip={diskFull(p)}>{@render pdRow(p)}</div>
        {/if}
      {/each}
    {/if}
    {#if show("health") && (shownHealth.length || unread.length)}
      <div class="divider"></div>
      <span class="sub">{tr("diskHealth")}</span>
      {#each shownHealth as h (h.index)}
        <div class="health" use:tip={details(h)}>
          <div class="hrow">
            <span class="hname">{modelOf(h)}</span>
            <span class="hval">
              {#if STATUS[h.status]}<b class="pill {STATUS[h.status].tone}">{tr(STATUS[h.status].key)}</b>{/if}
              {#if h.tempC != null}<span class="temp {tempTone(h)}">{celsius(h.tempC)}</span>{/if}
            </span>
          </div>
          {#if show("throttle") && driveThrottle(h)}
            {@const k = driveThrottle(h) as DriveThrottle}
            <span class="hsum tstate">{tr(THROTTLE_TEXT[k])}</span>
          {/if}
          {#if summary(h)}<span class="hsum">{summary(h)}</span>{/if}
        </div>
      {/each}
      {#each unread as d (d.index)}
        <div class="health" use:tip={tr("healthUnreadTip")}>
          <div class="hrow">
            <span class="hname">{d.model || `${tr("drives")} ${d.index}`}</span>
            <span class="hval"><span class="hsum">{tr("healthUnread")}</span></span>
          </div>
        </div>
      {/each}
    {/if}
    {#if offer}<SensorOffer kind={offer} />{/if}
  {:else}
    <div class="rw">
      <span>{tr("read")} <b>{rate(m.diskRead)}</b></span>
      <span>{tr("write")} <b>{rate(m.diskWrite)}</b></span>
    </div>
  {/if}
</Tile>

<style>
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
  /* many disks: one button that opens the list (OptionMenu) */
  .drop {
    align-self: flex-start;
    display: inline-flex;
    align-items: center;
    gap: 6px;
    max-width: 100%;
    border: 0;
    background: transparent;
    font: inherit;
    font-size: 11px;
    font-weight: 600;
    color: var(--text);
    padding: 5px 10px;
    border-radius: 10px;
    box-shadow: var(--raised-sm);
    cursor: pointer;
  }
  .drop span {
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .drop:hover,
  .drop[aria-expanded="true"] {
    box-shadow: var(--inset-sm);
  }
  /* one line per physical disk: name and load, a bar, then what it reads and writes */
  .pd {
    display: flex;
    flex-direction: column;
    gap: 3px;
    min-width: 0;
    border: 0;
    background: transparent;
    font: inherit;
    color: inherit;
    text-align: left;
    padding: 2px 0;
    border-radius: 8px;
  }
  button.pd {
    cursor: pointer;
  }
  button.pd:hover,
  button.pd:focus-visible {
    outline: none;
    box-shadow: var(--inset-sm);
  }
  .pdh {
    display: flex;
    justify-content: space-between;
    align-items: baseline;
    gap: 8px;
    font-size: 11.5px;
    min-width: 0;
  }
  .pdn {
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .pdn b {
    font-weight: 650;
  }
  .pda {
    flex: none;
    font-weight: 600;
  }
  .pdr {
    font-size: 10.5px;
    color: var(--muted);
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .bar-row {
    display: flex;
    flex-direction: column;
    gap: 4px;
  }
  .bar-head {
    display: flex;
    justify-content: space-between;
    gap: 6px;
    font-weight: 600;
    font-size: 12px;
  }
  em {
    font-style: normal;
    font-weight: 400;
    font-size: 10.5px;
    color: var(--muted);
    margin-left: 4px;
  }
  .rw {
    display: flex;
    justify-content: space-between;
    font-size: 10.5px;
    color: var(--muted);
    margin-top: auto;
  }
  .rw b {
    display: block;
    color: var(--text);
    font-weight: 600;
  }
  .health {
    display: flex;
    flex-direction: column;
    gap: 2px;
    min-width: 0;
  }
  .hrow {
    display: flex;
    justify-content: space-between;
    align-items: center;
    gap: 8px;
    font-size: 11.5px;
    min-width: 0;
  }
  .hname {
    font-weight: 600;
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .hval {
    flex: none;
    display: inline-flex;
    align-items: center;
    gap: 6px;
  }
  .pill {
    font-size: 10px;
    font-weight: 700;
    padding: 1px 7px;
    border-radius: 999px;
    background: var(--bg);
    box-shadow: var(--inset-sm);
  }
  .pill.ok {
    color: var(--ok-text);
  }
  .pill.warn {
    color: var(--warn-text);
  }
  .pill.bad {
    color: var(--danger);
  }
  .temp {
    font-weight: 600;
  }
  .temp.warn {
    color: var(--warn-text);
  }
  .temp.bad {
    color: var(--danger);
  }
  .hsum {
    font-size: 10.5px;
    color: var(--muted);
    min-width: 0;
    overflow-wrap: anywhere;
  }
  /* a drive slowing itself down because of heat (or at its warning temperature): only while it is so */
  .tstate {
    color: var(--warn-text);
    font-weight: 600;
  }
  .throttle {
    display: flex;
    justify-content: space-between;
    align-items: baseline;
    gap: 8px;
    font-size: 11.5px;
    min-width: 0;
  }
  .throttle .tname {
    color: var(--muted);
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .throttle .tstate {
    flex: none;
  }
</style>
