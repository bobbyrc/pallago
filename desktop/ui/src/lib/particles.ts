// polish: sparks, rings and confetti. DOM elements animated with transform and opacity only (keyframes in
// app.css), removed when they finish, at most CAP on screen at once, and never created when motion is off.
import { motionAllowed } from "./motion";

export const CAP = 150;
export const BRAND = ["#1f8fe5", "#22c3e6", "#f2811d", "#f5b62a", "#18a077", "#7ed957", "#e0528a"];
export const GOLD = ["#f5b62a", "#f2811d", "#fff1c4"];

let live = 0;
/** How many particles are on screen now; for tests. */
export const liveParticles = () => live;

function add(kind: string, style: Record<string, string>, lifeMs: number) {
  if (!motionAllowed() || live >= CAP || typeof document === "undefined") return;
  const el = document.createElement("i");
  el.className = `particle ${kind}`;
  el.setAttribute("aria-hidden", "true");
  for (const [k, v] of Object.entries(style)) el.style.setProperty(k, v);
  document.body.appendChild(el);
  live++;
  let gone = false;
  const remove = () => { if (gone) return; gone = true; el.remove(); live--; };
  el.addEventListener("animationend", remove, { once: true });
  setTimeout(remove, lifeMs + 200); // in case the animation never runs (a hidden window)
}

/** Sparks flying out from a point, in viewport pixels. */
export function burst(x: number, y: number, count = 12, distance = 46, colors = BRAND) {
  for (let i = 0; i < count; i++) {
    const a = Math.random() * Math.PI * 2, d = distance * (0.4 + Math.random() * 0.6), life = 0.5 + Math.random() * 0.6;
    add("spark", {
      left: `${x - 3.5}px`, top: `${y - 3.5}px`, background: colors[i % colors.length],
      "--x": `${Math.cos(a) * d}px`, "--y": `${Math.sin(a) * d}px`, "--d": `${life}s`,
    }, life * 1000);
  }
}

/** One ring growing out from a point. */
export function ring(x: number, y: number, color = "#f5b62a") {
  add("ring", { left: `${x - 10}px`, top: `${y - 10}px`, "border-color": color }, 800);
}

/** Confetti falling across the whole window. */
export function rain(count = 100, colors = BRAND) {
  const width = globalThis.innerWidth ?? 900;
  for (let i = 0; i < count; i++) {
    const d = 1.8 + Math.random() * 2.2, dl = Math.random() * 1.6;
    add("confetti", {
      left: `${Math.random() * width}px`, background: colors[i % colors.length],
      "--x": `${Math.random() * 160 - 80}px`, "--r": `${Math.random() * 1080 - 540}deg`, "--d": `${d}s`, "--dl": `${dl}s`,
    }, (d + dl) * 1000);
  }
}

/** The centre of an element, in viewport pixels. */
export function centre(el: Element): [number, number] {
  const r = el.getBoundingClientRect();
  return [r.left + r.width / 2, r.top + r.height / 2];
}
