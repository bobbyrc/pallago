// polish: the motion layer's script side. CSS honours "reduce motion" by itself (app.css); script-driven
// effects ask here first, in the same way as the overlay's `motionAllowed`.
import type { Action } from "svelte/action";

/** False when the system's "reduce motion" setting is on. */
export const motionAllowed = (matchMedia = globalThis.matchMedia?.bind(globalThis)) =>
  !matchMedia?.("(prefers-reduced-motion: reduce)").matches;

/** The timing tokens in ms, for Svelte transitions and the Web Animations API. Keep in step with app.css. */
export const FAST = 120;
export const BASE = 220;
export const SLOW = 350;
export const EASE_OUT = "cubic-bezier(0.2, 0.8, 0.2, 1)";
export const SPRING = "cubic-bezier(0.34, 1.56, 0.64, 1)";

/** A duration, or 0 when motion is off: pass it to every Svelte transition. */
export const ms = (duration: number) => (motionAllowed() ? duration : 0);

/** Plays a one-off Web Animation, or nothing when motion is off. */
export function play(el: Element | null | undefined, keyframes: Keyframe[], options: KeyframeAnimationOptions) {
  if (!el || !motionAllowed() || typeof el.animate !== "function") return;
  el.animate(keyframes, options);
}

/** A quick grow and settle, for a number or pill that just changed. */
export const pop = (el: Element | null | undefined) =>
  play(el, [{ transform: "scale(1)" }, { transform: "scale(1.18)", offset: 0.4 }, { transform: "scale(1)" }],
    { duration: SLOW, easing: SPRING });

/** One short shake, for the control that just failed. */
export const shake = (el: Element | null | undefined) =>
  play(el, [0, -6, 5, -3, 2, 0].map((x) => ({ transform: `translateX(${x}px)` })), { duration: SLOW, easing: EASE_OUT });

/** Tilts a card toward the pointer, through `--tilt-x` and `--tilt-y` (degrees), which `.lift-card` reads. */
export const tilt: Action<HTMLElement> = (node) => {
  const move = (e: PointerEvent) => {
    if (!motionAllowed() || e.pointerType === "touch") return;
    const r = node.getBoundingClientRect();
    const x = (e.clientX - r.left) / r.width - 0.5;
    const y = (e.clientY - r.top) / r.height - 0.5;
    node.style.setProperty("--tilt-x", `${(-y * 12).toFixed(2)}deg`);
    node.style.setProperty("--tilt-y", `${(x * 10).toFixed(2)}deg`);
  };
  const leave = () => { node.style.removeProperty("--tilt-x"); node.style.removeProperty("--tilt-y"); };
  node.addEventListener("pointermove", move);
  node.addEventListener("pointerleave", leave);
  return { destroy() { node.removeEventListener("pointermove", move); node.removeEventListener("pointerleave", leave); } };
};
