<script lang="ts">
  import Icon from "../lib/Icon.svelte";
  import LiftCard from "../lib/LiftCard.svelte";

  // friends: "Play with friends" asks who sets the game up. Setting it up goes to the picker; a friend's
  // game goes to "I was invited", where the friend's invite is pasted.
  let { onDone, onSetUp, onInvited }: { onDone: () => void; onSetUp: () => void; onInvited: () => void } = $props();
</script>

<svelte:window onkeydown={(e) => { if (e.key === "Escape") onDone(); }} />

<div class="wrap">
  <h1 class="rounded">Play with friends</h1>
  <p class="sub muted">One of you sets the game up. Everyone else joins it.</p>

  <div class="grid">
    <LiftCard title="I'm setting it up" detail="You invite your friends, and press Start when everyone is in."
      icon="house" pair="pair-host" onclick={onSetUp} />
    <LiftCard title="A friend is setting it up" detail="They send you an invite. Paste it and pick your game."
      icon="envelope" pair="pair-join" onclick={onInvited} />
  </div>

  <div class="foot">
    <button class="plain back" onclick={onDone}><Icon name="chevronLeft" size={12} /> Back</button>
  </div>
</div>

<style>
  .wrap { width: 660px; max-width: 100%; margin: 0 auto; padding: 26px 0; }
  h1 { font-size: 22px; margin-top: 18px; }
  .sub { font-size: 13px; margin-top: 3px; }
  .grid { display: grid; grid-template-columns: repeat(2, minmax(0, 1fr)); gap: 12px; margin-top: 14px; }
  .grid :global(.detail) { white-space: normal; }
  .foot { display: flex; justify-content: space-between; align-items: center; margin-top: 18px; }
  .back { display: inline-flex; align-items: center; gap: 6px; font-size: 12px; color: var(--muted); }
</style>
