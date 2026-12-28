<script lang="ts">
  import { backend } from '../lib/api';
  import { app } from '../lib/app.svelte';
  import { t } from '../lib/i18n';
  import Button from './Button.svelte';
  let { onchoose, profileId }: { onchoose?: (id: string) => void; profileId?: string } = $props();
  let busy = $state(false);
  async function configure() {
    busy = true;
    try {
      const result = await app.act(() => backend.configureWine());
      const runtimeId = result?.value;
      if (!runtimeId) return;
      if (profileId)
        await app.act(() => backend.updateProfile(profileId, { runtimeId }), app.changed());
      else if (onchoose) onchoose(runtimeId);
      else app.notify(t.welcome.wineSaved);
    } finally {
      busy = false;
    }
  }
</script>

{#if app.info?.platform === 'Linux' && app.can('wine')}
  <div class="stack">
    <p class="small">{t.welcome.wineWarning}</p>
    <p class="small muted">{t.welcome.wineHint}</p>
    <div>
      <Button small disabled={busy} onclick={configure}>
        {profileId ? t.welcome.useWine : t.welcome.wine}
      </Button>
    </div>
  </div>
{/if}
