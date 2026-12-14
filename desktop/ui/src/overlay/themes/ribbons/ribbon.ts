// Ribbons' palette and small helpers shared by its four widgets.
import type { ItemKind } from "../../types";

/** The logo's ribbon: blue, orange, green. */
export const BLUE = "#19a7f5", ORANGE = "#ff7a2f", GREEN = "#2fd47a", GOLD = "#ffb52e";

/** Each item kind's label and its two ribbon colours. */
export const KIND: Record<ItemKind, { label: string; a: string; b: string }> = {
  progression: { label: "Key item", a: GOLD, b: ORANGE },
  useful: { label: "Useful", a: BLUE, b: GREEN },
  filler: { label: "Filler", a: "#9aa4b2", b: "#d5dbe3" },
  trap: { label: "Trap", a: "#ff4d6d", b: ORANGE },
};

/** `s` cut to `n` characters with an ellipsis, for SVG text, which has no CSS ellipsis. */
export function clip(s: string, n: number) {
  const chars = Array.from(s);
  return chars.length > n ? `${chars.slice(0, n - 1).join("").trimEnd()}…` : s;
}

/** Starts every SVG animation inside `node` now. SMIL counts time from page load, so an animation
 *  added later with `begin="0s"` would already be over; these use `begin="indefinite"` instead. */
export function beginAll(node: SVGElement) {
  for (const a of node.querySelectorAll<SVGAnimationElement>("animate, animateMotion")) a.beginElement?.();
}
