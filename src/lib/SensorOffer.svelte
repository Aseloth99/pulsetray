<script lang="ts">
  // The small offer at the bottom of a tile whose value cannot be read (sensors.ts `offerKind`): it only leads to the
  // question in Settings, and "Don't Show Again" puts it away for good (the Settings switch stays).
  import Icon from "./Icon.svelte";
  import { tr } from "./tr";
  import { tip } from "./tipstate.svelte";
  import { settings } from "./settings.svelte";
  import { sensorRequest } from "./sensorrequest.svelte";

  let { kind }: { kind: "install" | "migrate" | "update" } = $props();

  const label = { install: "lhmInstallBtn", migrate: "lhmMigrate", update: "lhmUpdateBtn" } as const;
  const why = { install: "lhmOfferText", migrate: "lhmMigrateOfferText", update: "lhmAwakeOfferText" } as const;

  function hide() {
    if (kind === "install") settings.sensorOfferHidden = true;
    else if (kind === "update") settings.sensorAwakeHidden = true;
    else settings.sensorMigrateHidden = true;
    settings.save();
  }
</script>

<!-- not a reading: left out when the tile's values are copied -->
<div class="offer" data-nocopy>
  <span class="ic"><Icon name="sensors" size={14} /></span>
  <div class="txt">
    <button class="go" onclick={() => sensorRequest.open(kind)}>{tr(label[kind])}</button>
    <span class="sub">{tr(why[kind])}</span>
  </div>
  <button class="x" aria-label={tr("lhmOfferHide")} use:tip={tr("lhmOfferHide")} onclick={hide}>
    <svg viewBox="0 0 12 12" width="10" height="10" aria-hidden="true"><path d="M2.5 2.5l7 7M9.5 2.5l-7 7" /></svg>
  </button>
</div>

<style>
  .offer {
    display: flex;
    align-items: flex-start;
    gap: 8px;
    margin-top: 2px;
    padding: 8px 6px 8px 10px;
    border-radius: 12px;
    box-shadow: var(--inset-sm);
  }
  .ic {
    display: flex;
    padding-top: 1px;
    color: var(--muted);
  }
  .txt {
    display: flex;
    flex-direction: column;
    gap: 2px;
    flex: 1;
    min-width: 0;
  }
  .go {
    align-self: flex-start;
    padding: 0;
    background: transparent;
    font-size: 11.5px;
    font-weight: 600;
    color: var(--net-text);
    text-align: left;
  }
  .go:hover {
    text-decoration: underline;
  }
  .sub {
    line-height: 1.35;
  }
  .x {
    display: grid;
    place-items: center;
    flex: none;
    width: 20px;
    height: 20px;
    padding: 0;
    border-radius: 6px;
    background: transparent;
    color: var(--muted);
  }
  .x:hover {
    color: var(--text);
  }
  .x svg {
    fill: none;
    stroke: currentColor;
    stroke-width: 1.6;
    stroke-linecap: round;
  }
</style>
