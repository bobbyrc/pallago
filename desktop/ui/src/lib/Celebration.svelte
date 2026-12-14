<script lang="ts">
  // polish: the celebration layer, mounted once above every screen. It draws the key-item banners and the
  // goal card from the core's `moment` events. It takes no pointer events except the goal card's dismiss.
  import { onMount, tick } from "svelte";
  import { backOut } from "svelte/easing";
  import { fade, fly, scale } from "svelte/transition";
  import type { Backend, Moment } from "./api";
  import CountUp from "./CountUp.svelte";
  import { BASE, SLOW, motionAllowed, ms, play } from "./motion";
  import { BRAND, GOLD, burst, centre, rain, ring } from "./particles";
  import mark from "../assets/mark.png";

  let { backend }: { backend: Backend } = $props();

  /** How long each banner stays, and the most that may wait before they collapse into one. */
  const SHOW_MS = 2500;
  const MAX_WAITING = 3;

  interface Banner { id: number; items: { item: string; from: string }[] }
  type Goal = Extract<Moment, { kind: "goal" }>;

  let nextId = 0;
  let waiting: Banner[] = [];
  let current = $state<Banner | null>(null);
  let goal = $state<Goal | null>(null);
  let flash = $state<HTMLElement>();
  let icon = $state<HTMLElement>();
  let dialog = $state<HTMLElement>();
  let returnFocus: HTMLElement | null = null;
  let timer: ReturnType<typeof setTimeout> | undefined;

  onMount(() => {
    const stop = backend.onEvent((e) => { if (e.kind === "moment") onMoment(e.value); });
    return () => { stop(); clearTimeout(timer); };
  });

  function onMoment(m: Moment) {
    if (m.kind === "keyItem") enqueue({ item: m.item, from: m.from });
    else void showGoal(m);
  }

  /** One banner at a time; past three waiting, they become one ("4 key items") so a release can't flood. */
  function enqueue(item: Banner["items"][number]) {
    waiting.push({ id: nextId++, items: [item] });
    if (waiting.length > MAX_WAITING) waiting = [{ id: nextId++, items: waiting.flatMap((b) => b.items) }];
    if (timer === undefined) showNext();   // nothing showing and no gap running
  }

  function showNext() {
    timer = undefined;
    current = waiting.shift() ?? null;
    if (!current) return;
    void tick().then(sparkle);
    timer = setTimeout(() => {
      current = null;
      timer = setTimeout(showNext, ms(BASE));
    }, SHOW_MS);
  }

  function sparkle() {
    if (!motionAllowed()) return;
    play(flash, [{ opacity: 0.35, background: "#f5b62a" }, { opacity: 0, background: "#f5b62a" }], { duration: 700, easing: "ease-out" });
    setTimeout(() => {
      if (!icon) return;
      const [x, y] = centre(icon);
      ring(x, y, "#f5b62a");
      burst(x, y, 26, 170, GOLD);
    }, 260);
  }

  const title = (b: Banner) => (b.items.length === 1 ? b.items[0].item : `${b.items.length} key items`);
  function detail(b: Banner) {
    if (b.items.length === 1) return `Key item from ${b.items[0].from}`;
    const names = [...new Set(b.items.map((i) => i.from))];
    const shown = names.length > 3 ? [...names.slice(0, 3), "others"] : names;
    return `From ${shown.length > 1 ? `${shown.slice(0, -1).join(", ")} and ${shown.at(-1)}` : shown[0]}`;
  }

  async function showGoal(m: Goal) {
    if (!goal) returnFocus = document.activeElement instanceof HTMLElement ? document.activeElement : null;
    goal = m;
    await tick();
    dialog?.focus();
    if (!motionAllowed()) return;
    play(flash, [{ opacity: 0.6, background: "#fff" }, { opacity: 0, background: "#fff" }], { duration: 700, easing: "ease-out" });
    const [x, y] = [innerWidth / 2, innerHeight * 0.45];
    [0, 180, 360].forEach((d, i) => setTimeout(() => ring(x, y, BRAND[i * 2]), d));
    burst(x, y, 50, 380);
    rain(90);
  }

  function closeGoal() {
    goal = null;
    returnFocus?.focus();
    returnFocus = null;
  }

  function onGoalKey(e: KeyboardEvent) {
    if (e.key === "Escape" || e.key === "Enter") { e.preventDefault(); closeGoal(); }
    else if (e.key === "Tab") e.preventDefault();   // the card is the only stop while it shows
  }
</script>

