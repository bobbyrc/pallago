// The theme registry: theme id -> its four widget components. Adding a theme is one import and one entry.
import type { Component } from "svelte";
import type { CardsProps, MapProps, RecapProps, StuckProps } from "../types";
import archipelago from "./archipelago";
import plain from "./plain";
import ribbons from "./ribbons";
import simple from "./simple";

export interface Theme {
  /** Shown in the Overlay screen's theme picker. */
  name: string;
  Cards: Component<CardsProps>;
  Map: Component<MapProps>;
  Stuck: Component<StuckProps>;
  Recap: Component<RecapProps>;
}

export const themes: Record<string, Theme> = {
  archipelago,
  plain,
  ribbons,
  simple,
};

/** The theme a widget starts with. */
export const DEFAULT_THEME = "archipelago";

/** `id` when registered, else the default theme, else plain. */
export function resolveTheme(id: string | null | undefined): string {
  if (id && id in themes) return id;
  return DEFAULT_THEME in themes ? DEFAULT_THEME : "plain";
}
