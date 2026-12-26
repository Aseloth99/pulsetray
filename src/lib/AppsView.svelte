<script module lang="ts">
  export type AppsTab = "apps" | "connections" | "files";
</script>

<script lang="ts">
  /** The Apps page: every running app with search and sorting, what a row's app is made of, and who is connected where.
   *  Measured only while it is open (`apps_watch`). Its third tab asks who has a file open. */
  import { invoke } from "@tauri-apps/api/core";
  import { listen } from "@tauri-apps/api/event";
  import { onMount, tick } from "svelte";
  import AppMenu from "./AppMenu.svelte";
  import AppDetail from "./AppDetail.svelte";
  import ConnectionList from "./ConnectionList.svelte";
  import FileUsersView from "./FileUsersView.svelte";
  import Icon from "./Icon.svelte";
  import { apps } from "./apps.svelte";
  import { APP_SORTS, Trail, appLabel, findApps, heat, holdOrder, sortApps, type AppRow, type AppSort } from "./applist";
  import type { Connection } from "./connections";
  import { bytes, rate } from "./format";
  import type { Key } from "./i18n";
  import { watchLeave } from "./leaveguard";
  import type { Metrics } from "./metrics.svelte";
  import { settings } from "./settings.svelte";
  import { tip } from "./tipstate.svelte";
  import { pcText, tr } from "./tr";

  let { m, tab = $bindable("apps"), dropped = null }: { m: Metrics | null; tab?: AppsTab; dropped?: string[] | null } = $props();

  const FIRST = 40;
  let list = $state.raw<AppRow[]>([]);
  let query = $state("");
  let sort = $state<AppSort>("cpu");
  let reverse = $state(false);
  let everything = $state(false);
  let opened = $state<string | null>(null);
  let menu = $state<AppMenu>();
  let field = $state<HTMLInputElement>();
  let files = $state<FileUsersView>();
  const trail = new Trail();
  let times = $state.raw<number[]>([]);

  let conns = $state.raw<Connection[] | null>(null);
  async function loadConns() {
    const got = await invoke<Connection[]>("connections_list").catch(() => null);
    if (got) conns = got;
  }

  // ---- the order holds still while the pointer is over the list: nobody clicks a row that jumped away a moment ago
  let holding = $state(false);
  let order = $state.raw<string[]>([]);
  const sorted = $derived(sortApps(list, sort, reverse));
  const placed = $derived(holding && order.length ? holdOrder(sorted, order) : sorted);
  const found = $derived(findApps(placed, query, (n) => apps.info[n]?.path ?? ""));
  const rows = $derived(everything || query ? found.slice(0, 400) : found.slice(0, FIRST));
  function hold() {
    if (holding) return;
    order = sorted.map((a) => a.name);
    holding = true;
  }
  $effect(() => {
    if (holding) return watchLeave(() => (holding = false));
  });
  function by(id: AppSort) {
    if (sort === id) reverse = !reverse;
    else {
      sort = id;
      reverse = false;
    }
    order = sortApps(list, sort, reverse).map((a) => a.name);
  }

  onMount(() => {
    invoke("apps_watch", { on: true }).catch(() => {});
    const off = listen<AppRow[]>("apps-all", (e) => {
      list = e.payload;
      trail.push(Date.now(), e.payload);
      times = trail.times;
      if (opened && !e.payload.some((a) => a.name === opened)) opened = null;
    });
    loadConns();
    const timer = setInterval(() => document.visibilityState === "visible" && (tab === "connections" || opened) && loadConns(), 2000);
    tick().then(() => field?.focus({ preventScroll: true }));
    return () => {
      invoke("apps_watch", { on: false }).catch(() => {});
      clearInterval(timer);
      off.then(
        (f) => f(),
        () => {},
      );
    };
  });
  // a search by folder needs every app's path, not only those of the rows on screen
  $effect(() => apps.request(query ? list : rows));

  /** Opening "Connections" from an app's details looks for that app. */
  function showConns(name: string) {
    query = appLabel(name);
    tab = "connections";
    loadConns();
  }
  export function focusSearch() {
    if (tab === "files") return files?.focusField();
    field?.focus();
    field?.select();
  }

  const HEAD: Record<AppSort, Key> = { name: "colApp", cpu: "sortCpu", mem: "sortMem", disk: "sortDisk", gpu: "sortGpu" };
  const cols = $derived(APP_SORTS.filter((s) => (s !== "disk" || settings.diskMonitor) && (s !== "gpu" || (m?.gpus.length ?? 0) > 0)));
  const WIDTH: Record<AppSort, string> = { name: "minmax(0, 1fr)", cpu: "58px", mem: "68px", disk: "76px", gpu: "58px" };
  const grid = $derived(cols.map((c) => WIDTH[c]).join(" "));
  const COLOR = { cpu: "var(--cpu)", mem: "var(--mem)", disk: "var(--disk)", gpu: "var(--gpu)" };
  const cell = (a: AppRow, c: AppSort): string => {
    switch (c) {
      case "mem":
        return bytes(a.mem);
      case "disk":
        return a.disk >= 1 ? rate(a.disk) : "–";
      case "cpu":
        return a.cpu >= 0.05 ? pcText(a.cpu.toFixed(1)) : "–";
      case "gpu":
        return a.gpu >= 0.05 ? pcText(a.gpu.toFixed(1)) : "–";
      default:
        return appLabel(a.name);
    }
  };
  function clear() {
    query = "";
    field?.focus();
  }
