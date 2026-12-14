// The four item-kind symbols every theme uses: SVG paths on a 24-unit square.
import type { ItemKind } from "./types";

export const SYMBOLS: Record<ItemKind, { label: string; path: string }> = {
  // A five-pointed star.
  progression: { label: "Progression item", path: "M12 1.8l3.1 6.6 7.2.8-5.4 4.9 1.5 7.1L12 17.6l-6.4 3.6 1.5-7.1-5.4-4.9 7.2-.8z" },
  // A cut gem.
  useful: { label: "Useful item", path: "M6 3h12l4.5 6L12 21.5 1.5 9zM4.3 9h15.4M9 3l-1.6 6L12 21.5 16.6 9 15 3" },
  // A plain dot.
  filler: { label: "Filler item", path: "M12 6.5a5.5 5.5 0 1 1 0 11 5.5 5.5 0 0 1 0-11z" },
  // A warning triangle.
  trap: { label: "Trap", path: "M12 2.5 23 21.5H1zM12 9.5v5.5M12 17.5v1" },
};
