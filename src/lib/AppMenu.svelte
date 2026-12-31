<script lang="ts">
  /** The right-click menu of an app (Top Apps tile, Apps page): open the file location, set priority / CPU cores, end the
   *  app (asks once more first). `open(event, app)` shows it at the pointer. */
  import { invoke } from "@tauri-apps/api/core";
  import Icon from "./Icon.svelte";
  import { tr } from "./tr";
  import { admin } from "./admin.svelte";
  import { apps } from "./apps.svelte";
  import type { Key } from "./i18n";
  import { tip } from "./tipstate.svelte";
  import {
    PRIORITIES,
    blockedKey,
    coresForApply,
    coresBlockedKey,
    priorityKey,
    resultKey,
    type ControlInfo,
    type ControlResult,
  } from "./proccontrol";
  import { ProcMenu, type ProcSub } from "./procmenu.svelte";

  let { onended }: { /** Something was ended. */ onended?: () => void } = $props();

  const clean = (n: string) => n.replace(/\.exe$/i, "");

  const prioLabel = (id: string | null): string => {
    const key = priorityKey(id);
    return key ? tr(key) : "";
  };
  const box = new ProcMenu();
  const menu = $derived(box.cur);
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

  export function open(e: MouseEvent, p: { name: string; pids: number[]; count: number }) {
    e.preventDefault();
    clearTimeout(closeTimer);
    // Read the current priority / cores so the submenus can show them.
    // a button opens it under itself (a press with the keyboard has no pointer position); a right click at the pointer
    const from = e.type === "click" ? (e.currentTarget as HTMLElement).getBoundingClientRect() : null;
    const { id, name, pids } = from ? box.open(p, from.left, from.bottom + 4) : box.open(p, e.clientX, e.clientY);
    invoke<ControlInfo>("proc_control_info", { name, pids })
      .catch((): ControlInfo => ({ priority: null, cores: [], coreCount: 0, multiGroup: false, readable: false, why: null }))
      .then((info) => box.answer(id, info));
  }
  export function close() {
    clearTimeout(closeTimer);
    if (box.cur) box.close();
  }
  const closeMenu = close;
  /** The app the menu is open for (its row stays marked). */
  export const openFor = (): string | null => menu?.name ?? null;
  // ---- priority / CPU cores
  const openSub = (sub: ProcSub) => box.openSub(sub);
  const back = () => box.back();
  /** Shows how an action ended, then closes; nothing when its menu is gone by now. */
  function finish(id: number, msg: string, bad: boolean) {
    if (box.say(id, msg, bad)) closeTimer = setTimeout(closeMenu, bad ? 2600 : 1600);
  }
  $effect(() => admin.load());
  /** Run as administrator, "needs an administrator" would not be true: what is refused now belongs to Windows. */
  const said = (key: Key) => tr(key === "ctrlDenied" && admin.rights === "admin" ? "ctrlProtected" : key);
  async function act(cmd: "set_proc_priority" | "set_proc_affinity", args: Record<string, unknown>) {
    if (!menu) return;
    const { id, name, pids } = menu;
    const r = await invoke<ControlResult>(cmd, { name, pids, ...args }).catch(
      (): ControlResult => ({ done: 0, denied: 0, failed: pids.length, own: 0, system: 0 }),
    );
    const { key, bad } = resultKey(r);
    finish(id, said(key), bad);
  }
  const setPriority = (id: string) => act("set_proc_priority", { priority: id });
  // A selection of every core is sent as "all cores" (empty): the backend resets to the full mask.
  const applyCores = () => act("set_proc_affinity", { cores: coresForApply(menu?.sel ?? [], menu?.info?.cores.length ?? 0) });
  async function reveal() {
    if (!menu) return;
    const { id, pids } = menu;
    const ok = await invoke<boolean>("reveal_app", { pids }).catch(() => false);
    if (!ok) box.update(id, { msg: tr("appNoPath"), bad: true });
    else if (menu?.id === id) closeMenu();
  }
  async function endTask() {
    if (!menu) return;
    if (!menu.confirm) {
      box.update(menu.id, { confirm: true });
      return;
    }
    const { id, name, pids } = menu;
    const r = await invoke<{ ended: number; failed: number; own: number }>("end_app", { name, pids }).catch(
      () => ({ ended: 0, failed: pids.length, own: 0 }),
    );
    const msg =
      r.ended > 0 && r.failed === 0 && r.own === 0
        ? tr("appEnded")
        : r.ended > 0
          ? tr("appEndedSome").replace("{n}", String(r.ended)).replace("{m}", String(r.ended + r.failed + r.own))
          : r.own > 0 && r.failed === 0
            ? tr("appEndOwn")
            : tr("appEndFailed");
    finish(id, msg, r.ended === 0);
    if (r.ended) onended?.();
  }
  function onWindowDown(e: PointerEvent) {
    if (menu && menuEl && !menuEl.contains(e.target as Node)) closeMenu();
  }
  // Capture phase, so Escape closes the menu instead of hiding the whole popup; scrolling the tiles closes it too.
  const isOpen = $derived(menu !== null);
  $effect(() => {
    if (!isOpen) return;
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
      {@const blocked = blockedKey(menu.info)}
      {#if blocked}
        <p class="msg bad">{said(blocked)}</p>
      {:else}
        {#each PRIORITIES as [id, key] (id)}
          <button role="menuitemradio" aria-checked={menu.info?.priority === id} class="pick" onclick={() => setPriority(id)}>
            <span class="dot" class:on={menu.info?.priority === id}></span>
            {tr(key)}
          </button>
        {/each}
      {/if}
    {:else if menu.sub === "cores"}
      <button role="menuitem" class="back" onclick={back}>
        <Icon name="back" size={14} />
        {tr("appCores")}
      </button>
      {@const blocked = coresBlockedKey(menu.info)}
      {#if !menu.info}
        <p class="msg">{tr("ctrlReading")}</p>
      {:else if blocked}
        <p class="msg bad">{said(blocked)}</p>
      {:else}
        <div class="cores" role="group">
          {#each menu.info.cores as c (c.index)}
            <button
              type="button"
              class="core"
              class:on={menu.sel.includes(c.index)}
              aria-pressed={menu.sel.includes(c.index)}
              use:tip={tr("coreNum").replace("{n}", String(c.index))}
              onclick={() => box.toggleCore(c.index)}
            >
              {c.index}
            </button>
          {/each}
        </div>
        {#if menu.info.multiGroup}<p class="note">{tr("coresGroupNote")}</p>{/if}
        <div class="corebtns">
          <button type="button" class="ghost" onclick={() => box.allCores()}>{tr("coresAll")}</button>
          <button type="button" class="apply" disabled={!menu.sel.length} onclick={applyCores}>{tr("coresApply")}</button>
        </div>
      {/if}
    {:else}
      <button role="menuitem" disabled={apps.info[menu.name] != null && !apps.info[menu.name].path} onclick={reveal}>
        <Icon name="folder" size={14} hued />
        {tr("appReveal")}
      </button>
      <button role="menuitem" class="sub" onclick={() => openSub("priority")}>
        <Icon name="bolt" size={14} hued />
        <span class="lbl">{tr("appPriority")}</span>
        {#if menu.info?.priority}<em>{prioLabel(menu.info.priority)}</em>{/if}
        <Icon name="next" size={12} />
      </button>
      <button role="menuitem" class="sub" onclick={() => openSub("cores")}>
        <Icon name="cpu" size={14} hued />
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
  em {
    flex: none;
    font-style: normal;
    font-size: 10.5px;
    color: var(--muted);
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
  .corebtns button:disabled {
    opacity: 0.45;
    cursor: default;
  }
</style>
