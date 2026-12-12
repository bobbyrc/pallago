export type Os = "macos" | "windows" | "linux";

/** The OS the screens run on, for the few sentences that differ. `?os=` overrides it for screenshots. */
export function currentOs(search = typeof location === "undefined" ? "" : location.search,
  agent = typeof navigator === "undefined" ? "" : navigator.userAgent): Os {
  const forced = new URLSearchParams(search).get("os");
  if (forced === "macos" || forced === "windows" || forced === "linux") return forced;
  return /Windows/i.test(agent) ? "windows" : /Mac OS X|Macintosh/i.test(agent) ? "macos" : "linux";
}

/** The firewall sentence the host screen adds for a game on this computer; macOS needs none. */
export const FIREWALL: Record<Os, string> = {
  macos: "",
  windows: "If Windows asks whether to allow Pallago through its firewall, allow it.",
  linux: "If a firewall is on, open port 38281.",
};
