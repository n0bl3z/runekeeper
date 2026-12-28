<script lang="ts">
  import type { Base } from '../lib/api/types';
  import { app } from '../lib/app.svelte';
  import { t } from '../lib/i18n';
  import { Lock } from '../lib/icons';
  import { href } from '../lib/router.svelte';
  import Cover from './Cover.svelte';
  import StrategyBadges from './StrategyBadges.svelte';

  /** «Основа сборки»: точная версия без ручки и флажка, потому что менять её нельзя. */
  let {
    base,
    status = true,
  }: {
    base: Base;
    /** Способ запуска. На экране профиля он уже показан в шапке. */
    status?: boolean;
  } = $props();
  const mod = $derived(app.mod(base.modId));
  const version = $derived(mod?.versions.find((v) => v.id === base.versionId)?.label);
</script>

<section class="row base" aria-label={t.overhaul.base} title={t.overhaul.baseHint}>
  <span class="lock"><Lock size={18} aria-hidden="true" /></span>
  <span class="thumb">
    {#if mod}<Cover cover={mod.cover} thumb />{/if}
  </span>
  <span class="grow">
    <span class="small gold">{t.overhaul.base}</span>
    {#if mod}<a class="clamp" href={href('mods', mod.id)} title={mod.name}>{mod.name}</a>
    {:else}<span class="blocker">{t.overhaul.baseMissing}</span>{/if}
  </span>
  <span class="muted version clip" title={version}>{version ?? t.common.unknown}</span>
  {#if status}<StrategyBadges {base} />{/if}
</section>

<style>
  .base {
    min-height: 66px;
    padding: 8px 14px;
    border: 1px solid var(--gold-line);
    border-radius: var(--r-card);
    background: var(--gold-wash);
  }
  .lock {
    display: grid;
    color: var(--gold);
  }
  .thumb {
    width: 44px;
    height: 44px;
    flex: none;
  }
  a {
    padding-block: 3px;
    font-weight: 600;
  }
  a:hover {
    color: var(--gold-bright);
  }
  .version {
    max-width: 150px;
  }
</style>
