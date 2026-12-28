<script lang="ts">
  import { untrack } from 'svelte';
  import { backend } from '../lib/api';
  import type { Mod } from '../lib/api/types';
  import { app } from '../lib/app.svelte';
  import { t } from '../lib/i18n';
  import Badge from './Badge.svelte';
  import Button from './Button.svelte';
  import Dialog from './Dialog.svelte';
  import Loader from './Loader.svelte';
  import Notice from './Notice.svelte';
  import PlanView from './PlanView.svelte';
  import Select from './Select.svelte';

  let { mod, onclose }: { mod: Mod; onclose: () => void } = $props();
  let profileId = $state(untrack(() => app.activeId ?? ''));
  /** Установку из каталога откроет его источник. */
  const feature = $derived(mod.source === 'local' ? 'install' : mod.source);
</script>

<Dialog title={t.install.title(mod.name)} wide {onclose}>
  {#if !profileId}
    <Notice tone="warning">{t.install.noProfile}</Notice>
  {:else}
    <p class="muted">{t.install.intro}</p>
    <Select
      label={t.install.profile}
      bind:value={profileId}
      options={app.profiles.map((p) => ({ value: p.id, label: p.name }))}
    />
    {#key profileId}
      <Loader load={() => backend.previewCatalogMod(mod.id, profileId)} rows={2}>
        {#snippet children(plan)}
          <PlanView {plan} modId={mod.id}>
            <section class="stack">
              <h3>{t.install.dependencies}</h3>
              {#each mod.dependencies as d (d.name)}
                <p class="row wrap">
                  {d.name}<Badge tone={d.relation === 'optional' ? 'info' : 'warning'}>
                    {t.mod.relation[d.relation]}
                  </Badge>
                </p>
              {:else}<p class="muted">{t.install.noDependencies}</p>{/each}
            </section>
          </PlanView>
        {/snippet}
      </Loader>
    {/key}
  {/if}
  {#if !app.can(feature)}
    <Notice tone="locked">
      {t.lockedReason(t.locked[feature].title, t.locked[feature].stage)}
    </Notice>
  {/if}
  {#snippet footer()}
    <Button onclick={onclose}>{t.common.close}</Button>
    <Button variant="primary" {feature}>{t.install.confirm}</Button>
  {/snippet}
</Dialog>
