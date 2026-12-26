<script lang="ts">
  /** The "Files" tab of the Apps page: which program has this file or folder open, so that it cannot be deleted, moved
   *  or renamed. A path is pasted, chosen or dropped; Windows is asked only then. */
  import { invoke } from "@tauri-apps/api/core";
  import { onMount } from "svelte";
  import { fly } from "svelte/transition";
  import AppMenu from "./AppMenu.svelte";
  import Icon from "./Icon.svelte";
  import { apps } from "./apps.svelte";
  import { appLabel } from "./applist";
  import { cheap, failKey, firstFiles, isWindows, nextNumber, partial, pasted, restOf, type FileUser, type FileUsers } from "./fileusers";
  import type { Key } from "./i18n";
  import { ms } from "./motion.svelte";
  import { tip } from "./tipstate.svelte";
  import { tr } from "./tr";

  let { dropped }: { /** Files dropped on the window; a new list each time. */ dropped: string[] | null } = $props();

  let path = $state("");
  let got = $state.raw<FileUsers | null>(null);
  let failed = $state<Key | null>(null);
  let busy = $state(false);
  let opened = $state<string | null>(null);
  let field = $state<HTMLInputElement>();
  let menu = $state<AppMenu>();
  let last: string[] = [];
  let asked = 0;
  let running = false;
  let later: ReturnType<typeof setTimeout> | undefined;

  /** `quiet`: the same question again; what is on screen stays until the answer is there. */
  async function ask(paths: string[], quiet = false) {
    const list = paths.map((p) => p.trim()).filter(Boolean);
    if (!list.length) return;
    const n = (asked = nextNumber());
    last = list;
    running = true;
    busy = !quiet;
    if (!quiet) {
      path = list[0];
      failed = null;
      got = null;
      opened = null;
    }
    try {
      const answer = await invoke<FileUsers>("file_users", { paths: list, number: n });
      if (n !== asked) return;
      got = answer;
      failed = null;
      // as it is written on disk, unless something else is being typed by now
      if (!quiet && path === list[0]) path = answer.paths[0];
      apps.request(answer.apps);
    } catch (e) {
      if (n !== asked) return;
      const key = failKey(String(e));
      if (key) {
        failed = key;
        got = null;
      }
    }
    running = busy = false;
  }
  const again = () => ask(last);

  async function choose(folder: boolean) {
    try {
      const chosen = await invoke<string | null>("file_users_choose", { folder, title: tr(folder ? "fuPickFolder" : "fuPickFile").replace("…", "") });
      if (chosen) ask([chosen]);
    } catch (e) {
      console.error("choose", e);
      failed = "fuNoChooser";
      got = null;
    }
  }
  async function pasteCopied() {
    const list = await invoke<string[]>("file_users_copied").catch(() => []);
    const what = pasted(list.join("\n"));
    if (what) take(what);
    else {
      failed = "fuNothingCopied";
      got = null;
      busy = false;
    }
  }
  function take(what: NonNullable<ReturnType<typeof pasted>>) {
    if ("ask" in what) return ask(what.ask);
    path = what.fill;
    field?.focus();
  }
  /** Files copied in Explorer come without a path here: the program reads them. A pasted path is asked about at once. */
  function onPaste(e: ClipboardEvent) {
    const data = e.clipboardData;
    if (!data) return;
    if ([...data.types].includes("Files")) {
      e.preventDefault();
      pasteCopied();
      return;
    }
    const what = pasted(data.getData("text"));
    if (what) {
      e.preventDefault();
      take(what);
    }
  }

  $effect(() => {
    if (dropped?.length) ask(dropped);
  });
  onMount(() => {
    if (!dropped?.length) field?.focus({ preventScroll: true });
    // closed in its own window meanwhile: the row goes by itself
    const timer = setInterval(() => {
      if (document.visibilityState === "visible" && !running && got?.apps.length && cheap(got) && !menu?.openFor()) ask(last, true);
    }, 3000);
    return () => {
      asked = nextNumber();
      clearInterval(timer);
      clearTimeout(later);
      invoke("file_users_stop", { number: asked }).catch(() => {});
    };
  });
  export function focusField() {
    field?.focus();
    field?.select();
  }

  async function show(u: FileUser) {
    const ok = await invoke<boolean>("file_users_show", { name: u.name, pids: u.pids, files: u.files }).catch(() => false);
    if (!ok) again();
  }
  const name = (u: FileUser) => (isWindows(u) ? "Windows" : appLabel(u.name));
  const found = $derived(got ? (got.apps.length === 1 ? tr("fuOne") : got.apps.length ? tr("fuSome").replace("{n}", String(got.apps.length)) : tr(partial(got) ? "fuNoneFound" : "fuNobody")) : "");
