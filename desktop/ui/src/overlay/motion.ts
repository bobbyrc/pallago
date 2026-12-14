// "Reduce motion": the OS setting, or `motion=off` in the widget's URL. Themes get the result as `motion`.
export function motionAllowed(params: URLSearchParams, matchMedia = globalThis.matchMedia?.bind(globalThis)) {
  if (params.get("motion") === "off") return false;
  return !matchMedia?.("(prefers-reduced-motion: reduce)").matches;
}
