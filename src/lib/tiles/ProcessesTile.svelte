<script module lang="ts">
  /** Rows the list shows on its own, and at most when its column has room to spare (see `extra`). */
  export const PROC_ROWS = { classic: 3, advanced: 5, maxClassic: 6, maxAdvanced: 10 };
</script>

<script lang="ts">
  import { flip } from "svelte/animate";
  import { cubicOut } from "svelte/easing";
  import Tile from "../Tile.svelte";
  import AppMenu from "../AppMenu.svelte";
  import Icon from "../Icon.svelte";
  import { ms } from "../motion.svelte";
  import { lower, tr, pcText } from "../tr";
  import { bytes, rate } from "../format";
  import type { Key } from "../i18n";
  import type { Metrics, Proc } from "../metrics.svelte";
  import { apps } from "../apps.svelte";
  import { caps } from "../caps.svelte";
  import { settings } from "../settings.svelte";
  import { tip } from "../tipstate.svelte";
  import { findGpu, gpuKey, gpuLabels, primaryGpu, procsOn } from "../gpus";
  import { SORTS, fallbackSort, visibleSorts, type Sort } from "../proccontrol";

  let {
    m,
    adv,
    span,
    extra = 0,
    onAll,
  }: {
    m: Metrics;
    adv: boolean;
    span: number;
    /** Rows that fit in what is left of the tile's column (the masonry works this out). */
    extra?: number;
    /** Opens the Apps page (every app, search, details, connections). */
    onAll?: () => void;
  } = $props();
  // Settings > Modules > Customize (advanced view): opening tab, list length, rows and the header badge.
  const show = (row: string) => !adv || settings.shown("processes", row);
  function openingTab(): Sort {
    if (!adv) return "cpu";
    const pick = settings.pickOf("processes", "tab");
    const id = pick === "last" ? settings.procTab : pick;
    return SORTS.includes(id as Sort) ? (id as Sort) : "cpu";
  }
  let sort = $state<Sort>(openingTab());
  // Without the tab bar there is no way to switch: the list follows the chosen tab (also when changed in Settings).
  $effect(() => {
    if (!show("tabs")) sort = openingTab();
  });
  function choose(id: Sort) {
    sort = id;
    menu?.close();
    if (settings.procTab !== id) {
      settings.procTab = id;
      settings.save();
    }
  }
  const badgeKind = $derived(settings.badgeOf("processes"));
  const badge = $derived(
    !adv || badgeKind === "none"
      ? undefined
      : badgeKind === "threads"
        ? m.threadCount && `${m.threadCount} ${lower(tr("threadCount"))}`
        : m.processCount && `${m.processCount} ${lower(tr("procCount"))}`,
  );

  const tabs: [Sort, Key][] = [
    ["cpu", "sortCpu"],
    ["mem", "sortMem"],
    ["disk", "sortDisk"],
    ["gpu", "sortGpu"],
  ];
  // Disk monitoring is a setting (default on). Off: the Disk sort tab disappears and the list never sorts by disk.
  const diskOn = $derived(settings.diskMonitor);
  const visible = $derived(visibleSorts(diskOn));
  const shownTabs = $derived(tabs.filter(([id]) => visible.includes(id)));
  $effect(() => {
    const next = fallbackSort(sort, diskOn);
    if (next !== sort) sort = next;
  });
  // Disk tab: what an app reads and writes apart (↓ read, ↑ write: like the network's down / up), the list still
  // sorted by the two together. An older backend sends only the sum: then that, as before.
  const split = (p: Proc): [string, string] | null =>
    p.diskRead == null || p.diskWrite == null ? null : [rate(p.diskRead), rate(p.diskWrite)];
  const value = (p: Proc): number => ({ cpu: p.cpu, mem: p.mem, disk: p.disk, gpu: p.gpu })[sort];
  const amount = (p: Proc): string => {
    switch (sort) {
      case "mem":
        return bytes(p.mem);
      case "disk":
        return rate(p.disk);
      default:
        return pcText(value(p).toFixed(1));
    }
  };
  // Several GPUs: the GPU tab gets a tab per card (like the GPU tile's), listing the apps by their load on that card
  // alone. The card is kept in the settings by name (`gpuKey`: its LUID is new after every restart); one that is gone
  // falls back to the main GPU. Without the tab bar there is no way to pick one, so the list stays the all-GPU one.
  const gpuSel = $derived(
    sort === "gpu" && show("tabs") && m.gpus.length > 1 ? (findGpu(m.gpus, settings.procGpu) ?? primaryGpu(m.gpus)) : undefined,
  );
  const gpuTabLabels = $derived(gpuLabels(m.gpus));
  function chooseGpu(luid: string) {
    menu?.close();
    const key = gpuKey(m.gpus, luid);
    if (settings.procGpu !== key) {
      settings.procGpu = key;
      settings.save();
    }
  }
  /** The chosen card's own list; undefined until the backend has measured it (then "no data yet", as at start). */
  const gpuList = $derived(gpuSel && procsOn(m.topGpuByAdapter, gpuSel.luid));
  const list = $derived(
    gpuSel ? (gpuList ?? []) : ({ cpu: m.topCpu, mem: m.topMem, disk: m.topDisk, gpu: m.topGpu }[sort] ?? []),
  );
  /** A fixed list length (Customize) shows exactly that many and doesn't fill the column's spare room. */
  const fixed = $derived(adv ? Number(settings.pickOf("processes", "length")) || 0 : 0);
  const base = $derived(fixed || (adv ? PROC_ROWS.advanced : PROC_ROWS.classic));
  const most = $derived(fixed || (adv ? PROC_ROWS.maxAdvanced : PROC_ROWS.maxClassic));
  // Idle apps would only pad the lists with zeros (CPU / GPU below 0.05 % reads "0.0%").
  const shown = (p: Proc) => (sort === "cpu" || sort === "gpu" ? value(p) >= 0.05 : value(p) > 0);
  const rows = $derived(list.filter(shown).slice(0, Math.min(most, base + Math.max(0, extra))));
  const clean = (n: string) => n.replace(/\.exe$/i, "");
  /** WSL 2 / Hyper-V: the host process (vmmem) stands for everything running inside the virtual machine. */
  const isVmHost = (n: string) => /^vmmem/i.test(n) || /^vmwp\.exe$/i.test(n);

  $effect(() => apps.request(rows));

  let menu = $state<AppMenu>();
