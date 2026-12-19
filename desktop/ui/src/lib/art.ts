// library-frontend: covers load once per game per screen visit, and only when a card is on screen.
import type { Action } from "svelte/action";
import type { Cover } from "./api";
export function artLoader(get: (game: string) => Promise<Cover | null>) {
  const memo = new Map<string, Promise<Cover | null>>();
  return (game: string) => {
    let p = memo.get(game);
    if (!p) {
      // Concurrent asks share the in-flight promise; a miss is forgotten so a later card asks again.
      const req = get(game).catch(() => null);
      memo.set(game, req);
      void req.then((v) => { if (v === null && memo.get(game) === req) memo.delete(game); });
      p = req;
    }
    return p;
  };
}
/** Calls `onVisible` once, the first time the element comes within 200 px of the scroll area's view. */
export const whenVisible: Action<HTMLElement, () => void> = (node, onVisible) => {
  if (typeof IntersectionObserver === "undefined") { onVisible(); return {}; }
  const io = new IntersectionObserver((entries) => { if (entries.some((e) => e.isIntersecting)) { io.disconnect(); onVisible(); } }, { rootMargin: "200px" });
  io.observe(node);
  return { destroy: () => io.disconnect() };
};
