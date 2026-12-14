// Each widget's options, shared by the Overlay screen (which builds the URLs) and the widget
// pages (which read them back). Values travel as URL parameters; booleans are "1" and "0".
import type { Widget } from "./types";

export const WIDGETS: Widget[] = ["cards", "map", "stuck", "recap"];

export const WIDGET_NAMES: Record<Widget, string> = {
  cards: "Item cards",
  map: "Multiworld map",
  stuck: "Stuck meter",
  recap: "Recap card",
};

/** The Browser Source size the Overlay screen suggests. */
export const SIZES: Record<Widget, { width: number; height: number }> = {
  cards: { width: 440, height: 420 },
  map: { width: 640, height: 400 },
  stuck: { width: 380, height: 160 },
  recap: { width: 480, height: 400 },
};

export type OptionDef =
  | { key: string; label: string; kind: "boolean"; default: boolean }
  | { key: string; label: string; kind: "number"; default: number; min: number; max: number };

export const OPTIONS: Record<Widget, OptionDef[]> = {
  cards: [
    { key: "filler", label: "Show filler items", kind: "boolean", default: false },
    { key: "sent", label: "Show items you send", kind: "boolean", default: true },
    { key: "seconds", label: "Seconds a card stays", kind: "number", default: 6, min: 1, max: 60 },
    { key: "max", label: "Most cards at once", kind: "number", default: 3, min: 1, max: 10 },
  ],
  map: [{ key: "players", label: "Most players shown", kind: "number", default: 12, min: 2, max: 50 }],
  stuck: [{ key: "minutes", label: "Minutes before the meter appears", kind: "number", default: 1, min: 0, max: 120 }],
  recap: [],
};

export type OptionValues = Record<string, number | boolean>;

/** Every option of `widget`, from URL values; a missing or bad value is the default, numbers are clamped. */
export function parseOptions(widget: Widget, values: Record<string, string> | URLSearchParams): OptionValues {
  const get = (key: string) => (values instanceof URLSearchParams ? values.get(key) : values[key]) ?? null;
  const out: OptionValues = {};
  for (const def of OPTIONS[widget]) {
    const raw = get(def.key);
    if (def.kind === "boolean") {
      out[def.key] = raw === "1" ? true : raw === "0" ? false : def.default;
    } else {
      const n = raw === null || raw.trim() === "" ? NaN : Math.round(Number(raw));
      out[def.key] = Number.isFinite(n) ? Math.min(def.max, Math.max(def.min, n)) : def.default;
    }
  }
  return out;
}

/** The URL values for `options`, only those moved off their default. */
export function optionValues(widget: Widget, options: OptionValues): Record<string, string> {
  const out: Record<string, string> = {};
  for (const def of OPTIONS[widget]) {
    const value = options[def.key];
    if (value === undefined || value === def.default) continue;
    out[def.key] = typeof value === "boolean" ? (value ? "1" : "0") : String(value);
  }
  return out;
}

/** `/overlay/cards?theme=…&…`: the widget's path and query. */
export function widgetPath(widget: Widget, theme: string, values: Record<string, string>): string {
  const query = new URLSearchParams({ theme, ...optionValues(widget, parseOptions(widget, values)) });
  return `/overlay/${widget}?${query}`;
}

export const isWidget = (name: string | null | undefined): name is Widget => WIDGETS.includes(name as Widget);
