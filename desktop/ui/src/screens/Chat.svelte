<script lang="ts">
  import { tick } from "svelte";
  import { fly } from "svelte/transition";
  import { BASE, ms } from "../lib/motion";
  import type { Backend, ChatMessageView } from "../lib/api";

  let { chat, backend }: { chat: ChatMessageView[]; backend: Backend } = $props();
  let text = $state("");
  let error = $state("");
  let sending = $state(false);
  let log = $state<HTMLElement>();
  let input = $state<HTMLInputElement>();

  // The same name always gets the same colour; all four read at 4.5:1 on the window in both appearances.
  const COLOURS = 4;
  function colour(name: string) {
    let h = 0;
    for (const c of name) h = (h * 31 + c.charCodeAt(0)) | 0;
    return `player-${Math.abs(h) % COLOURS}`;
  }

  // Follow new lines only while the reader is at the bottom, so scrolling back to read isn't undone
  // by the snapshots every tracker change sends.
  let atBottom = true;
  let newest: number | undefined;
  const onScroll = () => { if (log) atBottom = log.scrollHeight - log.scrollTop - log.clientHeight < 24; };
  $effect(() => {
    const id = chat.at(-1)?.id;
    if (id === newest) return;
    newest = id;
    if (atBottom) void tick().then(() => log?.scrollTo({ top: log.scrollHeight }));
  });

  async function send(e: SubmitEvent) {
    e.preventDefault();
    if (!text.trim() || sending) return;
    sending = true;
    try {
      await backend.say(text);
      atBottom = true;
      text = "";
      error = "";
    } catch (err) {
      error = err instanceof Error ? err.message : String(err);
    } finally {
      sending = false;
    }
  }

  function command(prefix: string) {
    text = prefix;
    input?.focus();
  }
</script>

<section class="pane" aria-labelledby="chat-heading">
  <div class="header"><div class="head-card pair-chat"><h1 id="chat-heading" class="rounded">Chat</h1></div></div>
  <div class="log" role="log" aria-live="polite" bind:this={log} onscroll={onScroll} tabindex="-1">
    {#if chat.length === 0}
      <p class="empty">Messages from the room will show up here.</p>
    {:else}
      <ul>
        {#each chat as message, i (message.id)}
          <!-- polish-room: a new line rises in; only the last twenty of a burst move. -->
          <li class:said={message.kind === "Chat"} in:fly={{ y: 8, duration: i >= chat.length - 20 ? ms(BASE) : 0 }}>
            {#each message.parts as part, n (n)}{#if part.kind === "player"}<b class={colour(part.text)}>{part.text}</b>{:else if part.kind === "item"}<b>{part.text}</b>{:else if part.kind === "location"}<span class="location">{part.text}</span>{:else}{part.text}{/if}{/each}
          </li>
        {/each}
      </ul>
    {/if}
  </div>
  <form class="compose" onsubmit={send}>
    <button type="button" class="chip" onclick={() => command("!hint ")} title="Ask the server for a hint for one of your items">!hint</button>
    <input class="field" bind:this={input} bind:value={text} placeholder="Message the room" aria-label="Message the room"
      aria-describedby={error ? "chat-error" : undefined} />
    <button class="accent-button" type="submit" disabled={!text.trim() || sending}>Send</button>
  </form>
  {#if error}<p id="chat-error" class="error hint" role="alert">{error}</p>{/if}
</section>

<style>
  .pane { flex: 1; min-width: 0; display: flex; flex-direction: column; border-left: 1px solid var(--separator); }
  /* polish-room: the header card, calm lines, and the shared hover and press on the compose row. */
  .header { padding: 14px 14px 4px; }
  .head-card { display: flex; align-items: center; min-height: 58px; }
  h1 { font-size: 17px; }
  .log { flex: 1; min-height: 0; overflow-y: auto; padding: 8px 18px; }
  .log:focus-visible { outline-offset: -2px; }
  .empty { font-size: 13px; color: var(--muted); padding: 24px 0; text-align: center; }
  ul { list-style: none; margin: 0; padding: 0; }
  li { font-size: 13px; line-height: 1.45; padding: 4px 0; overflow-wrap: anywhere; color: var(--muted); }
  li.said { color: var(--text); }
  .location { color: var(--text); }
  .player-0 { color: var(--accent-text); }
  .player-1 { color: var(--pill-hint); }
  .player-2 { color: color-mix(in srgb, var(--accent-text) 45%, var(--text)); }
  .player-3 { color: color-mix(in srgb, var(--pill-hint) 45%, var(--text)); }
  .compose { display: flex; align-items: center; gap: 8px; padding: 12px 18px; border-top: 1px solid var(--separator); }
  .compose .field { flex: 1; }
  .chip { flex: none; font-size: 12px; font-weight: 600; padding: 4px 10px; border-radius: 999px; cursor: pointer;
    color: var(--pill-accent); background: color-mix(in srgb, var(--accent) 16%, transparent); border: 0;
    transition: background-color var(--dur-base) var(--ease-out), transform var(--dur-fast) var(--ease-out); }
  .chip:hover { background: color-mix(in srgb, var(--accent) 26%, transparent); }
  .chip:active { transform: scale(0.95); }
  .error { font-size: 12px; padding: 0 18px 12px; }
</style>
