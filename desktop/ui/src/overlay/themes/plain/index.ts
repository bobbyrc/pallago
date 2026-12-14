// Plain: unstyled but complete, the reference every theme copies from.
import type { Theme } from "..";
import Cards from "./Cards.svelte";
import Map from "./Map.svelte";
import Recap from "./Recap.svelte";
import Stuck from "./Stuck.svelte";

export default { name: "Plain", Cards, Map, Stuck, Recap } satisfies Theme;
