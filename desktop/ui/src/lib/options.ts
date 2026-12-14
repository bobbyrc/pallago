import type { JsonValue, OptionsLayout } from "./api";

/** Every option's value, in the order the layout lists them: the change if there is one, else the default. */
export function valuesOf(layout: OptionsLayout, changes: Record<string, JsonValue>): Record<string, JsonValue> {
  const values: Record<string, JsonValue> = {};
  for (const o of [...layout.common, ...layout.more.flatMap((g) => g.options)]) {
    values[o.key] = o.key in changes ? changes[o.key] : o.default;
  }
  return values;
}