</script>

<div class="bar">
  <div class="seg" role="group" aria-label={tr("appsPage")}>
    <button class:on={tab === "apps"} aria-pressed={tab === "apps"} onclick={() => (tab = "apps")}>
      {tr("appsPage")}{#if list.length}&nbsp;<em>{list.length}</em>{/if}
    </button>
    <button
      class:on={tab === "connections"}
      aria-pressed={tab === "connections"}
      onclick={() => {
        tab = "connections";
        loadConns();
      }}>{tr("connections")}</button
    >
    <button class:on={tab === "files"} aria-pressed={tab === "files"} use:tip={tr("fuTitle")} onclick={() => (tab = "files")}>{tr("fuTab")}</button>
  </div>
  {#if tab !== "files"}
  <label class="search">
    <Icon name="search" size={14} />
    <input
      bind:this={field}
      bind:value={query}
      type="text"
      spellcheck="false"
      autocomplete="off"
      placeholder={tr(tab === "apps" ? "appsSearch" : "connSearch")}
      aria-label={tr(tab === "apps" ? "appsSearch" : "connSearch")}
      onkeydown={(e) => {
        // Escape clears the search first; the next one leaves the page
        if (e.key === "Escape" && query) {
          e.stopPropagation();
          query = "";
        }
      }}
    />
    {#if query}<button class="clear" aria-label={tr("clearSearch")} use:tip={tr("clearSearch")} onclick={clear}><Icon name="x" size={12} /></button>{/if}
  </label>
  {/if}
</div>

{#if tab === "files"}
  <FileUsersView {dropped} bind:this={files} />
{:else if tab === "connections"}
  <!-- the menu acts on the whole app, not only on its process that holds the connection -->
  <ConnectionList list={conns} {query} onmenu={(e, p) => menu?.open(e, list.find((a) => a.name === p.name) ?? p)} />
{:else}
  <section class="card" onpointerenter={hold} onpointerleave={() => (holding = false)} aria-label={tr("appsPage")}>
    <div class="line head" style="grid-template-columns:{grid}">
      {#each cols as c (c)}
        <button class="th" class:on={sort === c} class:name={c === "name"} onclick={() => by(c)} aria-label="{tr('sortedBy')}: {tr(HEAD[c])}">
          {tr(HEAD[c])}{#if sort === c}<Icon name={reverse !== (c === "name") ? "up" : "down"} size={11} />{/if}
        </button>
      {/each}
    </div>
    {#if !list.length}
      <p class="sub note">{tr("appsReading")}</p>
    {:else if !rows.length}
      <p class="sub note">{tr("noMatch")}</p>
    {/if}
    {#each rows as a (a.name)}
      {@const info = apps.info[a.name]}
      {@const on = opened === a.name}
      <div class="app" class:on>
        <button
          class="line row"
          class:menu-on={menu?.openFor() === a.name}
          style="grid-template-columns:{grid}"
          aria-expanded={on}
          onclick={() => {
            opened = on ? null : a.name;
            if (!on) loadConns();
          }}
          oncontextmenu={(e) => menu?.open(e, a)}
        >
          {#each cols as c (c)}
            {#if c === "name"}
              <span class="name">
                {#if info?.icon}
                  <img class="ic" src={info.icon} alt="" width="16" height="16" />
                {:else}
                  <span class="ic ph" aria-hidden="true">{appLabel(a.name).charAt(0).toUpperCase()}</span>
                {/if}
                <span class="n">{appLabel(a.name)}</span>{#if a.count > 1}<em>×{a.count}</em>{/if}
              </span>
            {:else}
              <span class="v" style="--h:{Math.round(heat(c, a[c], m?.memTotal ?? 0) * 34)}%;--c:{COLOR[c]}">{cell(a, c)}</span>
            {/if}
          {/each}
        </button>
        {#if on}
          <AppDetail app={a} {times} trail={trail.of(a.name)} {conns} onmenu={(e) => menu?.open(e, a)} onconns={() => showConns(a.name)} />
        {/if}
      </div>
    {/each}
    {#if !query && !everything && found.length > FIRST}
      <button class="small-btn all" onclick={() => (everything = true)}>{tr("appsShowAll").replace("{n}", String(found.length))}</button>
    {/if}
  </section>
{/if}

<AppMenu bind:this={menu} />

<style>
  .bar {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 10px;
  }
  .seg {
    display: flex;
    padding: 3px;
    border-radius: 12px;
    box-shadow: var(--inset-sm);
    gap: 2px;
  }
  .seg button {
    padding: 5px 11px;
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
  em {
    font-style: normal;
    font-weight: 400;
    font-size: 10.5px;
    color: var(--muted);
  }
  .search {
    flex: 1;
    min-width: 170px;
    display: flex;
    align-items: center;
    gap: 7px;
    padding: 0 10px;
    height: 34px;
    border-radius: 12px;
    box-shadow: var(--inset-sm);
    color: var(--muted);
  }
  .search:focus-within {
    outline: 2px solid color-mix(in srgb, var(--cpu) 60%, transparent);
    outline-offset: -1px;
  }
  .search input {
    flex: 1;
    min-width: 0;
    border: 0;
    outline: 0;
    background: none;
    font: inherit;
    font-size: 12.5px;
    color: var(--text);
  }
  .search input::placeholder {
    color: var(--muted);
    opacity: 0.85;
  }
  .clear {
    display: grid;
    place-items: center;
    width: 20px;
    height: 20px;
    border-radius: 6px;
    color: var(--muted);
  }
  .card {
    background: var(--bg);
    border-radius: 20px;
    box-shadow: var(--raised);
    padding: 8px 10px 10px;
    display: flex;
    flex-direction: column;
    gap: 1px;
  }
  .line {
    display: grid;
    gap: 4px;
    align-items: stretch;
    width: 100%;
  }
  .head {
    position: sticky;
    top: 0;
    z-index: 2;
    background: var(--bg);
    padding: 2px 0 4px;
  }
  .th {
    display: inline-flex;
    align-items: center;
    justify-content: flex-end;
    gap: 3px;
    padding: 4px 6px;
    border-radius: 7px;
    font-size: 11px;
    color: var(--muted);
  }
  .th.name {
    justify-content: flex-start;
  }
  .th.on {
    color: var(--text);
    font-weight: 650;
  }
  .row {
    border-radius: 9px;
    font-size: 12px;
    text-align: left;
    min-height: 28px;
  }
  .row:hover,
  .row.menu-on,
  .app.on > .row {
    background: color-mix(in srgb, var(--muted) 12%, transparent);
  }
  .name {
    display: flex;
    align-items: center;
    gap: 7px;
    min-width: 0;
    padding: 0 4px 0 6px;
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
  .v {
    display: flex;
    align-items: center;
    justify-content: flex-end;
    padding: 0 6px;
    border-radius: 6px;
    background: color-mix(in srgb, var(--c) var(--h), transparent);
    font-variant-numeric: tabular-nums;
    white-space: nowrap;
  }
  .app.on {
    padding-bottom: 6px;
  }
  .note {
    padding: 10px 6px;
  }
  .all {
    align-self: center;
    margin-top: 8px;
  }
</style>