<div class="layer">
  <div class="flash" bind:this={flash} aria-hidden="true"></div>
  <div class="banners" role="status" aria-live="polite">
    {#if current}
      {#key current.id}
        <div class="banner" in:fly={{ y: -90, duration: ms(SLOW + 150), easing: backOut }} out:fade={{ duration: ms(BASE) }}>
          <span class="icon" bind:this={icon}>
            <svg width="26" height="26" viewBox="0 0 24 24" aria-hidden="true"><path fill="currentColor"
              d="M12 2.8l2.7 5.6 6.1.8-4.5 4.3 1.1 6.1L12 16.7l-5.4 2.9 1.1-6.1-4.5-4.3 6.1-.8z" /></svg>
          </span>
          <span class="words">
            <b class="rounded">{title(current)}</b>
            <small>{detail(current)}</small>
          </span>
        </div>
      {/key}
    {/if}
  </div>
  {#if goal}
    <!-- svelte-ignore a11y_no_noninteractive_element_interactions, a11y_click_events_have_key_events -->
    <div class="goal" role="dialog" aria-modal="true" aria-labelledby="goal-title" aria-describedby="goal-detail" tabindex="-1"
      bind:this={dialog} onclick={closeGoal} onkeydown={onGoalKey} transition:fade={{ duration: ms(BASE) }}>
      <div class="card" in:scale={{ start: 0.5, duration: ms(SLOW + 350), easing: backOut }}>
        <img src={mark} alt="" width="92" height="92" />
        <h2 id="goal-title" class="rounded">Goal complete!</h2>
        <p id="goal-detail">{goal.game}, as {goal.slotName}</p>
        <div class="stats">
          <div><b class="rounded"><CountUp value={goal.checks} from={0} delay={500} /></b><span>checks</span></div>
          <div><b class="rounded"><CountUp value={goal.itemsSent} from={0} delay={650} /></b><span>items sent</span></div>
        </div>
        <p class="dismiss">Click or press Enter to continue</p>
      </div>
    </div>
  {/if}
</div>

<style>
  .layer { position: fixed; inset: 0; pointer-events: none; z-index: 50; }
  .flash { position: absolute; inset: 0; opacity: 0; }

  .banners { position: absolute; top: 26px; left: 0; right: 0; display: flex; justify-content: center; }
  .banner {
    display: flex; align-items: center; gap: 16px; padding: 14px 26px 14px 14px; border-radius: 20px; white-space: nowrap;
    max-width: calc(100% - 48px);
    background: linear-gradient(135deg, #3a2a0c, #5a2f08); color: #fff5dc;
    box-shadow: 0 0 0 2px var(--gold), 0 20px 60px rgb(242 129 29 / 0.55);
  }
  .icon {
    position: relative; flex: none; width: 54px; height: 54px; border-radius: 16px; display: grid; place-items: center; color: #fff;
    background: linear-gradient(150deg, var(--gold), var(--orange));
    box-shadow: 0 8px 18px rgb(242 129 29 / 0.55), inset 0 1px 0 rgb(255 255 255 / 0.45);
    animation: pop 0.7s var(--ease-spring);
  }
  .icon::before {
    content: ""; position: absolute; inset: -26px; border-radius: 50%; z-index: -1;
    background: repeating-conic-gradient(rgb(245 182 42 / 0.55) 0 12deg, transparent 12deg 30deg);
    -webkit-mask: radial-gradient(closest-side, #000 40%, transparent); mask: radial-gradient(closest-side, #000 40%, transparent);
    animation: rays 6s linear infinite;
  }
  @keyframes rays { to { transform: rotate(360deg); } }
  .words { display: flex; flex-direction: column; min-width: 0; }
  .words b { font-size: 20px; letter-spacing: 0.01em; overflow: hidden; text-overflow: ellipsis; }
  .words small { color: #f5d79a; font-size: 12px; text-transform: uppercase; letter-spacing: 0.1em; overflow: hidden; text-overflow: ellipsis; }

  .goal {
    position: absolute; inset: 0; display: grid; place-items: center; pointer-events: auto; cursor: pointer;
    background: radial-gradient(circle at 50% 45%, rgb(24 160 119 / 0.55), rgb(0 0 0 / 0.78) 70%);
  }
  .goal:focus-visible { outline: none; }
  .goal:focus-visible .card { outline: 2px solid var(--focus); outline-offset: 6px; }
  .card { position: relative; isolation: isolate; padding: 34px 56px 22px; border-radius: 26px; text-align: center; box-shadow: var(--shadow-lift); }
  .card::before {
    content: ""; position: absolute; inset: -3px; border-radius: 28px; z-index: -2;
    background: conic-gradient(from var(--angle), var(--blue), var(--cyan), var(--green), var(--lime), var(--gold), var(--orange), var(--pink), var(--blue));
    animation: turn 3s linear infinite;
  }
  .card::after { content: ""; position: absolute; inset: 0; border-radius: 26px; background: var(--panel); z-index: -1; }
  img { display: block; margin: 0 auto; filter: drop-shadow(0 10px 24px rgb(31 143 229 / 0.6)); animation: trophy 1s var(--ease-spring) 0.15s both; }
  @keyframes trophy { 0% { transform: scale(0) rotate(-180deg); } 100% { transform: none; } }
  h2 { font-size: 32px; margin: 8px 0 4px; color: var(--accent-text); }
  @supports (background-clip: text) or (-webkit-background-clip: text) {
    h2 { background: linear-gradient(90deg, #0f7a5a, #1769b8 55%, #6a48c9); -webkit-background-clip: text; background-clip: text; color: transparent; }
    :global(:root[data-appearance="dark"]) h2 { background-image: linear-gradient(90deg, var(--cyan), var(--lime), var(--gold), var(--orange)); }
  }
  @media (prefers-color-scheme: dark) {
    :global(:root:not([data-appearance="light"])) h2 { background-image: linear-gradient(90deg, var(--cyan), var(--lime), var(--gold), var(--orange)); }
  }
  p { color: var(--muted); }
  .stats { display: flex; gap: 26px; justify-content: center; margin-top: 14px; }
  .stats > div { animation: rise 0.5s var(--ease-out) both; }
  .stats > div:nth-child(1) { animation-delay: 0.5s; }
  .stats > div:nth-child(2) { animation-delay: 0.65s; }
  .stats b { display: block; font-size: 22px; color: var(--text); }
  .stats span { font-size: 11px; color: var(--muted); text-transform: uppercase; letter-spacing: 0.08em; }
  .dismiss { margin-top: 18px; font-size: 11px; }
</style>
