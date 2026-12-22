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
  // launch: launch the game by itself once this start is ready (one press of "Launch game"); false for every other way in.
  | { kind: "starting"; id: string; fromSolo: boolean; labels?: string[]; launch: boolean }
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

/** An open destination first; then the tracker while in a room the player has not left for a page; Home the rest of the time. */
export function screenFor(destination: Destination | null, status: ConnectionStatus, away: boolean): "destination" | "tracker" | "home" {
  if (destination) return "destination";
  return inRoom(status) && !away ? "tracker" : "home";
}

/** Where the player is: an open destination, the first screen's page, and whether they left the tracker while connected. */
export interface Where { destination: Destination | null; page: HomePage | null; away: boolean }

/**
 * A destination that joins a room (Join, Host, Play) closes once the connection is made, so the tracker shows.
 * Leaving the room from the tracker lands on Runs, where the run just played is.
 */
export function afterStatusChange(where: Where, before: ConnectionStatus, after: ConnectionStatus): Where {
  const { destination, page, away } = where;
  const joined = after.kind === "connected" && before.kind !== "connected" && before.kind !== "reconnecting";
  // flows: the Play step stays open while its game finishes starting; "Open the tracker" leaves it.
  if (joined) {
    const closes = destination && destination.kind !== "playerFile" && destination.kind !== "starting" && destination.kind !== "inviting";
    return { destination: closes ? null : destination, page, away: false };
  }
  if (inRoom(before) && !inRoom(after) && screenFor(destination, before, away) === "tracker") return { ...where, page: "runs" };
  return where;
}

/** The open chat marks its lines seen; a message that arrives while the player is on another page is not seen. */
export const chatOnScreen = (screen: ReturnType<typeof screenFor>, section: Section) => screen === "tracker" && section === "chat";

// twitch-screen:
/** A screen opened over the tracker goes back to it, so its back control says Back there and Home elsewhere. */
export const backLabel = (status: ConnectionStatus, away: boolean) => (inRoom(status) && !away ? "Back" : "Home");

/** What to do when RetroArch has just closed: Play comes back only over a tracker the player has not left. */
export function onRetroarchClosed(destination: Destination | null, away: boolean): "open" | "remember" | "nothing" {
  if (away) return "remember";
  return destination ? "nothing" : "open";
}
