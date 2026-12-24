<script lang="ts">
  /** The "Connections" tab of the Apps page: which app is connected where, and which ports are open on this PC. */
  import Icon from "./Icon.svelte";
  import { apps } from "./apps.svelte";
  import { appLabel } from "./applist";
  import { endpoint, group, matches, reachable, service, type Connection, type ConnRow } from "./connections";
  import { tip } from "./tipstate.svelte";
  import { tr } from "./tr";

  let {
    list,
    query,
    onmenu,
  }: { list: Connection[] | null; query: string; onmenu: (e: MouseEvent, app: { name: string; pids: number[]; count: number }) => void } = $props();

  let kind = $state<Connection["kind"]>("open");
  /** What only talks inside this PC is left out until asked for (dozens of rows nobody looks for). */
  let inside = $state(false);
  const MOST = 300;

  const all = $derived(group(list ?? []));
  const label = (r: ConnRow) => (r.name ? appLabel(r.name) : tr("connEnded"));
  const ofKind = $derived(all.filter((r) => r.kind === kind));
  const found = $derived(ofKind.filter((r) => matches(r, query, label(r))));
  const rows = $derived(found.filter((r) => inside || !r.thisPc).slice(0, MOST));
  const hidden = $derived(inside ? 0 : found.filter((r) => r.thisPc).length);
  const count = (k: Connection["kind"]) => all.filter((r) => r.kind === k && (inside || !r.thisPc)).length;
  // the same list the menu needs: every process of the app, not only the one with this connection
  $effect(() => apps.request(rows.filter((r) => r.name).map((r) => ({ name: r.name, pids: r.pids }) as Parameters<typeof apps.request>[0][number])));
  const stage = (r: ConnRow) => (r.state === "opening" ? tr("connOpening") : r.state === "closing" ? tr("connClosing") : "");
</script>

<div class="kinds" role="group" aria-label={tr("connections")}>
  <button class:on={kind === "open"} aria-pressed={kind === "open"} onclick={() => (kind = "open")}>{tr("connOpen")}&nbsp;<em>{list ? count("open") : ""}</em></button>
  <button class:on={kind === "listening"} aria-pressed={kind === "listening"} onclick={() => (kind = "listening")}
    >{tr("connListening")}&nbsp;<em>{list ? count("listening") : ""}</em></button
  >
  <button class="inside" class:on={inside} aria-pressed={inside} use:tip={tr("connInsideTip")} onclick={() => (inside = !inside)}>{tr("connInside")}</button>
</div>
<section class="card">
  {#if list === null}
    <p class="sub note">{tr("appsReading")}</p>
  {:else if !rows.length}
    <p class="sub note">
      {hidden ? tr("connOnlyInside").replace("{n}", String(hidden)) : query ? tr("noMatch") : tr("connNone")}
    </p>
  {/if}
  {#each rows as r (r.id)}
    {@const info = apps.info[r.name]}
    <div class="row" role="listitem" oncontextmenu={(e) => r.name && onmenu(e, { name: r.name, pids: r.pids, count: r.pids.length })}>
      <span class="name" use:tip={`${info?.path ?? label(r)}\nPID ${r.pids.join(", ")}`}>
        {#if info?.icon}
          <img class="ic" src={info.icon} alt="" width="16" height="16" />
        {:else}
          <span class="ic ph" aria-hidden="true">{label(r).charAt(0).toUpperCase()}</span>
        {/if}
        <span class="n">{label(r)}</span>
      </span>
      {#if r.kind === "open"}
        <span class="addr" class:site={r.sites.length > 0} use:tip={[...r.sites, endpoint(r)].join("\n")}>{r.sites[0] ?? r.address}</span>
        <span class="port">{r.port}{#if service(r.port)}&nbsp;<em>{service(r.port)}</em>{/if}</span>
        <span class="end">{#if r.count > 1}<em>×{r.count}</em>{/if}{#if stage(r)}<em>{stage(r)}</em>{/if}</span>
      {:else}
        {#if r.port === 0}
          <span class="port" use:tip={`${tr("connTempTip")}\n${r.ports.slice(0, 24).join(", ")}${r.ports.length > 24 ? "…" : ""}`}>{tr("connTemp")}{#if r.count > 1}&nbsp;<em>×{r.count}</em>{/if}</span>
        {:else}
          <span class="port lead">{r.port}{#if service(r.port)}&nbsp;<em>{service(r.port)}</em>{/if}</span>
        {/if}
        <span class="proto">{r.proto.toUpperCase()}</span>
        {#if r.port === 0}<span class="end reach">{tr("connAnswers")}</span>{:else}
        <span class="end reach" class:any={reachable(r)} use:tip={reachable(r) ? `${tr("connFirewall")}\n${endpoint(r)}` : endpoint(r)}>
          <Icon name={reachable(r) ? "globe" : "lock"} size={12} />{tr(reachable(r) ? "connReachable" : "connThisPc")}
        </span>
        {/if}
      {/if}
    </div>
  {/each}
</section>

<style>
  .kinds {
    display: flex;
    flex-wrap: wrap;
    gap: 6px;
  }
  .kinds button {
    padding: 5px 11px;
    border-radius: 10px;
    font-size: 12px;
    color: var(--muted);
    box-shadow: var(--raised-sm);
  }
  .kinds button.on {
    box-shadow: var(--inset-sm);
    color: var(--text);
    font-weight: 600;
  }
  .kinds .inside {
    margin-left: auto;
  }
  em {
    font-style: normal;
    font-weight: 400;
    font-size: 10.5px;
    color: var(--muted);
  }
  .card {
    background: var(--bg);
    border-radius: 20px;
    box-shadow: var(--raised);
    padding: 8px 10px;
    display: flex;
    flex-direction: column;
  }
  .row {
    display: grid;
    grid-template-columns: minmax(0, 1.1fr) minmax(0, 1.2fr) minmax(92px, auto) minmax(46px, auto);
    gap: 10px;
    align-items: center;
    min-height: 27px;
    padding: 0 6px;
    border-radius: 9px;
    font-size: 12px;
  }
  .row:hover {
    background: color-mix(in srgb, var(--muted) 12%, transparent);
  }
  .name {
    display: flex;
    align-items: center;
    gap: 7px;
    min-width: 0;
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
  .n,
  .addr {
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .addr,
  .port {
    font-variant-numeric: tabular-nums;
    user-select: text;
  }
  .port.lead {
    font-weight: 650;
  }
  .addr:not(.site) {
    color: var(--muted);
  }
  .proto {
    font-size: 11px;
    color: var(--muted);
  }
  .end {
    display: inline-flex;
    align-items: center;
    justify-content: flex-end;
    gap: 6px;
    white-space: nowrap;
  }
  .reach {
    font-size: 11px;
    color: var(--muted);
    gap: 4px;
  }
  .reach.any {
    color: var(--warn-text);
  }
  .note {
    padding: 10px 6px;
  }
</style>