</script>

<form
  class="ask"
  onsubmit={(e) => {
    e.preventDefault();
    ask([path]);
  }}
>
  <label class="field">
    <Icon name="search" size={14} />
    <input
      bind:this={field}
      bind:value={path}
      type="text"
      spellcheck="false"
      autocomplete="off"
      placeholder={tr("fuField")}
      aria-label={tr("fuField")}
      onpaste={onPaste}
      onkeydown={(e) => {
        // Escape empties the field first; the next one leaves the page
        if (e.key === "Escape" && path) {
          e.stopPropagation();
          path = "";
        }
      }}
    />
  </label>
  <button class="small-btn" type="submit" disabled={!path.trim()}>{tr("fuLook")}</button>
</form>
<div class="ways">
  <button class="small-btn" onclick={pasteCopied} use:tip={tr("fuPasteTip")}><Icon name="copy" size={13} hued />{tr("fuPaste")}</button>
  <button class="small-btn" onclick={() => choose(false)}><Icon name="panel" size={13} hued />{tr("fuPickFile")}</button>
  <button class="small-btn" onclick={() => choose(true)}><Icon name="folder" size={13} hued />{tr("fuPickFolder")}</button>
</div>

<div aria-live="polite" class="answer">
  {#if busy}
    <section class="card"><p class="sub wait"><span class="spin" aria-hidden="true"></span>{tr("fuLooking")}</p></section>
  {:else if failed}
    <section class="card" in:fly={{ y: 6, duration: ms(160) }}><p class="sub">{tr(failed)}</p></section>
  {:else if got}
    <section class="card" in:fly={{ y: 6, duration: ms(160) }}>
      <header>
        <Icon name={got.apps.length ? "lock" : partial(got) ? "search" : "check"} size={16} />
        <h3>{found}</h3>
        <button class="small-btn" onclick={again}>{tr("fuAgain")}</button>
      </header>
      <p class="sub path" use:tip={got.paths.slice(0, 12).join("\n")}>
        <bdi>{got.paths[0]}</bdi>{#if got.paths.length > 1}&nbsp;+{got.paths.length - 1}{/if}
      </p>
      {#each got.apps as u (u.name)}
        {@const all = opened === u.name}
        {@const icon = apps.info[u.name]?.icon}
        <div class="user" class:menu-on={menu?.openFor() === u.name}>
          {#if icon}
            <img src={icon} alt="" width="20" height="20" />
          {:else}
            <span class="ph" aria-hidden="true">{name(u).charAt(0).toUpperCase()}</span>
          {/if}
          <div class="what">
            <p class="name"><b>{name(u)}</b>{#if u.pids.length > 1}&nbsp;<em>×{u.pids.length}</em>{/if}{#if u.window}<span class="title">{u.window}</span>{/if}</p>
            {#if isWindows(u)}
              <p class="sub">{tr("fuWindows")}</p>
            {/if}
            {#if got.folder || got.paths.length > 1}
              <ul>
                {#each firstFiles(u, all) as f, i (i)}<li use:tip={f}>{f}</li>{/each}
              </ul>
              {#if restOf(u, all) > 0}
                {#if all}
                  <p class="sub">{tr("fuMoreFiles").replace("{n}", String(restOf(u, all)))}</p>
                {:else}
                  <button class="link" onclick={() => (opened = u.name)}>{tr("fuMoreFiles").replace("{n}", String(restOf(u, all)))}</button>
                {/if}
              {/if}
            {/if}
          </div>
          {#if !isWindows(u)}
            <span class="acts">
              {#if u.window}<button class="small-btn" onclick={() => show(u)}>{tr("fuShow")}</button>{/if}
              <button class="small-btn" onclick={(e) => menu?.open(e, { name: u.name, pids: u.pids, count: u.pids.length })}>{tr("appActions")}</button>
            </span>
          {/if}
        </div>
      {/each}
      <p class="sub foot">
        {#if got.apps.length || !partial(got)}{tr(got.apps.length ? "fuHint" : "fuNobodyHint")}{/if}
        {#if got.unread > 0}{tr("fuUnread").replace("{n}", String(got.unread))}{/if}
        {#if got.away > 0}{tr("fuAway").replace("{n}", String(got.away))}{/if}
        {#if got.more}{tr("fuTooMany").replace("{n}", String(got.items))}{/if}
      </p>
    </section>
  {:else}
    <section class="card intro">
      <h3>{tr("fuTitle")}</h3>
      <p class="sub">{tr("fuIntro")}</p>
      <p class="sub">{tr("fuIntroHow")}</p>
    </section>
  {/if}
</div>

<AppMenu bind:this={menu} onended={() => {
    clearTimeout(later);
    later = setTimeout(() => last.length && ask(last, true), 500);
  }} />

<style>
  .ask {
    display: flex;
    gap: 8px;
    align-items: center;
  }
  .field {
    flex: 1;
    min-width: 0;
    display: flex;
    align-items: center;
    gap: 7px;
    padding: 0 10px;
    height: 34px;
    border-radius: 12px;
    box-shadow: var(--inset-sm);
    color: var(--muted);
  }
  .field:focus-within {
    outline: 2px solid color-mix(in srgb, var(--cpu) 60%, transparent);
    outline-offset: -1px;
  }
  .field input {
    flex: 1;
    min-width: 0;
    border: 0;
    outline: 0;
    background: none;
    font: inherit;
    font-size: 12.5px;
    color: var(--text);
  }
  .field input::placeholder {
    color: var(--muted);
    opacity: 0.85;
  }
  .ways {
    display: flex;
    flex-wrap: wrap;
    gap: 8px;
  }
  .ways button {
    display: inline-flex;
    align-items: center;
    gap: 6px;
  }
  .card {
    background: var(--bg);
    border-radius: 20px;
    box-shadow: var(--raised);
    padding: 12px 14px;
    display: flex;
    flex-direction: column;
    gap: 6px;
  }
  .intro {
    gap: 5px;
  }
  h3 {
    font-size: 13px;
    font-weight: 650;
  }
  header {
    display: flex;
    align-items: center;
    gap: 8px;
  }
  header h3 {
    flex: 1;
  }
  .path {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
    /* the end of a long path tells more than its beginning */
    direction: rtl;
    text-align: left;
    user-select: text;
  }
  .user {
    display: flex;
    align-items: flex-start;
    gap: 10px;
    padding: 8px 8px;
    margin: 0 -8px;
    border-radius: 11px;
  }
  .user:hover,
  .user.menu-on {
    background: color-mix(in srgb, var(--muted) 10%, transparent);
  }
  img,
  .ph {
    flex: none;
    width: 20px;
    height: 20px;
    margin-top: 1px;
  }
  .ph {
    display: grid;
    place-items: center;
    border-radius: 6px;
    box-shadow: var(--inset-sm);
    font-size: 10.5px;
    font-weight: 700;
    color: var(--muted);
  }
  .what {
    flex: 1;
    min-width: 0;
    display: flex;
    flex-direction: column;
    gap: 2px;
  }
  .name {
    font-size: 12.5px;
    line-height: 22px;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .name b {
    font-weight: 600;
  }
  .name em {
    font-style: normal;
    font-size: 10.5px;
    color: var(--muted);
  }
  .title {
    margin-left: 8px;
    font-size: 11.5px;
    color: var(--muted);
  }
  ul {
    list-style: none;
    margin: 0;
    padding: 0;
    font-size: 11.5px;
    color: var(--muted);
  }
  li {
    line-height: 17px;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .link {
    align-self: flex-start;
    font-size: 11.5px;
    color: var(--cpu-text, var(--cpu));
  }
  .link:hover {
    text-decoration: underline;
  }
  .acts {
    flex: none;
    display: flex;
    gap: 6px;
  }
  /* a narrow panel: the buttons below the name, which they would leave no room for */
  @container shell (max-width: 440px) {
    .user {
      flex-wrap: wrap;
      row-gap: 6px;
    }
    .what {
      flex: 1 1 calc(100% - 30px);
    }
    .acts {
      margin-left: 30px;
    }
  }
  .wait {
    display: flex;
    align-items: center;
    gap: 9px;
  }
  .spin {
    width: 13px;
    height: 13px;
    border-radius: 50%;
    border: 2px solid color-mix(in srgb, var(--muted) 35%, transparent);
    border-top-color: var(--cpu);
    animation: turn 0.8s linear infinite;
  }
  @keyframes turn {
    to {
      transform: rotate(1turn);
    }
  }
  @media (prefers-reduced-motion: reduce) {
    .spin {
      animation-duration: 3s;
    }
  }
</style>
