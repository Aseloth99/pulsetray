/**
 * A tile's sensor support offer was clicked: the popup opens Settings at Sensor Support and asks there
 * (+page.svelte). The question, with what it downloads and what Windows will ask, lives in that one place; nothing
 * is downloaded or started from a tile.
 */
class SensorRequest {
  /** Counts the clicks: each one is acted on once. */
  n = $state(0);
  kind = $state<"install" | "migrate" | "update">("install");

  open(kind: "install" | "migrate" | "update") {
    this.kind = kind;
    this.n++;
  }
}

export const sensorRequest = new SensorRequest();
