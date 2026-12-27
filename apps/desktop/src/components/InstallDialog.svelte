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
  import Select from './Select.svelte';

  let { mod, onclose }: { mod: Mod; onclose: () => void } = $props();
  let profileId = $state(untrack(() => app.activeId ?? ''));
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
      <Loader load={() => backend.previewInstall(mod.id, profileId)} rows={2}>
        {#snippet children(plan)}
          <div class="card scroll">
            <table class="small">
              <thead>
                <tr>
                  <th>{t.install.file}</th>
                  <th class="role">{t.install.role}</th>
                  <th>{t.install.target}</th>
                </tr>
              </thead>
              <tbody>
                {#each plan.items as item (item.source)}
                  <tr>
                    <td><code>{item.source}</code></td>
                    <td>{t.install.roles[item.role]}</td>
                    <td class="muted">
                      {#if item.target}<code>{item.target}</code>
                      {:else if item.role === 'proxy'}<span class="warning">{t.install.proxy}</span>
                      {:else}{t.install.skipped}{/if}
                    </td>
                  </tr>
                {/each}
              </tbody>
            </table>
          </div>
          {#if plan.items.some((i) => i.role === 'native' || i.role === 'proxy')}
            <Notice tone="warning">{t.install.dll}</Notice>
          {/if}
          <div class="two">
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
            <section class="stack">
              <h3>{t.install.collisions}</h3>
              {#each plan.collisions as issue (issue.id)}
                <p>
                  <Badge tone={issue.severity}>{t.doctor.severity[issue.severity]}</Badge>
                  <code>{issue.subject}</code>
                  <span class="muted small">
                    {issue.modIds
                      .filter((id) => id !== mod.id)
                      .map((id) => app.mod(id)?.name)
                      .join(', ')}
                  </span>
                </p>
              {:else}<p class="muted">{t.install.noCollisions}</p>{/each}
            </section>
          </div>
        {/snippet}
      </Loader>
    {/key}
  {/if}
  {#if !app.can('install')}
    <Notice tone="locked">
      {t.lockedReason(t.locked.install.title, t.locked.install.stage)}
    </Notice>
  {/if}
  {#snippet footer()}
    <Button onclick={onclose}>{t.common.close}</Button>
    <Button variant="primary" feature="install">{t.install.confirm}</Button>
  {/snippet}
</Dialog>

<style>
  .scroll {
    overflow-x: auto;
  }
  table {
    width: 100%;
    border-spacing: 0;
  }
  th,
  td {
    padding: 9px var(--s3);
    text-align: left;
    vertical-align: top;
  }
  th {
    color: var(--text-2);
    font-weight: 500;
  }
  td {
    border-top: 1px solid var(--line);
  }
  .role {
    width: 130px;
  }
  .two {
    display: grid;
    grid-template-columns: 1fr 1fr;
    gap: var(--s5);
  }
  .two .stack {
    gap: var(--s2);
  }
</style>
