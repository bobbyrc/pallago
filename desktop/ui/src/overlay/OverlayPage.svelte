<script lang="ts">
  // One widget page: reads the feed, runs the widget's shared logic, and hands the theme's component its props.
  // Themes draw on a canvas of the widget's suggested size; this scales it to fit the OBS source.
  import { onMount } from "svelte";
  import { CardQueue, toCard } from "./cards";
  import type { Feed } from "./feed.svelte";
  import { mapNodes, onMap, PULSE_MS, VOYAGE_MS, voyageOf } from "./map";
  import { motionAllowed } from "./motion";
  import { parseOptions, SIZES } from "./options";
  import { recapLines, stuckState } from "./stuck";
  import { resolveTheme, themes } from "./themes";
  import type { Card, MapProps, Voyage, Widget } from "./types";

  let { widget, params, feed, now = Date.now }: {
    widget: Widget; params: URLSearchParams; feed: Feed; now?: () => number;
  } = $props();

  // svelte-ignore state_referenced_locally
  const theme = themes[resolveTheme(params.get("theme"))];
  // svelte-ignore state_referenced_locally
  const options = parseOptions(widget, params);
  // svelte-ignore state_referenced_locally
  const motion = motionAllowed(params);
  // svelte-ignore state_referenced_locally
  const size = SIZES[widget];

  // svelte-ignore state_referenced_locally
  let clock = $state(now());
  let cards = $state<Card[]>([]);
  let voyages = $state<Voyage[]>([]);
  let pulsing = $state(new Set<number>());
  let latest = $state<MapProps["latest"]>(null);
  let scale = $state(1);

  onMount(() => {
    const queue = new CardQueue({ max: options.max as number, seconds: options.seconds as number }, (v) => (cards = v));
    const timers = new Set<ReturnType<typeof setTimeout>>();
    const later = (ms: number, f: () => void) => {
      const t = setTimeout(() => { timers.delete(t); f(); }, ms);
      timers.add(t);
    };
    const stopItems = feed.onItem((item) => {
      if (widget === "cards") {
        const card = toCard(item, feed.players, { filler: options.filler as boolean, sent: options.sent as boolean });
        if (card) queue.push(card);
      }
      if (widget !== "map") return;
      if (item.kind === "progression") latest = { item: item.item, sender: item.senderName, receiver: item.receiverName };
      const voyage = voyageOf(item);
      if (voyage) {
        voyages = [...voyages, voyage];
        later(VOYAGE_MS, () => (voyages = voyages.filter((v) => v.id !== voyage.id)));
      } else if (item.role === "both") {
        pulsing = new Set([...pulsing, item.sender]);
        later(PULSE_MS, () => (pulsing = new Set([...pulsing].filter((s) => s !== item.sender))));
      }
    });
    const stopSnapshots = feed.onSnapshot(() => {
      queue.clear();
      for (const t of timers) clearTimeout(t);
      timers.clear();
      voyages = [];
      pulsing = new Set();
      latest = null;
    });
    const tick = setInterval(() => (clock = now()), 1000);
    const fit = () => (scale = Math.min(innerWidth / size.width, innerHeight / size.height));
    fit();
    addEventListener("resize", fit);
    return () => {
      stopItems();
      stopSnapshots();
      queue.dispose();
      clearInterval(tick);
      for (const t of timers) clearTimeout(t);
      removeEventListener("resize", fit);
    };
  });

  const map = $derived(mapNodes(feed.players, options.players as number, feed.stats, pulsing));
</script>

<div class="stage" data-widget={widget} style:width="{size.width}px" style:height="{size.height}px" style:transform="scale({scale})">
  {#if widget === "cards"}
    <theme.Cards {cards} {motion} />
  {:else if widget === "map"}
    <theme.Map nodes={feed.connected ? map.nodes : []} more={feed.connected ? map.more : 0}
      voyages={onMap(voyages, map.nodes)} {latest} {motion} />
  {:else if widget === "stuck"}
    <theme.Stuck state={stuckState(feed.stuck, feed.connected, clock, options.minutes as number)} {motion} />
  {:else}
    <theme.Recap visible={feed.recap} {...recapLines(feed.stats, feed.stuck, clock)} {motion} />
  {/if}
</div>

<style>
  .stage { position: absolute; top: 0; left: 0; transform-origin: top left; overflow: hidden; }
</style>
