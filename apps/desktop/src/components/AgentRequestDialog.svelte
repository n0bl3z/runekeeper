<script lang="ts">
  import type { AgentRequest } from '../lib/api/types';
  import { app } from '../lib/app.svelte';
  import { t } from '../lib/i18n';
  import Button from './Button.svelte';
  import Dialog from './Dialog.svelte';
  import Notice from './Notice.svelte';

  /** ИИ-агент просит согласия. Закрытие окна — отказ: случайное нажатие ничего не разрешит. */
  let { request }: { request: AgentRequest } = $props();
  const answer = (approved: boolean) => void app.answerAgent(request.id, approved);
</script>

<Dialog title={t.agent.requestTitle} onclose={() => answer(false)}>
  <strong>{request.title}</strong>
  <ul>
    {#each request.details as line, i (i)}<li>{line}</li>{/each}
  </ul>
  <Notice tone="warning">{t.agent.requestHint}</Notice>
  {#snippet footer()}
    <Button onclick={() => answer(false)}>{t.agent.deny}</Button>
    <Button variant="danger" onclick={() => answer(true)}>{t.agent.allow}</Button>
  {/snippet}
</Dialog>

<style>
  ul {
    display: grid;
    gap: var(--s2);
    margin: 0;
    padding-left: 20px;
  }
  li,
  strong {
    overflow-wrap: anywhere;
  }
</style>
