// RootView's routing rule from the Swift app, as plain functions so tests can pin it down.
import type { ConnectionStatus, RecentRoom } from "./api";

// library-home: the game picked in the Library's drawer, which Play by myself and Play with friends start from.
/** The game chosen in the Library: its title, and its recipe id for a PC game (null for a ROM game). */
export type Pick = { game: string; recipe: string | null };

/** A screen opened from the first screen (the Library). Each one comes back to the first screen through its own Back or Home button. */
export type Destination =
  | { kind: "join"; resume: RecentRoom | null }
  | { kind: "playerFile" }
  | { kind: "host" }
  | { kind: "play"; path: string }
  // community: `file` is an .apworld the player opened or dropped, to confirm installing.
  | { kind: "community"; file: string | null }
  // overlay:
  | { kind: "overlay" }
  // recipes:
  | { kind: "recipe"; id: string }
  // flows: Play by myself's first two steps, and the Play step that starts a game (fromSolo: it came from there).
  | { kind: "solo"; pick: Pick }
  | { kind: "starting"; id: string; fromSolo: boolean; labels?: string[] }
  // twitch-screen:
  | { kind: "twitch" }
  // invited: the one box for a link or a friend's file (`file`: one dropped on Home), and making the file for a friend.
  | { kind: "invited"; file: string | null }
  | { kind: "noLink" }
  // friends: the set-up path, and inviting the friends of a game still collecting them.
  | { kind: "friendsPick"; pick: Pick }
  | { kind: "inviting"; id: string };

// friends:
/** Play with friends' step labels: the fourth is the Play step that starts the game. */
export const FRIENDS_STEPS = ["Pick a game", "Settings", "Invite", "Play"];
/** The message a host sends each friend; it tells them how to answer with a file. */
export const INVITE_MESSAGE = `Want to play with me in pallago? Open pallago, choose "I was invited", then "I don't have a link yet", pick your game, and send me the file it gives you.`;

/** The first screen's two pages: the runs the player has, and the games they can start. */
export type HomePage = "runs" | "games";

// chat:
/** The tracker window's middle pane, picked in the sidebar. */
export type Section = "tracker" | "items" | "hints" | "chat";

export const inRoom = (status: ConnectionStatus) => status.kind === "connected" || status.kind === "reconnecting";

/** An open destination first; otherwise the tracker while in a room, and Home the rest of the time. */
export function screenFor(destination: Destination | null, status: ConnectionStatus): "destination" | "tracker" | "home" {
  if (destination) return "destination";
  return inRoom(status) ? "tracker" : "home";
}

/** A destination that joins a room (Join, Host, Play) closes once the connection is made, so the tracker shows. */
export function afterStatusChange(destination: Destination | null, before: ConnectionStatus, after: ConnectionStatus) {
  const joined = after.kind === "connected" && before.kind !== "connected" && before.kind !== "reconnecting";
  // flows: the Play step stays open while its game finishes starting; "Open the tracker" leaves it.
  return joined && destination && destination.kind !== "playerFile" && destination.kind !== "starting" && destination.kind !== "inviting" ? null : destination;
}

// twitch-screen:
/** A screen opened over the tracker goes back to it, so its back control says Back there and Home elsewhere. */
export const backLabel = (status: ConnectionStatus) => (inRoom(status) ? "Back" : "Home");
