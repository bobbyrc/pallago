// Ribbons: dark glass panels edged with the logo's blue, orange and green ribbon; items fly as comets.
import type { Theme } from "..";
import Cards from "./Cards.svelte";
import Map from "./Map.svelte";
import Recap from "./Recap.svelte";
import Stuck from "./Stuck.svelte";

export default { name: "Ribbons", Cards, Map, Stuck, Recap } satisfies Theme;
