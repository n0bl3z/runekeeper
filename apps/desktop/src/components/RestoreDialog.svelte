<script lang="ts">
  import { untrack } from 'svelte';
  import { backend } from '../lib/api';
  import type { Id, SaveBackup } from '../lib/api/types';
  import { app } from '../lib/app.svelte';
  import { formatDateTime } from '../lib/format';
  import { t } from '../lib/i18n';
  import { issueText } from '../lib/text';
  import Button from './Button.svelte';
  import Dialog from './Dialog.svelte';
  import Notice from './Notice.svelte';
  import Select from './Select.svelte';

  /** Копию удалённого профиля восстанавливают в другой, остальные — только в свой. */
  let { backup, onclose }: { backup: SaveBackup; onclose: () => void } = $props();
  let target = $state<Id>(untrack(() => (backup.orphaned ? '' : backup.profileId)));
  let working = $state(false);
  const reason = $derived(target ? app.lockReason(target) : null);
  const date = $derived(formatDateTime(backup.createdAt));

  async function restore() {
    working = true;
    const done = await app.act(() => backend.restoreBackup(backup.id, target), t.saves.restored);
    working = false;
    if (!done) return;
    for (const issue of done.value) {
      const text = issueText(issue);
      app.notify(`${text.title(issue.subject)}. ${text.fix}`);
    }
    onclose();
  }
</script>

<Dialog title={t.saves.restoreTitle} {onclose}>
  {#if backup.orphaned}
    <p>{t.saves.restoreLost(date, backup.profileName)}</p>
    <Select
      label={t.saves.restoreInto}
      bind:value={target}
      options={[
        { value: '', label: t.common.choose },
        ...app.profiles.map((p) => ({ value: p.id, label: p.name })),
      ]}
    />
  {:else}
    <p>{t.saves.restoreBody(date, app.nameOf(backup.profileId))}</p>
  {/if}
  {#if reason}<Notice tone="locked">{reason}</Notice>{/if}
  {#snippet footer()}
    <Button onclick={onclose}>{t.common.cancel}</Button>
    <Button
      variant="danger"
      feature="saves"
      disabled={!target || working || !!reason}
      onclick={restore}
    >
      {t.saves.restoreAction}
    </Button>
  {/snippet}
</Dialog>
