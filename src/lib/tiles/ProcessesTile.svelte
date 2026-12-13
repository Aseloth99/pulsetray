<script module lang="ts">
  /** Rows the list shows on its own, and at most when its column has room to spare (see `extra`). */
  export const PROC_ROWS = { classic: 3, advanced: 5, maxClassic: 6, maxAdvanced: 10 };
</script>

<script lang="ts">
  import { invoke } from "@tauri-apps/api/core";
  import { flip } from "svelte/animate";
  import { cubicOut } from "svelte/easing";
  import Tile from "../Tile.svelte";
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
  import {
    PRIORITIES,
    SORTS,
    coresForApply,
    fallbackSort,
    priorityKey,
    resultKey,
    toggleCoreIndex,
    visibleSorts,
    type ControlInfo,
    type ControlResult,
    type Sort,
  } from "../proccontrol";

  let {
    m,
    adv,
    span,
    extra = 0,
  }: {
    m: Metrics;
    adv: boolean;
    span: number;
    /** Rows that fit in what is left of the tile's column (the masonry works this out). */
    extra?: number;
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
    closeMenu();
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
    closeMenu();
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

  // ---- right-click menu: open the file location, set priority / CPU cores, end the app (asks once more first)
  type Sub = "priority" | "cores";
  type Menu = {
    name: string;
    pids: number[];
    count: number;
    x: number;
    y: number;
    confirm: boolean;
    msg: string;
    bad: boolean;
    /** Which submenu is open (priority or the core picker), or none. */
    sub: Sub | null;
    /** The backend's reading, once it arrives (null while loading or when it couldn't be read). */
    info: ControlInfo | null;
    /** The cores chosen in the picker (by index); edited locally, applied on "Apply". */
    sel: number[];
  };
  const prioLabel = (id: string | null): string => {
    const key = priorityKey(id);
    return key ? tr(key) : "";
  };
  let menu = $state<Menu | null>(null);
  let menuEl = $state<HTMLElement>();
  let menuW = $state(0);
  let menuH = $state(0);
  let closeTimer: ReturnType<typeof setTimeout> | undefined;
  const menuPos = $derived.by(() => {
    if (!menu) return { left: 0, top: 0 };
    const margin = 8;
    const left = Math.min(menu.x, window.innerWidth - (menuW || 200) - margin);
    const top = menu.y + (menuH || 90) + margin > window.innerHeight ? menu.y - (menuH || 90) : menu.y;
    return { left: Math.max(margin, left), top: Math.max(margin, top) };
  });

  function openMenu(e: MouseEvent, p: Proc) {
    e.preventDefault();
    clearTimeout(closeTimer);
    const pids = [...p.pids];
    menu = { name: p.name, pids, count: p.count, x: e.clientX, y: e.clientY, confirm: false, msg: "", bad: false, sub: null, info: null, sel: [] };
    // Read the current priority / cores so the submenus can show them. The pids array identity survives the
    // spreads below, so a stale answer for a menu that has since been replaced is dropped.
    invoke<ControlInfo>("proc_control_info", { name: p.name, pids })
      .then((info) => {
        if (menu?.pids === pids) menu = { ...menu, info, sel: info.cores.filter((c) => c.on).map((c) => c.index) };
      })
      .catch(() => {});
  }
  function closeMenu() {
    clearTimeout(closeTimer);
    menu = null;
  }
  // ---- priority / CPU cores
  function openSub(sub: Sub) {
    if (!menu) return;
    menu = { ...menu, sub, sel: menu.info ? menu.info.cores.filter((c) => c.on).map((c) => c.index) : [] };
  }
  function back() {
    if (menu) menu = { ...menu, sub: null, confirm: false };
  }
  function finish(target: Menu, r: ControlResult) {
    if (menu?.pids !== target.pids) return;
    const { key, bad } = resultKey(r);
    menu = { ...target, sub: null, confirm: false, msg: tr(key), bad };
    closeTimer = setTimeout(closeMenu, 1600);
  }
  async function setPriority(id: string) {
    if (!menu) return;
    const target = menu;
    const r = await invoke<ControlResult>("set_proc_priority", { name: target.name, pids: target.pids, priority: id }).catch(
      () => ({ done: 0, denied: 0, failed: target.pids.length, own: 0 }),
    );
    finish(target, r);
  }
  function toggleCore(index: number) {
    if (!menu) return;
    menu = { ...menu, sel: toggleCoreIndex(menu.sel, index) };
  }
  function allCores() {
    if (menu) menu = { ...menu, sel: [] }; // an empty selection means "all cores" on the backend
  }
  async function applyCores() {
    if (!menu) return;
    const target = menu;
    // A selection of every core is sent as "all cores" (empty): the backend resets to the full mask.
    const cores = coresForApply(target.sel, target.info?.cores.length ?? 0);
    const r = await invoke<ControlResult>("set_proc_affinity", { name: target.name, pids: target.pids, cores }).catch(
      () => ({ done: 0, denied: 0, failed: target.pids.length, own: 0 }),
    );
    finish(target, r);
  }
  async function reveal() {
    if (!menu) return;
    const ok = await invoke<boolean>("reveal_app", { pids: menu.pids }).catch(() => false);
    if (ok) closeMenu();
    else if (menu) menu = { ...menu, msg: tr("appNoPath"), bad: true };
  }
  async function endTask() {
    if (!menu) return;
    if (!menu.confirm) {
      menu = { ...menu, confirm: true };
      return;
    }
    const target = menu;
    const r = await invoke<{ ended: number; failed: number; own: number }>("end_app", { name: target.name, pids: target.pids }).catch(
      () => ({ ended: 0, failed: target.pids.length, own: 0 }),
    );
    if (menu !== target && menu?.name !== target.name) return;
    const msg =
      r.ended > 0 && r.failed === 0 && r.own === 0
        ? tr("appEnded")
        : r.ended > 0
          ? tr("appEndedSome").replace("{n}", String(r.ended)).replace("{m}", String(r.ended + r.failed + r.own))
          : r.own > 0 && r.failed === 0
            ? tr("appEndOwn")
            : tr("appEndFailed");
    menu = { ...target, confirm: false, msg, bad: r.ended === 0 };
    closeTimer = setTimeout(closeMenu, 1600);
  }
  function onWindowDown(e: PointerEvent) {
    if (menu && menuEl && !menuEl.contains(e.target as Node)) closeMenu();
  }
  // Capture phase, so Escape closes the menu instead of hiding the whole popup; scrolling the tiles closes it too.
  const open = $derived(menu !== null);
  $effect(() => {
    if (!open) return;
    const onKey = (e: KeyboardEvent) => {
      if (e.key !== "Escape") return;
      e.stopImmediatePropagation();
      e.preventDefault();
      closeMenu();
    };
    window.addEventListener("keydown", onKey, true);
    window.addEventListener("scroll", closeMenu, true);
    return () => {
      window.removeEventListener("keydown", onKey, true);
      window.removeEventListener("scroll", closeMenu, true);
    };
  });
  /** The popup's card clips its content (and contains fixed elements): the menu lives on <body> instead. */
  function portal(node: HTMLElement) {
    document.body.appendChild(node);
    return { destroy: () => node.remove() };
  }
  $effect(() => () => clearTimeout(closeTimer));
</script>

<!-- Not on resize: the popup re-fits its height whenever the list changes length. -->
<svelte:window onpointerdown={onWindowDown} onblur={closeMenu} />
<svelte:document onvisibilitychange={closeMenu} />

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
        class:menu-on={menu?.name === p.name}
        animate:flip={{ duration: ms(250), easing: cubicOut }}
        data-extra={i >= base ? "" : undefined}
        role="listitem"
        oncontextmenu={(e) => openMenu(e, p)}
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
</Tile>

{#if menu}
  <div
    class="ctx"
    role="menu"
    tabindex="-1"
    use:portal
    bind:this={menuEl}
    bind:clientWidth={menuW}
    bind:clientHeight={menuH}
    style="left:{menuPos.left}px;top:{menuPos.top}px"
  >
    <p class="who">{clean(menu.name)}{#if menu.count > 1}&nbsp;<em>×{menu.count}</em>{/if}</p>
    {#if menu.msg}
      <p class="msg" class:bad={menu.bad}>{menu.msg}</p>
    {:else if menu.sub === "priority"}
      <button role="menuitem" class="back" onclick={back}>
        <Icon name="back" size={14} />
        {tr("appPriority")}
      </button>
      {#each PRIORITIES as [id, key] (id)}
        <button role="menuitemradio" aria-checked={menu.info?.priority === id} class="pick" onclick={() => setPriority(id)}>
          <span class="dot" class:on={menu.info?.priority === id}></span>
          {tr(key)}
        </button>
      {/each}
    {:else if menu.sub === "cores"}
      <button role="menuitem" class="back" onclick={back}>
        <Icon name="back" size={14} />
        {tr("appCores")}
      </button>
      {#if menu.info && menu.info.cores.length}
        <div class="cores" role="group">
          {#each menu.info.cores as c (c.index)}
            <button
              type="button"
              class="core"
              class:on={menu.sel.includes(c.index)}
              aria-pressed={menu.sel.includes(c.index)}
              use:tip={tr("coreNum").replace("{n}", String(c.index))}
              onclick={() => toggleCore(c.index)}
            >
              {c.index}
            </button>
          {/each}
        </div>
        {#if menu.info.multiGroup}<p class="note">{tr("coresGroupNote")}</p>{/if}
        <div class="corebtns">
          <button type="button" class="ghost" onclick={allCores}>{tr("coresAll")}</button>
          <button type="button" class="apply" onclick={applyCores}>{tr("coresApply")}</button>
        </div>
      {:else}
        <p class="msg bad">{tr("ctrlUnavailable")}</p>
      {/if}
    {:else}
      <button role="menuitem" disabled={apps.info[menu.name] != null && !apps.info[menu.name].path} onclick={reveal}>
        <Icon name="folder" size={14} />
        {tr("appReveal")}
      </button>
      <button role="menuitem" class="sub" onclick={() => openSub("priority")}>
        <Icon name="bolt" size={14} />
        <span class="lbl">{tr("appPriority")}</span>
        {#if menu.info?.priority}<em>{prioLabel(menu.info.priority)}</em>{/if}
        <Icon name="next" size={12} />
      </button>
      <button role="menuitem" class="sub" onclick={() => openSub("cores")}>
        <Icon name="cpu" size={14} />
        <span class="lbl">{tr("appCores")}</span>
        <Icon name="next" size={12} />
      </button>
      <button role="menuitem" class="danger" class:confirm={menu.confirm} onclick={endTask}>
        <Icon name="x" size={14} />
        {menu.confirm
          ? menu.count > 1
            ? tr("appEndConfirmN").replace("{n}", String(menu.count))
            : tr("appEndConfirm")
          : tr("appEnd")}
      </button>
    {/if}
  </div>
{/if}

<style>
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
  .ctx {
    position: fixed;
    z-index: 90;
    min-width: 170px;
    max-width: 240px;
    padding: 6px;
    border-radius: 12px;
    background: var(--bg);
    box-shadow:
      var(--raised),
      0 0 0 1px color-mix(in srgb, var(--lo) 55%, transparent);
    display: flex;
    flex-direction: column;
    gap: 2px;
  }
  .who {
    padding: 3px 8px 5px;
    font-size: 11px;
    font-weight: 600;
    color: var(--muted);
    overflow-wrap: anywhere;
  }
  .who em {
    font-size: 10.5px;
  }
  .ctx button {
    display: flex;
    align-items: center;
    gap: 8px;
    text-align: left;
    padding: 6px 8px;
    border-radius: 8px;
    font-size: 12px;
    color: var(--text);
  }
  .ctx button:hover:not(:disabled),
  .ctx button:focus-visible {
    background: color-mix(in srgb, var(--muted) 16%, transparent);
  }
  .ctx button:disabled {
    color: var(--muted);
    opacity: 0.6;
  }
  .ctx button :global(svg) {
    flex: none;
    color: var(--disk);
  }
  .ctx button:disabled :global(svg) {
    color: var(--muted);
  }
  .ctx button.danger {
    color: var(--bad-text);
  }
  .ctx button.danger :global(svg) {
    color: var(--danger);
  }
  .ctx button.confirm {
    background: color-mix(in srgb, var(--danger) 16%, transparent);
    font-weight: 600;
  }
  .msg {
    padding: 6px 8px;
    font-size: 12px;
    color: var(--ok-text);
  }
  .msg.bad {
    color: var(--bad-text);
  }
  /* a row that opens a submenu: icon, label, the current value, a chevron */
  .ctx button.sub .lbl {
    flex: 1;
  }
  .ctx button.sub em {
    font-style: normal;
    font-size: 10.5px;
    color: var(--muted);
  }
  .ctx button.sub :global(svg):last-child {
    color: var(--muted);
  }
  .ctx button.back {
    font-weight: 600;
    color: var(--muted);
  }
  .ctx button.back :global(svg) {
    color: var(--muted);
  }
  /* priority: a radio-style dot shows the current one */
  .dot {
    flex: none;
    width: 10px;
    height: 10px;
    border-radius: 50%;
    box-shadow: var(--inset-sm);
  }
  .dot.on {
    background: var(--cpu);
    box-shadow: none;
  }
  /* cores: a wrapping grid of small toggles, scrollable when there are many */
  .cores {
    display: flex;
    flex-wrap: wrap;
    gap: 4px;
    padding: 4px 2px;
    max-height: 168px;
    overflow-y: auto;
  }
  .core {
    min-width: 26px;
    padding: 4px 5px;
    border-radius: 7px;
    font-size: 11px;
    font-weight: 600;
    color: var(--muted);
    box-shadow: var(--inset-sm);
    cursor: pointer;
    text-align: center;
  }
  .core.on {
    color: var(--text);
    background: color-mix(in srgb, var(--cpu) 26%, transparent);
    box-shadow: var(--raised-sm);
  }
  .note {
    padding: 2px 8px 0;
    font-size: 10.5px;
    color: var(--muted);
  }
  .corebtns {
    display: flex;
    gap: 6px;
    padding: 6px 2px 2px;
  }
  .corebtns button {
    flex: 1;
    justify-content: center;
    padding: 6px 8px;
    border-radius: 8px;
    font-size: 11.5px;
    font-weight: 600;
    cursor: pointer;
  }
  .corebtns .ghost {
    color: var(--muted);
    box-shadow: var(--inset-sm);
  }
  .corebtns .apply {
    color: var(--text);
    box-shadow: var(--raised-sm);
  }
</style>
