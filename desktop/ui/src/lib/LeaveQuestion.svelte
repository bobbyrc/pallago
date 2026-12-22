<script lang="ts">
  // Asked before starting or joining would end the live connection: Stay is the safe answer, so it has focus.
  import type { Leave } from "./leave";

  let { question, onanswer }: { question: Leave | null; onanswer: (yes: boolean) => void } = $props();
  let dialog = $state<HTMLDialogElement>();
  // Answered once per question: a button also closes the dialog, and that close must not answer again.
  let answered = false;
  function answer(yes: boolean) {
    if (answered) return;
    answered = true;
    onanswer(yes);
  }

  $effect(() => {
    if (question && dialog && !dialog.open) { answered = false; dialog.showModal(); }
    if (!question && dialog?.open) dialog.close();
  });
</script>

<dialog bind:this={dialog} aria-labelledby="leave-title" onclose={() => answer(false)}>
  {#if question}
    <h2 id="leave-title" class="rounded">{question.message}</h2>
    <div class="buttons">
      <!-- svelte-ignore a11y_autofocus -->
      <button class="plain" autofocus onclick={() => answer(false)}>Stay</button>
      <button class="accent-button" onclick={() => answer(true)}>{question.yes}</button>
    </div>
  {/if}
</dialog>

<style>
  dialog {
    width: 400px; padding: 20px; border: 1px solid var(--separator); border-radius: 12px;
    background: var(--panel); color: var(--text); display: flex; flex-direction: column; gap: 10px; font-size: 13px;
    box-shadow: var(--shadow-lift);
  }
  dialog:not([open]) { display: none; }
  dialog::backdrop { background: rgb(0 0 0 / 0.35); }
  dialog h2 { font-size: 15px; overflow-wrap: anywhere; }
  .buttons { display: flex; justify-content: flex-end; gap: 14px; margin-top: 6px; }
  .plain:hover:not(:disabled) { text-decoration: underline; text-underline-offset: 2px; }
  dialog[open] { animation: rise var(--dur-base) var(--ease-out); }
  @media (prefers-reduced-motion: no-preference) { dialog[open]::backdrop { animation: backdrop-in var(--dur-base) var(--ease-out); } }
  @keyframes backdrop-in { from { opacity: 0; } }
</style>
