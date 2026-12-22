<script module lang="ts">
  /** A stable hue (0–359) from a game's name: FNV-1a, so a game keeps its colour and neighbours differ. */
  export function coverHue(name: string): number {
    let h = 0x811c9dc5;
    for (let i = 0; i < name.length; i++) h = Math.imul(h ^ name.charCodeAt(i), 0x01000193);
    return (h >>> 0) % 360;
  }

  // OKLCH to linear sRGB, so every hue at one lightness has the same visual weight and the same contrast with white.
  function oklchToLinear(l: number, c: number, hue: number): number[] {
    const a = c * Math.cos((hue * Math.PI) / 180), b = c * Math.sin((hue * Math.PI) / 180);
    const L = (l + 0.3963377774 * a + 0.2158037573 * b) ** 3;
    const M = (l - 0.1055613458 * a - 0.0638541728 * b) ** 3;
    const S = (l - 0.0894841775 * a - 1.291485548 * b) ** 3;
    return [4.0767416621 * L - 3.3077115913 * M + 0.2309699292 * S, -1.2684380046 * L + 2.6097574011 * M - 0.3413193965 * S,
      -0.0041960863 * L - 0.7034186147 * M + 1.707614701 * S];
  }
  const gamma = (v: number) => (v <= 0.0031308 ? 12.92 * v : 1.055 * v ** (1 / 2.4) - 0.055);

  /** The generated cover's field colour as `#rrggbb`: lighter in the light theme, deeper in the dark one. */
  export function coverColour(name: string, dark = false): string {
    const [l, start] = dark ? [0.42, 0.08] : [0.5, 0.1];
    let rgb = oklchToLinear(l, start, coverHue(name));
    // Lower the chroma until the colour fits in sRGB rather than clipping, which would shift the hue and lightness.
    for (let c = start; c > 0 && rgb.some((v) => v < 0 || v > 1); c -= 0.005) rgb = oklchToLinear(l, c, coverHue(name));
    return "#" + rgb.map((v) => Math.round(gamma(Math.min(1, Math.max(0, v))) * 255).toString(16).padStart(2, "0")).join("");
  }
</script>

<script lang="ts">
  // library-frontend: a box cover when one loads, else a generated cover: a colour field from the name, the title
  // set large, and a small tag for what the game is. The generated cover also stands in while the real one loads.
  import type { Cover, CoverSource, Platform } from "./api";
  import { whenVisible } from "./art";
  import { platformInfo } from "./platforms";

  // `name` finds the art; `title` (default: the name) is what the generated cover prints.
  let { name, title = name, platform, load, dim = false, shown = $bindable(false), source = $bindable(null) }: {
    name: string; title?: string; platform: Platform; load: (game: string) => Promise<Cover | null>; dim?: boolean; shown?: boolean;
    source?: CoverSource | null;
  } = $props();
  let src = $state<string | null | undefined>(undefined);   // undefined while loading
  // "other" mixes community games with games of no known console, so it gets no tag rather than a vague one.
  const tag = $derived(platform === "other" ? "" : platformInfo(platform).short);
</script>

<div class="cover" use:whenVisible={() => load(name).then((v) => { src = v?.image ?? null; source = v?.source ?? null; })}>
  {#if typeof src === "string"}
    <img src={src} alt="" decoding="async" class:dim
      onerror={() => { src = null; shown = false; }} onload={() => (shown = true)} />
  {:else}
    <div class="fallback" class:dim aria-hidden="true"
      style="--field: {coverColour(name)}; --field-dark: {coverColour(name, true)}">
      <span class="title" class:long={title.length > 24}>{title}</span>
      <span class="foot">
        {#if src === null}<span class="missing">Artwork not available</span>{/if}
        {#if tag}<span class="short">{tag}</span>{/if}
      </span>
    </div>
  {/if}
</div>

<style>
  .cover { aspect-ratio: 3 / 4; width: 100%; container-type: inline-size; display: flex; align-items: flex-end; justify-content: center; }
  img { max-width: 100%; max-height: 100%; width: auto; height: auto; border-radius: 4px; box-shadow: var(--shadow-rest); }
  .fallback {
    width: 100%; height: 100%; box-sizing: border-box; border-radius: 8px; overflow: hidden;
    color: #fff; padding: 10px; padding: 8cqi; text-align: left;
    display: flex; flex-direction: column; align-items: flex-start; justify-content: space-between; gap: 6px;
    /* The one texture: faint diagonal lines over the field, the same for every game. */
    background-color: var(--field); background-image: repeating-linear-gradient(135deg, rgb(255 255 255 / 0.05) 0 1px, transparent 1px 7px);
    box-shadow: inset 0 0 0 1px rgb(0 0 0 / 0.08);
  }
  :global(:root[data-appearance="dark"]) .fallback { background-color: var(--field-dark); }
  @media (prefers-color-scheme: dark) { :global(:root:not([data-appearance="light"])) .fallback { background-color: var(--field-dark); } }
  .title {
    font-size: 15px; font-size: 13cqi; font-weight: 800; line-height: 1.1; letter-spacing: -0.01em; max-width: 100%;
    text-wrap: balance; overflow-wrap: anywhere;
    display: -webkit-box; -webkit-line-clamp: 4; line-clamp: 4; -webkit-box-orient: vertical; overflow: hidden;
  }
  .title.long { font-size: 13px; font-size: 10.5cqi; }
  .foot { display: flex; flex-direction: column; align-items: flex-start; gap: 5px; max-width: 100%; flex: none; }
  .missing { font-size: 10px; font-size: max(10px, 7cqi); font-weight: 500; line-height: 1.2; text-wrap: balance; }
  .short {
    font-size: 10px; font-weight: 600; letter-spacing: 0.06em; text-transform: uppercase; line-height: 1;
    padding: 3px 5px; border-radius: 4px; background: rgb(0 0 0 / 0.22);
    white-space: nowrap; max-width: 100%; box-sizing: border-box; overflow: hidden; text-overflow: ellipsis;
  }
  .dim { filter: grayscale(0.8); opacity: 0.7; }
  /* The small print needs 4.5:1, which 0.7 over the light window loses (3.1:1). */
  .fallback.dim { opacity: 0.9; }
</style>
