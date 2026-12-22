// Asks before a join or a start would leave the game the tracker is connected to. Every such path goes through
// guardJoins, so no screen needs its own question.
import type { Backend, PlayView, SessionView } from "./api";
import { inRoom } from "./routing";

/** The question: what to say, and the label of the button that leaves (the other button stays). */
export interface Leave { message: string; yes: string }

/** `session` and `name` are read when asked, so they are current. `ask` resolves true to leave, false to stay. */
export function guardJoins(backend: Backend, session: () => SessionView | null, name: () => string, ask: (q: Leave) => Promise<boolean>): Backend {
  const inside = (address: string, player: string) => {
    const s = session();
    return s !== null && inRoom(s.status) && s.room === address.trim().replace(/^[a-z]+:\/\//i, "") && s.slotName === player.trim();
  };
  // Leave the connected game, or refuse by throwing an empty error (callers show nothing and reset their busy state).
  const mayLeave = async (verb: "join" | "start") => {
    const s = session();
    if (!s || !inRoom(s.status)) return;
    const yes = verb === "join" ? "Leave and join" : "Leave and start";
    if (!(await ask({ message: `You're playing ${name()}. Leave it and ${verb} this game?`, yes }))) throw new Error("");
  };
  // The same for a target that may be a link; a dead one rejects here, so it never costs the live connection.
  const mayLeaveFor = async (target: string, player: string, verb: "join" | "start") => {
    const s = session();
    if (!s || !inRoom(s.status)) return;
    const room = await backend.lookUpRoom(target);
    if (!inside(room.address, player)) await mayLeave(verb);
  };
  let view: PlayView | null = null;
  let openPath = "";
  let typed = "";
  return Object.assign(Object.create(backend), {
    async join(target: string, player: string, password: string | null) {
      await mayLeaveFor(target, player, "join");
      return backend.join(target, player, password);
    },
    async playOpen(path: string) {
      if (path !== openPath) { openPath = path; typed = ""; } // a different patch forgets the address typed for the last one
      view = await backend.playOpen(path);
      return view;
    },
    async playSetRoomAddress(address: string) {
      typed = address.trim();
      return backend.playSetRoomAddress(address);
    },
    async playStart() {
      const address = view?.patch.server || typed;
      // shortcut: with no address, the same game is recognised by title and player name, so two different games with the same title and player name are taken for one and not asked about; upgrade by comparing the room address the core reports.
      const same = address ? inside(address, view?.patch.playerName ?? "")
        : view !== null && view.patch.game === session()?.game && view.patch.playerName === session()?.slotName;
      if (!same) await mayLeave("start");
      return backend.playStart();
    },
    async recipePlay(id: string, address: string, slot: string, password: string) {
      await mayLeaveFor(address, slot, "start");
      return backend.recipePlay(id, address, slot, password);
    },
    // The tracker must not sit reconnecting to a game this computer has stopped.
    async hostStop() {
      await stopHostedRoom();
      return backend.hostStop();
    },
    async hostReset() {
      await stopHostedRoom();
      return backend.hostReset();
    },
  } satisfies Partial<Backend>);

  async function stopHostedRoom() {
    const h = await backend.host();
    const s = session();
    if (h.phase.kind === "hosted" && h.phase.game.onThisComputer && s && inRoom(s.status) && s.room === h.phase.game.joinAddress) {
      await backend.disconnect();
    }
  }
}
