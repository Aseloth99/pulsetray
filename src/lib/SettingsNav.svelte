<script lang="ts">
  import Icon from "./Icon.svelte";
  import { tr } from "./tr";
  import { tip } from "./tipstate.svelte";
  import { SETTINGS_PAGES, type SettingsPage } from "./settingspages";

  /**
   * Settings' sidebar: one button per page (monochrome icon + name), the version at the bottom. `compact` (a narrow
   * popup) keeps only the icons, their names as tooltips.
   */
  let {
    page,
    compact = false,
    version = "",
    onselect,
  }: { page: SettingsPage; compact?: boolean; version?: string; onselect: (id: SettingsPage) => void } = $props();
</script>

<nav class="snav" class:compact aria-label={tr("settings")}>
  {#each SETTINGS_PAGES as p (p.id)}
    {@const name = tr(p.label)}
    <button
      class="nb"
      class:on={page === p.id}
      aria-current={page === p.id ? "page" : undefined}
      aria-label={compact ? name : undefined}
      use:tip={compact ? name : ""}
      onclick={() => onselect(p.id)}
    >
      <span class="ic"><Icon name={p.icon} size={16} /></span>
      <!-- the bold copy below keeps the width the same when a name is selected (bold) or not -->
      {#if !compact}<span class="label" data-text={name}>{name}</span>{/if}
    </button>
  {/each}
  {#if version && !compact}<span class="ver">PulseTray {version}</span>{/if}
</nav>

<style>
  .snav {
    flex: none;
    display: flex;
    flex-direction: column;
    gap: 4px;
    min-width: 132px;
    padding: 10px 2px 16px 14px;
  }
  .snav.compact {
    min-width: 0;
    padding-left: 10px;
  }
  .nb {
    position: relative;
    display: flex;
    align-items: center;
    gap: 9px;
    height: 34px;
    padding: 0 14px 0 11px;
    border-radius: 11px;
    background: transparent;
    color: var(--muted);
    font-size: 12.5px;
    text-align: left;
    white-space: nowrap;
    transition:
      color 0.15s,
      background-color 0.15s;
  }
  .nb:hover:not(.on) {
    color: var(--text);
    background-color: color-mix(in srgb, var(--text) 7%, transparent);
  }
  .nb:focus-visible {
    outline: 2px solid color-mix(in srgb, var(--net-text) 80%, transparent);
    outline-offset: -1px;
  }
  .nb.on {
    color: var(--text);
    font-weight: 600;
    box-shadow: var(--inset-sm);
  }
  /* the selected page: a short accent bar on the left edge, the icon in the accent's text colour */
  .nb.on::before {
    content: "";
    position: absolute;
    left: 3px;
    top: 10px;
    bottom: 10px;
    width: 3px;
    border-radius: 2px;
    background: var(--net);
  }
  .ic {
    display: grid;
    place-items: center;
    flex: none;
  }
  .nb.on .ic {
    color: var(--net-text);
  }
  .label {
    display: inline-flex;
    flex-direction: column;
  }
  .label::after {
    content: attr(data-text);
    height: 0;
    overflow: hidden;
    visibility: hidden;
    font-weight: 600;
  }
  .compact .nb {
    width: 36px;
    padding: 0;
    justify-content: center;
  }
  .ver {
    margin-top: auto;
    padding: 0 11px;
    font-size: 10.5px;
    color: var(--muted);
    white-space: nowrap;
  }
</style>
