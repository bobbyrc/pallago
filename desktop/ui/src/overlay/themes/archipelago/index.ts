// Archipelago: every player's world is an island in a shared sea, items sail between them as boats,
// deliveries arrive as stamped parcels, being stuck is being becalmed, and the recap is the captain's log.
import type { Theme } from "..";
import Cards from "./Cards.svelte";
import Map from "./Map.svelte";
import Recap from "./Recap.svelte";
import Stuck from "./Stuck.svelte";

export default { name: "Archipelago", Cards, Map, Stuck, Recap } satisfies Theme;
