<script lang="ts">
  // Stand-ins for the SF Symbols the Swift views use. Decorative: the text beside each says what it means.
  let { name, size = 14 }: { name: string; size?: number } = $props();
  const paths: Record<string, string> = {
    chevronLeft: "M10 3 5 8l5 5",
    chevronRight: "M6 3l5 5-5 5",
    chevronDown: "M3 6l5 5 5-5",
    arrowDown: "M8 2v11M3.5 8.5 8 13l4.5-4.5",
    check: "M3.5 8.5 6.5 11.5 12.5 4.5",
    exclamation: "M8 3v6.5M8 12.5v.5",
    search: "M7 2.5a4.5 4.5 0 1 1 0 9 4.5 4.5 0 0 1 0-9zM10.5 10.5 14 14",
    info: "M8 1.5a6.5 6.5 0 1 1 0 13 6.5 6.5 0 0 1 0-13zM8 7v4.5M8 4.7v.3",
    gamepad: "M4.5 5h7a3 3 0 0 1 3 3v1.5a2 2 0 0 1-3.6 1.2L10 9.5H6l-.9 1.2A2 2 0 0 1 1.5 9.5V8a3 3 0 0 1 3-3ZM5 6.5v2M4 7.5h2M10.5 7h.01M12 8.5h.01",
    monitor: "M2 3h12v8H2zM6 14h4M8 11v3",
    pencil: "M10.5 2.5l3 3L6 13H3v-3z",
  };
  const filled: Record<string, string> = {
    people: "M5.5 7.5a2.5 2.5 0 1 0 0-5 2.5 2.5 0 0 0 0 5zm5.5 0a2.2 2.2 0 1 0 0-4.4 2.2 2.2 0 0 0 0 4.4zM1 13c0-2.5 2-4 4.5-4S10 10.5 10 13v.5H1zm10.5.5V13c0-1.4-.5-2.6-1.4-3.4.3-.1.6-.1.9-.1 2.2 0 4 1.3 4 3.5v.5z",
    doc: "M4 1h5l4 4v9a1 1 0 0 1-1 1H4a1 1 0 0 1-1-1V2a1 1 0 0 1 1-1zm4.5 1v3.5H12M5.5 8.5h5v1h-5zm0 2.5h5v1h-5z",
    house: "M8 1.5 1 7.5l.8.9L3 7.4V14h3.5v-4h3v4H13V7.4l1.2 1 .8-.9z",
    xmarkCircle: "M8 1a7 7 0 1 1 0 14A7 7 0 0 1 8 1zM5.5 4.8 4.8 5.5 7.3 8l-2.5 2.5.7.7L8 8.7l2.5 2.5.7-.7L8.7 8l2.5-2.5-.7-.7L8 7.3z",
    seal: "M8 .8l1.7 1.3 2.1-.2.6 2 1.8 1.1-.7 2 .7 2-1.8 1.1-.6 2-2.1-.2L8 15.2l-1.7-1.3-2.1.2-.6-2-1.8-1.1.7-2-.7-2 1.8-1.1.6-2 2.1.2zM5 8.2l2.2 2.2L11.3 6l-.8-.7-3.3 3.6-1.5-1.5z",
    // flows:
    play: "M4.5 2.2v11.6c0 .5.5.8 1 .5l9-5.8c.4-.3.4-.8 0-1.1l-9-5.8c-.5-.3-1 0-1 .6z",
    envelope: "M1.5 3h13c.6 0 1 .4 1 1v8c0 .6-.4 1-1 1h-13c-.6 0-1-.4-1-1V4c0-.6.4-1 1-1zm.4 1.3L8 8.6l6.1-4.3H1.9zM1.8 5.6V11.7h12.4V5.6L8 10z",
    // library:
    books: "M2 2h3v12H2zM6 2h3v12H6zM10.2 2.6l2.9-.8 3 11.6-2.9.8z",
    // overlay: a dot with signal arcs, for streaming.
    // polish-room: the sidebar's chips for Items, Hints and Twitch.
    star: "M8 1.2l2 4.3 4.7.5-3.5 3.2 1 4.6L8 11.5l-4.2 2.3 1-4.6L1.3 6l4.7-.5z",
    question: "M8 1a7 7 0 1 1 0 14A7 7 0 0 1 8 1zm-.1 9.6a.95.95 0 1 0 0 1.9.95.95 0 0 0 0-1.9zM8 3.6c-1.5 0-2.6.9-2.7 2.3h1.5c.1-.6.5-1 1.2-1 .7 0 1.1.4 1.1 1 0 .5-.3.8-.9 1.2-.7.4-1 .9-1 1.7v.3h1.5v-.2c0-.5.2-.7.8-1.1.7-.4 1.2-1 1.2-1.9 0-1.4-1.1-2.3-2.7-2.3z",
    bars: "M2 9h3v5H2zM6.5 5h3v9h-3zM11 2h3v12h-3z",
    broadcast: "M8 6.3a1.7 1.7 0 1 1 0 3.4 1.7 1.7 0 0 1 0-3.4zM4.5 4.2l.9.9a4 4 0 0 0 0 5.8l-.9.9a5.3 5.3 0 0 1 0-7.6zm7 0a5.3 5.3 0 0 1 0 7.6l-.9-.9a4 4 0 0 0 0-5.8zM2.4 2.1l.9.9a7 7 0 0 0 0 10l-.9.9a8.3 8.3 0 0 1 0-11.8zm11.2 0a8.3 8.3 0 0 1 0 11.8l-.9-.9a7 7 0 0 0 0-10z",
  };
</script>

{#if name in filled}
  <svg width={size} height={size} viewBox="0 0 16 16" aria-hidden="true" fill="currentColor" fill-rule="evenodd">
    <path d={filled[name]} />
  </svg>
{:else}
  <svg width={size} height={size} viewBox="0 0 16 16" aria-hidden="true" fill="none" stroke="currentColor"
    stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round">
    <path d={paths[name]} />
  </svg>
{/if}
