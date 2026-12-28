<script lang="ts">
  import { backend } from '../lib/api';
  import type { Profile } from '../lib/api/types';
  import { app } from '../lib/app.svelte';
  import { t } from '../lib/i18n';
  import { Play, Wrench } from '../lib/icons';
  import { href } from '../lib/router.svelte';
  import { issueText } from '../lib/text';
  import Button from './Button.svelte';
  import Dialog from './Dialog.svelte';
  import Loader from './Loader.svelte';
  import Notice from './Notice.svelte';
  import Toggle from './Toggle.svelte';

  let { profile, onclose }: { profile: Profile; onclose: () => void } = $props();
  let accepted = $state(false);
  let blocked = $state(true);
  let warned = $state(false);

  async function load() {
    const issues = (await backend.analyzeProfile(profile.id)).flatMap((c) => c.issues);
    blocked = issues.some((i) => i.severity === 'blocker');
    warned = issues.some((i) => i.severity === 'warning');
    return issues;
  }
</script>

<Dialog title="{t.launch.title}: {profile.name}" {onclose}>
  <Loader {load} rows={2}>
    {#snippet children(issues)}
      {#each issues as issue (issue.id)}
        <Notice tone={issue.severity}>{issueText(issue).title(issue.subject)}</Notice>
      {/each}
      {#if !blocked}
        <p class="muted">{t.launch.intro}</p>
        <ol>
          {#each t.launch.steps as step (step)}<li>{step}</li>{/each}
        </ol>
        {#if warned}
          <div class="row">
            <Toggle checked={accepted} label={t.launch.accept} onchange={(on) => (accepted = on)} />
            <span aria-hidden="true">{t.launch.accept}</span>
          </div>
        {/if}
      {/if}
    {/snippet}
  </Loader>
  {#if !app.can('launch')}<Notice tone="locked">{t.launch.locked}</Notice>{/if}
  {#snippet footer()}
    <Button onclick={onclose}>{t.common.close}</Button>
    {#if blocked}
      <Button variant="primary" icon={Wrench} href={href('doctor', profile.id)} onclick={onclose}>
        {t.home.fix}
      </Button>
    {:else}
      <Button
        variant="primary"
        icon={Play}
        feature="launch"
        disabled={app.can('launch') && warned && !accepted}
      >
        {t.launch.run}
      </Button>
    {/if}
  {/snippet}
</Dialog>

<style>
  ol {
    display: grid;
    gap: var(--s2);
    padding-left: 1.4em;
    list-style: decimal;
  }
  li::marker {
    color: var(--gold);
  }
</style>
