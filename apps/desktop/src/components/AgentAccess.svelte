<script lang="ts">
  import { backend } from '../lib/api';
  import type { AgentAccess, AgentLevel } from '../lib/api/types';
  import { app } from '../lib/app.svelte';
  import { formatDateTime } from '../lib/format';
  import { t } from '../lib/i18n';
  import Button from './Button.svelte';
  import Loader from './Loader.svelte';
  import Notice from './Notice.svelte';
  import Select from './Select.svelte';
  import Toggle from './Toggle.svelte';

  /** Раздел настроек: доступ ИИ-агента, строки подключения и журнал его действий. */
  const levels: AgentLevel[] = ['read', 'change', 'launch'];
  const save = (access: AgentAccess) =>
    void app.act(() => backend.setAgentAccess(access), app.changed());

  async function copy(command: string) {
    try {
      await navigator.clipboard.writeText(command);
      app.notify(t.agent.copied);
    } catch {
      app.notify(t.agent.copyFailed, 'error');
    }
  }
</script>

<p class="small muted">{t.agent.hint}</p>
<Loader load={() => backend.getAgentAccess()} rows={2}>
  {#snippet children({ access, claude, codex, log })}
    <div class="row">
      <strong class="grow" aria-hidden="true">{t.agent.enable}</strong>
      <Toggle
        kind="switch"
        checked={access.enabled}
        label={t.agent.enable}
        onchange={(enabled) => save({ ...access, enabled })}
      />
    </div>
    {#if access.enabled}
      <Select
        label={t.agent.level}
        value={access.level}
        options={levels.map((value) => ({ value, label: t.agent.levels[value] }))}
        onchange={(level) => save({ ...access, level })}
      />
      <p class="small muted">{t.agent.levelHints[access.level]}</p>
      <div class="row">
        <div class="grow">
          <strong aria-hidden="true">{t.agent.consent}</strong>
          <p class="small muted">{t.agent.consentHint}</p>
        </div>
        <Toggle
          kind="switch"
          checked={access.consent}
          label={t.agent.consent}
          onchange={(consent) => save({ ...access, consent })}
        />
      </div>
      {#if access.consent}<Notice tone="warning">{t.agent.consentRisk}</Notice>{/if}
      <h3>{t.agent.connect}</h3>
      {#each [{ name: 'Claude Code', command: claude }, { name: 'Codex', command: codex }] as x (x.name)}
        <div class="row">
          <div class="grow">
            <strong>{x.name}</strong>
            <code class="small">{x.command}</code>
          </div>
          <Button small label={t.agent.copyFor(x.name)} onclick={() => copy(x.command)}>
            {t.agent.copy}
          </Button>
        </div>
      {/each}
    {/if}
    {#if log.length}
      <details>
        <summary>{t.agent.log}</summary>
        <ul>
          {#each log as entry (entry.id)}
            <li class="small">
              <span class="muted">{formatDateTime(new Date(entry.at * 1000).toISOString())}</span>
              {t.agent.tools[entry.tool] ?? entry.tool}{entry.subject ? `: ${entry.subject}` : ''}
              {#if entry.code}<span class="warning">{t.agent.refused(entry.code)}</span>{/if}
            </li>
          {/each}
        </ul>
      </details>
    {/if}
  {/snippet}
</Loader>

<style>
  h3 {
    color: var(--text-2);
    font-size: var(--fs-small);
    font-weight: 500;
  }
  code {
    display: block;
    overflow-wrap: anywhere;
  }
  summary {
    min-height: 40px;
    cursor: pointer;
    line-height: 40px;
  }
  ul {
    display: grid;
    gap: var(--s2);
    max-height: 280px;
    margin: 0;
    padding: 0;
    overflow-y: auto;
    list-style: none;
  }
  li {
    overflow-wrap: anywhere;
  }
</style>
