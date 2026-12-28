<script lang="ts">
  import { untrack } from 'svelte';
  import { backend } from '../lib/api';
  import type { Id } from '../lib/api/types';
  import { app } from '../lib/app.svelte';
  import { t } from '../lib/i18n';
  import { Save } from '../lib/icons';
  import AccountSelect from './AccountSelect.svelte';
  import Button from './Button.svelte';
  import Dialog from './Dialog.svelte';
  import Loader from './Loader.svelte';
  import Notice from './Notice.svelte';
  import Select from './Select.svelte';

  let { onclose }: { onclose: () => void } = $props();
  let profileId = $state<Id>(untrack(() => app.activeId ?? app.profiles[0].id));
  let account = $state<string | null>(null);
  let working = $state(false);
  const reason = $derived(app.lockReason(profileId));

  async function load() {
    const id = profileId;
    account = null;
    const found = await backend.listAccounts(id);
    if (id === profileId) account = found.lastUsed;
    return found.accounts;
  }

  async function create(accountId: string) {
    working = true;
    const done = await app.act(() => backend.createBackup(profileId, accountId), t.saves.created);
    working = false;
    if (done) onclose();
  }
</script>

<Dialog title={t.saves.createTitle} {onclose}>
  <p class="muted">{t.saves.createHint}</p>
  <Select
    label={t.saves.profile}
    bind:value={profileId}
    options={app.profiles.map((p) => ({ value: p.id, label: p.name }))}
  />
  {#if reason}<Notice tone="locked">{reason}</Notice>{/if}
  {#key profileId}
    <Loader {load} rows={1}>
      {#snippet children(accounts)}
        {#if accounts.length}
          <AccountSelect {accounts} value={account} onchange={(id) => (account = id)} />
        {:else}<Notice>{t.saves.noAccounts}</Notice>{/if}
      {/snippet}
    </Loader>
  {/key}
  {#snippet footer()}
    <Button onclick={onclose}>{t.common.cancel}</Button>
    <Button
      variant="primary"
      icon={Save}
      feature="saves"
      disabled={!account || working || !!reason}
      onclick={() => account && create(account)}
    >
      {t.saves.create}
    </Button>
  {/snippet}
</Dialog>
