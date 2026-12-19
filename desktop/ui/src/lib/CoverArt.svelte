<script lang="ts">
  // library-frontend: a box cover when one loads, else a coloured tile with the console and the game's name.
  import type { Cover, CoverSource, Platform } from "./api";
  import { whenVisible } from "./art";
  import Icon from "./Icon.svelte";
  import { platformInfo } from "./platforms";

  // `name` finds the art; `title` (default: the name) is what the placeholder prints.
  let { name, title = name, platform, load, dim = false, shown = $bindable(false), source = $bindable(null) }: {
    name: string; title?: string; platform: Platform; load: (game: string) => Promise<Cover | null>; dim?: boolean; shown?: boolean;
    source?: CoverSource | null;
  } = $props();
  let src = $state<string | null | undefined>(undefined);   // undefined while loading
  const info = $derived(platformInfo(platform));
</script>

<div class="cover" use:whenVisible={() => load(name).then((v) => { src = v?.image ?? null; source = v?.source ?? null; })}>
  {#if typeof src === "string"}
    <img src={src} alt="" decoding="async" class:dim
      onerror={() => { src = null; shown = false; }} onload={() => (shown = true)} />
  {:else}
    <div class="fallback" class:loading={src === undefined} class:dim aria-hidden="true"
      style="background: linear-gradient(160deg, {info.from}, {info.to})">
      <span class="short">{info.short}</span>
      <Icon name={info.icon} size={26} />
      <span class="title">{title}</span>
    </div>
  {/if}
</div>

<style>
  .cover { aspect-ratio: 3 / 4; width: 100%; display: flex; align-items: flex-end; justify-content: center; }
  img { max-width: 100%; max-height: 100%; width: auto; height: auto; border-radius: 4px; box-shadow: var(--shadow-rest); }
  .fallback {
    position: relative; width: 100%; height: 100%; box-sizing: border-box; border-radius: 8px; overflow: hidden;
    color: #fff; padding: 10px; text-align: center;
    display: flex; flex-direction: column; align-items: center; justify-content: space-between;
  }
  .short { font-size: 10px; letter-spacing: 1px; }
  .title {
    font-size: 12px; font-weight: 600; line-height: 1.25; max-width: 100%;
    display: -webkit-box; -webkit-line-clamp: 3; line-clamp: 3; -webkit-box-orient: vertical; overflow: hidden;
  }
  .fallback.loading::after {
    content: ""; position: absolute; inset: 0;
    background-image: linear-gradient(100deg, transparent 30%, rgba(255, 255, 255, 0.22) 50%, transparent 70%);
    background-size: 200% 100%; animation: shimmer 1.4s linear infinite;
  }
  @keyframes shimmer { from { background-position: 150% 0; } to { background-position: -50% 0; } }
  @media (prefers-reduced-motion: reduce) { .fallback.loading::after { animation: none; } }
  .dim { filter: grayscale(0.8); opacity: 0.7; }
</style>
