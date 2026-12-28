<script lang="ts">
  import type { Account } from '../lib/api/types';
  import { formatDateTime } from '../lib/format';
  import { t } from '../lib/i18n';
  import Select from './Select.svelte';

  /** Выбор всегда явный, даже если аккаунт один. Номера SteamID на экран не попадают. */
  let {
    accounts,
    value,
    onchange,
  }: { accounts: Account[]; value: string | null; onchange: (id: string | null) => void } =
    $props();
</script>

<Select
  label={t.launch.account}
  value={value ?? ''}
  options={[
    { value: '', label: t.common.choose },
    ...accounts.map((a, i) => ({
      value: a.id,
      label: t.launch.accountOption(i + 1, a.modifiedAt && formatDateTime(a.modifiedAt)),
    })),
  ]}
  onchange={(id) => onchange(id || null)}
/>
{#if !value}<p class="small muted">{t.launch.accountHint}</p>{/if}