</script>

<Tile
  title={tr("processes")}
  icon="processes"
  color="var(--cpu)"
  {span}
  badge={badge || undefined}
  badgePick={caps.quick("processes", "badge")}
>
  {#if show("tabs")}
    <div class="seg">
      {#each shownTabs as [id, key] (id)}
        <button class:on={sort === id} onclick={() => choose(id)}>{tr(key)}</button>
      {/each}
    </div>
    {#if gpuSel}
      <div class="seg gpus">
        {#each m.gpus as g, i (g.luid)}
          <button class:on={g.luid === gpuSel.luid} use:tip={g.name} onclick={() => chooseGpu(g.luid)}>
            {gpuTabLabels[i]}
          </button>
        {/each}
      </div>
    {/if}
  {:else}
    <!-- no tab bar: still say what the list is sorted by (CPU and GPU both read "12.3%") -->
    <p class="sub">{tr("sortedBy")}: {tr(tabs.find(([id]) => id === sort)?.[1] ?? "sortCpu")}</p>
  {/if}
  {#if rows.length === 0}
    <!-- a card the apps leave alone (an idle iGPU) is not "no data yet" -->
    <p class="sub">{tr(gpuList ? "gpuNoApps" : "noData")}</p>
  {:else}
    {#each rows as p, i (p.name)}
      {@const info = apps.info[p.name]}
      <div
        class="row"
        class:menu-on={menu?.openFor() === p.name}
        animate:flip={{ duration: ms(250), easing: cubicOut }}
        data-extra={i >= base ? "" : undefined}
        role="listitem"
        oncontextmenu={(e) => menu?.open(e, p)}
      >
        <!-- the classic tile is narrow: the "×24" counter (it would break "chrome" in two) is only in the tooltip -->
        <span class="name" use:tip={`${info?.path ?? p.name}${p.count > 1 ? ` (×${p.count})` : ""}${isVmHost(p.name) ? `\n${tr("vmHostTip")}` : ""}`}>
          {#if !show("icons")}
            <!-- no icon -->
          {:else if info?.icon}
            <img class="ic" src={info.icon} alt="" width="16" height="16" />
          {:else}
            <span class="ic ph" aria-hidden="true">{clean(p.name).charAt(0).toUpperCase()}</span>
          {/if}
          <span class="n">{clean(p.name)}</span>{#if p.count > 1 && adv && show("multi")}<em>×{p.count}</em>{/if}
        </span>
        {#if sort === "disk" && split(p)}
          {@const [rd, wr] = split(p)!}
          <b class="io" use:tip={`${tr("read")} ${rd} · ${tr("write")} ${wr}`}
            ><span class="rw">↓ {rd}</span><span class="rw">↑ {wr}</span><span class="sum">{amount(p)}</span></b
          >
        {:else}
          <b>{amount(p)}</b>
        {/if}
      </div>
    {/each}
  {/if}
  {#if onAll}
    <!-- below the list, not in the header: the classic tile's title has no room beside a button -->
    <button class="all" use:tip={tr("appsAllTip")} onclick={onAll}>{tr("appsAll")}<Icon name="next" size={11} /></button>
  {/if}
</Tile>

<AppMenu bind:this={menu} />

<style>
  .all {
    display: inline-flex;
    align-items: center;
    align-self: center;
    gap: 3px;
    padding: 2px 8px;
    margin: 1px 0 -4px;
    border-radius: 7px;
    font-size: 11px;
    color: var(--muted);
  }
  .all:hover {
    color: var(--text);
    background: color-mix(in srgb, var(--muted) 14%, transparent);
  }
  .seg {
    display: flex;
    padding: 3px;
    border-radius: 11px;
    box-shadow: var(--inset-sm);
    gap: 2px;
    align-self: stretch;
  }
  .seg button {
    flex: 1;
    padding: 3px 2px;
    border-radius: 8px;
    font-size: 10.5px;
    white-space: nowrap;
    color: var(--muted);
  }
  .seg button.on {
    box-shadow: var(--raised-sm);
    color: var(--text);
    font-weight: 600;
  }
  /* the GPU tile's card tabs: as wide as the names, wrapping when they don't fit */
  .seg.gpus {
    flex-wrap: wrap;
    align-self: flex-start;
    max-width: 100%;
  }
  .seg.gpus button {
    flex: none;
    padding: 3px 9px;
    font-size: 11px;
    max-width: 100%;
    overflow: hidden;
    text-overflow: ellipsis;
  }
  .row {
    display: flex;
    justify-content: space-between;
    align-items: center;
    gap: 10px;
    font-size: 12px;
    border-radius: 6px;
    margin: 0 -4px;
    padding: 0 4px;
  }
  /* a size container: a row too narrow for the read / write pair and the name shows the total instead (below) */
  .row {
    container: approw / inline-size;
  }
  .row.menu-on {
    background: color-mix(in srgb, var(--muted) 14%, transparent);
  }
  /* Uzun uygulama adı en çok 2 satıra bölünür; "×9" sayacı her zaman görünür kalır (eskiden adla birlikte kırpılıyordu). */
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
    display: -webkit-box;
    -webkit-line-clamp: 2;
    line-clamp: 2;
    -webkit-box-orient: vertical;
    overflow: hidden;
    overflow-wrap: anywhere;
  }
  em {
    flex: none;
    font-style: normal;
    font-size: 10.5px;
    color: var(--muted);
  }
  b {
    font-weight: 650;
    flex: none;
  }
  /* ↓ read and ↑ write side by side; fixed widths keep the columns still while the numbers change */
  b.io {
    display: flex;
    gap: 6px;
  }
  /* 5.9em = the widest value ("↓ 999.9 KB/s", 69 px at 12 px) */
  b.io .rw {
    min-width: 5.9em;
    text-align: right;
    white-space: nowrap;
    font-variant-numeric: tabular-nums;
  }
  b.io .sum {
    display: none;
  }
  /* Narrow (the classic tile, a narrow advanced column): the total, as before, on one line, so the row keeps its
     height (the extra-rows maths in +page.svelte measures rows on any tab) and the name its room; read and write
     are in the tooltip. Stacking the pair instead made each row a line taller on this tab only. */
  @container approw (max-width: 270px) {
    b.io .rw {
      display: none;
    }
    b.io .sum {
      display: inline;
    }
  }
</style>
