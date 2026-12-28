<script lang="ts">
  import type { Snippet } from 'svelte';
  import type { Id, InstallPlan } from '../lib/api/types';
  import { app } from '../lib/app.svelte';
  import { t } from '../lib/i18n';
  import { issueText } from '../lib/text';
  import Badge from './Badge.svelte';
  import Notice from './Notice.svelte';

  /** Состав архива и пересечения с профилем. children — соседний столбец. */
  let { plan, modId, children }: { plan: InstallPlan; modId: Id; children?: Snippet } = $props();
  const others = (ids: Id[]) =>
    ids.filter((id) => id !== modId).map((id) => app.mod(id)?.name ?? id);
</script>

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
      {#if plan.total > plan.items.length}
        <tr>
          <td colspan="3" class="muted">{t.install.more(plan.total - plan.items.length)}</td>
        </tr>
      {/if}
    </tbody>
  </table>
</div>
{#if plan.items.some((i) => i.role === 'native' || i.role === 'proxy')}
  <Notice tone="warning">{t.install.dll}</Notice>
{/if}
{#each plan.warnings.filter((w) => w.code !== 'NATIVE_DLL') as warning (warning.id)}
  <Notice tone={warning.severity}>
    {issueText(warning).title(warning.subject)}
    <code>{warning.subject}</code>
    {#if (warning.fileCount ?? 0) > 1}{t.install.more(warning.fileCount! - 1)}{/if}
  </Notice>
{/each}
<div class={{ two: !!children }}>
  {@render children?.()}
  <section class="stack">
    <h3>{t.install.collisions}</h3>
    {#each plan.collisions as issue (issue.id)}
      <p>
        <Badge tone={issue.severity}>{t.doctor.severity[issue.severity]}</Badge>
        <code>{issue.subject}</code>
        <span class="muted small">{others(issue.modIds).join(', ')}</span>
      </p>
    {:else}<p class="muted">{t.install.noCollisions}</p>{/each}
  </section>
</div>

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
