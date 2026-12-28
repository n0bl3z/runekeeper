<script lang="ts">
  import type { Issue } from '../lib/api/types';
  import { issueText } from '../lib/text';
  import ModNames from './ModNames.svelte';
  import Notice from './Notice.svelte';

  /** Кто зависит от мода, который выключают или удаляют. */
  let { issues, onleave }: { issues: Issue[]; onleave?: () => void } = $props();
</script>

{#each issues as issue (issue.id)}
  <Notice tone="warning">
    <strong>{issueText(issue).title('')}</strong>
    <ModNames ids={issue.modIds} {onleave} />
    <p>{issueText(issue).fix}</p>
  </Notice>
{/each}
