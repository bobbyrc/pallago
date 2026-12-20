<script module lang="ts">
  /** What the confirmation names, and what Install then does. */
  export interface Confirm<T = unknown> {
    game: string; version: string | null; from: string; replaces: string | null; install: () => Promise<T>;
    /** changed-world: set when installing a file the community list didn't check; replaces the usual caution. */
    warning?: string;
  }
</script>

<script lang="ts">
  // community-library: the confirmation before a community game installs, shared by the Community screen and the Library.
  // A community game is Python code that runs on this computer, so nothing installs without it.
  let { confirm, oncancel, oninstall }: { confirm: Confirm | null; oncancel: () => void; oninstall: () => void } = $props();
  let dialog = $state<HTMLDialogElement>();

  $effect(() => {
    if (confirm && dialog && !dialog.open) dialog.showModal();
    if (!confirm && dialog?.open) dialog.close();
  });
</script>

<dialog bind:this={dialog} aria-labelledby="confirm-title" onclose={oncancel}>
  {#if confirm}
    <h2 id="confirm-title" class="rounded">Install {confirm.game}{confirm.version ? ` ${confirm.version}` : ""}{confirm.warning ? " anyway" : ""}?</h2>
    <p>{confirm.from}</p>
    {#if confirm.warning}
      <p class="warning">{confirm.warning}</p>
    {:else}
      <p>Community games are Python code that runs on this computer with your permissions. Install only games from people you trust.</p>
    {/if}
    {#if confirm.replaces !== null}
      <p>{confirm.replaces ? `Replaces version ${confirm.replaces}.` : "Replaces the copy that's installed."}</p>
    {/if}
    <div class="buttons">
      <button class="plain" onclick={oncancel}>Cancel</button>
      <button class="accent-button" onclick={oninstall}>{confirm.warning ? "Install anyway" : "Install"}</button>
    </div>
  {/if}
</dialog>

<style>
  dialog {
    width: 400px; padding: 20px; border: 1px solid var(--separator); border-radius: 12px;
    background: var(--panel); color: var(--text); display: flex; flex-direction: column; gap: 10px; font-size: 13px;
    /* polish-library: lift the confirmation dialog off the window */
    box-shadow: var(--shadow-lift);
  }
  dialog:not([open]) { display: none; }
  dialog::backdrop { background: rgb(0 0 0 / 0.35); }
  dialog h2 { font-size: 15px; }
  .warning { color: var(--hint); }
  .buttons { display: flex; justify-content: flex-end; gap: 14px; margin-top: 6px; }
  .plain:hover:not(:disabled) { text-decoration: underline; text-underline-offset: 2px; }
  dialog[open] { animation: rise var(--dur-base) var(--ease-out); }
  /* polish-library: app.css's reduce-motion rule doesn't reach ::backdrop, so the fade asks for motion itself. */
  @media (prefers-reduced-motion: no-preference) { dialog[open]::backdrop { animation: backdrop-in var(--dur-base) var(--ease-out); } }
  @keyframes backdrop-in { from { opacity: 0; } }
</style>
