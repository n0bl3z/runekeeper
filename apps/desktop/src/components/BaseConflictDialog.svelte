<script lang="ts">
  import { backend } from '../lib/api';
  import type { Mod, Profile } from '../lib/api/types';
  import { app } from '../lib/app.svelte';
  import { t } from '../lib/i18n';
  import Badge from './Badge.svelte';
  import Button from './Button.svelte';
  import Dialog from './Dialog.svelte';
  import Loader from './Loader.svelte';

  /** Вторая основа в профиле. Старая остаётся на месте, новой нужен свой профиль. */
  let { profile, mod, onclose }: { profile: Profile; mod: Mod; onclose: () => void } = $props();
  let comparing = $state(false);

  const base = $derived(profile.overhaul && app.mod(profile.overhaul.modId));
  const label = $derived(
    base?.versions.find((v) => v.id === profile.overhaul?.versionId)?.label ?? '',
  );

  function create() {
    app.building = mod;
    onclose();
  }
</script>

<Dialog title={t.overhaul.conflictTitle} {onclose}>
  <p>
    {base
      ? t.overhaul.conflict(profile.name, `${base.name} ${label}`.trim(), mod.name)
      : t.overhaul.conflictPlain(profile.name, mod.name)}
  </p>
  <p class="muted">{t.overhaul.conflictKept(profile.name)}</p>
  {#if comparing}
    <Loader load={() => backend.compareBases(profile.id, mod.versions[0].id)} rows={2}>
      {#snippet children(issues)}
        <ul class="stack">
          {#each issues as issue (issue.id)}
            <li>
              <Badge tone={issue.severity}>{t.doctor.severity[issue.severity]}</Badge>
              <code>{issue.subject}</code>
              {#if (issue.fileCount ?? 0) > 1}
                <span class="small muted">{t.doctor.moreFiles(issue.fileCount!)}</span>
              {/if}
            </li>
          {:else}<li class="muted">{t.overhaul.conflictNone}</li>{/each}
        </ul>
      {/snippet}
    </Loader>
  {/if}
  {#snippet footer()}
    <Button onclick={onclose}>{t.common.cancel}</Button>
    {#if base && !comparing}
      <Button onclick={() => (comparing = true)}>{t.overhaul.conflictShow}</Button>
    {/if}
    <Button variant="primary" onclick={create}>{t.overhaul.conflictCreate}</Button>
  {/snippet}
</Dialog>

<style>
  ul {
    gap: var(--s2);
  }
</style>
