<script module lang="ts">
  import type { Backend, ChangedWorld, CommunityView } from "./api";
  import type { Confirm } from "./InstallConfirm.svelte";

  /** changed-world: the confirmation for installing a changed file anyway, with its warning. */
  export function anywayConfirm(c: ChangedWorld, backend: Backend): Confirm<CommunityView> {
    return {
      game: c.game, version: c.version, from: `From ${c.repo} on GitHub.`, replaces: c.installed,
      warning: "Its file was changed after the community list recorded it, and nothing has checked the new one. "
        + "It still comes from the author's GitHub release, but a game file is code that runs on this computer "
        + "with your permissions, so install it only if you trust the author.",
      install: () => backend.communityInstallChanged(c.id, c.version, c.sha256),
    };
  }
</script>

<script lang="ts">
  // changed-world: a listed game whose newest file was changed after it was listed, shared by the Community screen and
  // the Library: what happened, and installing the changed file anyway, which asks first.
  let { changed, disabled = false, onanyway }: { changed: ChangedWorld; disabled?: boolean; onanyway: () => void } = $props();
</script>

<div class="changed" role="status">
  <p>{changed.message}</p>
  <button class="plain link" {disabled} onclick={onanyway}>Install the changed file anyway…</button>
</div>

<style>
  .changed { display: flex; flex-direction: column; align-items: flex-start; gap: 4px; font-size: 12px; color: var(--hint); }
  .link { font-size: 12px; color: var(--accent-text); }
  .link:hover:not(:disabled) { text-decoration: underline; text-underline-offset: 2px; }
  .link:disabled { opacity: 0.45; cursor: default; }
</style>
