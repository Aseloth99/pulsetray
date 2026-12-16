<script lang="ts">
  import { invoke } from "@tauri-apps/api/core";
  import Tile from "../Tile.svelte";
  import Donut from "../Donut.svelte";
  import Kv from "../Kv.svelte";
  import { lower, tr, pcText } from "../tr";
  import type { Metrics } from "../metrics.svelte";
  import { settings } from "../settings.svelte";
  import { tip } from "../tipstate.svelte";
  import { wifiLook } from "../wifiview";

  let { m, adv, span }: { m: Metrics; adv: boolean; span: number } = $props();
  const w = $derived(m.wifi);
  const show = (row: string) => settings.shown("wifi", row);
  /** Connected with its name and signal, connected without them (no location access), off, or not connected. */
  const look = $derived(w ? wifiLook(w) : null);
  const state = $derived(look?.state ? tr(look.state) : "");
  const nearby = $derived(
    w && look?.nearby && w.networks ? tr("wifiNearbyN").replace("{n}", String(w.networks)) : "",
  );
  /** Windows' Settings > Privacy & security > Location (lib.rs `open_location_settings`); nothing else happens. */
  const openLocation = () => invoke("open_location_settings").catch(() => {});
</script>

<!-- Windows keeps the name and the signal back without location access: one plain line and the way to the switch. -->
{#snippet locationNote()}
  <!-- an explanation and a control, not readings: "Copy Values" leaves both out -->
  <div class="locnote">
    <p data-nocopy>{tr("wifiLocationNote")}</p>
    <button class="small-btn" data-nocopy use:tip={tr("wifiLocationTip")} onclick={openLocation}>{tr("wifiLocationOpen")}</button>
  </div>
{/snippet}

{#if w && look}
  <Tile
    title={tr("wifi")}
    icon="wifi"
    color="var(--cpu)"
    {span}
    badge={adv && settings.badgeOf("wifi") !== "none" ? (look.badge === "signal" ? pcText(w.signal) : lower(state)) : undefined}
    badgeTone={look.tone}
  >
    {#if look.signal}
      {#if adv}
        <div class="split">
          <div class="vis"><Donut value={w.signal} color="var(--cpu)" size={88} /></div>
          <div class="kv">
            {#if show("ssid")}<Kv label={tr("ssid")} value={w.ssid || "—"} />{/if}
            {#if show("signal")}<Kv label={tr("signal")} value={pcText(w.signal)} />{/if}
            {#if w.standard && show("standard")}<Kv label={tr("standard")} value={w.standard} />{/if}
            {#if show("rate")}<Kv label={tr("rate")} value="↓ {w.rxMbps} / ↑ {w.txMbps} Mbps" />{/if}
          </div>
        </div>
      {:else}
        <div class="center"><Donut value={w.signal} color="var(--cpu)" size={72} /></div>
        <p class="sub c" use:tip={w.ssid}>{w.ssid || tr("wifi")}</p>
        <p class="sub c">{w.rxMbps} / {w.txMbps} Mbps</p>
      {/if}
    {:else if adv}
      <div class="kv">
        <Kv label={tr("wifiState")} value={state} />
        {#if w.adapter}<Kv label={tr("adapter")} value={w.adapter} wrap />{/if}
        {#if look.rates && show("rate")}<Kv label={tr("rate")} value="↓ {w.rxMbps} / ↑ {w.txMbps} Mbps" />{/if}
        {#if look.nearby}
          <Kv label={tr("wifiNearby")} value={String(w.networks)} />
          {#if w.bestSsid}<Kv label={tr("wifiStrongest")} value="{w.bestSsid} · {pcText(w.bestSignal)}" wrap />{/if}
        {/if}
      </div>
      {#if look.locationNote}{@render locationNote()}{/if}
    {:else}
      <p class="state">{state}</p>
      {#if look.rates}<p class="sub c">{w.rxMbps} / {w.txMbps} Mbps</p>{/if}
      {#if nearby}<p class="sub c">{nearby}</p>{/if}
      {#if look.locationNote}{@render locationNote()}{/if}
    {/if}
  </Tile>
{/if}

<style>
  .c {
    text-align: center;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .state {
    text-align: center;
    font-size: 13px;
    font-weight: 600;
    color: var(--muted);
    padding: 10px 0 2px;
  }
  /* Windows withholds the name and signal: the reason in one line, and its settings page */
  .locnote {
    display: flex;
    flex-direction: column;
    align-items: flex-start;
    gap: 7px;
    margin-top: 9px;
    padding: 9px 10px;
    border-radius: 12px;
    box-shadow: var(--inset-sm);
  }
  .locnote p {
    font-size: 11px;
    line-height: 1.4;
    color: var(--muted);
  }
</style>
