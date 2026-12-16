// Simple: calm, small and the same size whatever the text, so the game stays in front.
import type { Theme } from "..";
import Cards from "./Cards.svelte";
import Map from "./Map.svelte";
import Recap from "./Recap.svelte";
import Stuck from "./Stuck.svelte";

export default { name: "Simple", Cards, Map, Stuck, Recap } satisfies Theme;
