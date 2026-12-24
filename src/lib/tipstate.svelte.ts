import { untrack } from "svelte";
import { watchLeave } from "./leaveguard";

class TooltipState {
  text = $state("");
  open = $state(false);
  rect = $state({ left: 0, top: 0, width: 0, height: 0 });
  /** Open above the element when there is room (chart readouts: the text below the chart stays visible). */
  above = $state(false);

  /** Cancels the leave watch of the open tooltip (the pointer can leave the window unseen; see leaveguard.ts). */
  private unwatch: (() => void) | null = null;
  /** What opened the tooltip (a `use:tip` element), or null. Only that owner's hide closes it: when the Apps list
   *  changes, its removed rows run their `tip` destroy, and that closed the tooltip of a row still being hovered. */
  private owner: object | null = null;

  /** Whether `owner` opened the tooltip that is showing now. */
  owns(owner: object): boolean {
    return untrack(() => this.open) && this.owner === owner;
  }

  show(text: string, r: DOMRect, above = false, owner: object | null = null) {
    this.owner = owner;
    this.text = text;
    this.above = above;
    this.rect = { left: r.left, top: r.top, width: r.width, height: r.height };
    this.open = true;
    this.unwatch ??= watchLeave(() => {
      this.unwatch = null;
      this.hide();
    });
  }

  /** Closes the tooltip; with an `owner`, only if that owner opened it. */
  hide(owner?: object) {
    if (owner !== undefined && this.owner !== owner) return;
    this.owner = null;
    // This can run while Svelte is updating the page: when the view changes, the focused button is removed and the
    // browser fires its focusout right then. Writing state there threw state_unsafe_mutation, so the state is read
    // and written untracked (the running update must not depend on it either) and only when the tooltip is open.
    untrack(() => {
      if (this.open) this.open = false;
    });
    this.unwatch?.();
    this.unwatch = null;
  }
}

export const tooltip = new TooltipState();

/**
 * Focus shows a tooltip only for keyboard users: when the popup opens, the browser puts focus on the
 * first button, and that must not pop a tooltip up on a button nobody is pointing at.
 */
let keyboard = false;
if (typeof window !== "undefined") {
  window.addEventListener("keydown", (e) => (keyboard = e.key === "Tab" || keyboard), true);
  window.addEventListener("mousedown", () => (keyboard = false), true);
  window.addEventListener("mousemove", () => (keyboard = false), true);
  window.addEventListener("blur", () => (keyboard = false));
}

/**
 * Svelte action: `use:tip={"explanation"}` shows a styled tooltip after a short hover.
 * (Rendered by <Tooltip/> at the page root, so it is never clipped by a scrolling tile.)
 */
export function tip(node: HTMLElement, text: string) {
  let current = text;
  let timer: ReturnType<typeof setTimeout> | undefined;

  const show = () => {
    if (!current) return;
    clearTimeout(timer);
    timer = setTimeout(() => tooltip.show(current, node.getBoundingClientRect(), false, node), 350);
  };
  const onFocus = () => {
    if (keyboard) show();
  };
  const hide = () => {
    clearTimeout(timer);
    tooltip.hide(node); // only this element's own tooltip: never one another element is showing
  };

  node.addEventListener("mouseenter", show);
  node.addEventListener("mouseleave", hide);
  node.addEventListener("mousedown", hide);
  node.addEventListener("focusin", onFocus);
  node.addEventListener("focusout", hide);

  return {
    update(next: string) {
      current = next;
      if (!next) hide();
      else if (tooltip.owns(node)) untrack(() => (tooltip.text = next)); // the open tooltip follows the live value
    },
    destroy() {
      hide();
      node.removeEventListener("mouseenter", show);
      node.removeEventListener("mouseleave", hide);
      node.removeEventListener("mousedown", hide);
      node.removeEventListener("focusin", onFocus);
      node.removeEventListener("focusout", hide);
    },
  };
}
