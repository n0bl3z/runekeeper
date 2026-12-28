<script lang="ts">
  import type { Action, Id, Issue } from '../lib/api/types';
  import { app } from '../lib/app.svelte';
  import { t } from '../lib/i18n';
  import { href } from '../lib/router.svelte';
  import Button from './Button.svelte';

  /** Кнопки исправления, которые предложило ядро. Остальное человек делает вне приложения: см. совет. */
  let {
    issue,
    profileId,
    primary = false,
    retry,
    onleave,
  }: {
    issue: Issue;
    profileId: Id;
    primary?: boolean;
    retry?: () => void;
    /** Действие уводит с экрана или открывает другое окно. */
    onleave?: () => void;
  } = $props();

  const links: Partial<Record<Action, string>> = $derived({
    edit_profile: href('profiles', profileId),
    // Для второй основы профиль создают из библиотеки, для проверки сбоя нужен чистый.
    create_separate_profile: href(issue.code === 'OVERHAUL_BASE_CONFLICT' ? 'mods' : 'profiles'),
    refresh_installations: href('settings'),
    reinstall_mod: issue.modIds.length ? href('mods', issue.modIds[0]) : href('mods'),
    install_dependency: href('browse'),
    restore_backup: href('saves'),
    recover_session: href('home'),
    open_proxies: href('settings'),
  });
  const shown = $derived(
    (issue.actions ?? []).filter(
      (a): a is keyof typeof t.errors.actions =>
        a in t.errors.actions && (a !== 'retry' || !!retry),
    ),
  );

  function run(action: Action) {
    if (action === 'retry') return retry?.();
    onleave?.();
    if (action === 'install_engine') app.engineOpen = true;
    if (action === 'view_log') app.logOf = profileId;
  }
</script>

{#each shown as action, i (action)}
  <Button
    small={!primary}
    variant={primary && !i ? 'primary' : 'secondary'}
    href={links[action]}
    feature={action === 'install_engine' ? 'engine' : undefined}
    onclick={() => run(action)}
  >
    {action === 'create_separate_profile' && issue.code !== 'OVERHAUL_BASE_CONFLICT'
      ? t.profiles.create
      : t.errors.actions[action]}
  </Button>
{/each}
