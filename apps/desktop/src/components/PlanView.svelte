<script lang="ts">
  import type { Snippet } from 'svelte';
  import type { FileKind, Id, InstallPlan } from '../lib/api/types';
  import { app } from '../lib/app.svelte';
  import { t } from '../lib/i18n';
  import { issueText } from '../lib/text';
  import Badge from './Badge.svelte';
  import Notice from './Notice.svelte';

  /** Состав архива и пересечения с профилем. children — соседний столбец. */
  let { plan, modId, children }: { plan: InstallPlan; modId: Id; children?: Snippet } = $props();
  const groups = $derived(
    (Object.keys(t.install.roles) as FileKind[]).flatMap((role) => {
      const total = plan.counts[role];
      return total ? [{ role, total, items: plan.items.filter((i) => i.role === role) }] : [];
    }),
  );
  /** Большой список сначала показывает только виды файлов. */
  const open = $derived(plan.total <= 20);
  const others = (ids: Id[]) =>
    ids.filter((id) => id !== modId).map((id) => app.mod(id)?.name ?? id);
</script>

{#if groups.length}
  <div class="card">
    {#each groups as group (group.role)}
      <details class="small" {open}>
        <summary><strong>{t.install.roles[group.role]}</strong>: {group.total}</summary>
        <div class="scroll">
          <table>
            <thead class="sr-only">
              <tr>
                <th>{t.install.file}</th>
                <th>{t.install.target}</th>
              </tr>
            </thead>
            <tbody>
              {#each group.items as item (item.source)}
                <tr>
                  <td><code>{item.source}</code></td>
                  <td class="muted">
                    {#if item.target}<code>{item.target}</code>
                    {:else if item.role === 'proxy'}<span class="warning">{t.install.proxy}</span>
                    {:else}{t.install.skipped}{/if}
                  </td>
                </tr>
              {/each}
              {#if group.total > group.items.length}
                <tr>
                  <td colspan="2" class="muted">
                    {t.install.more(group.total - group.items.length)}
                  </td>
                </tr>
              {/if}
            </tbody>
          </table>
        </div>
      </details>
    {/each}
  </div>
{/if}
{#if plan.items.some((i) => i.target && ['native', 'proxy', 'loader'].includes(i.role))}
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
  td {
    width: 50%;
    padding: 9px var(--s3);
    text-align: left;
    vertical-align: top;
    border-top: 1px solid var(--line);
    overflow-wrap: anywhere;
  }
  details + details {
    border-top: 1px solid var(--line);
  }
  summary {
    padding: 10px var(--s3);
    cursor: pointer;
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
