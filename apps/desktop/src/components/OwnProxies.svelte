<script lang="ts">
  import { backend } from '../lib/api';
  import type { OwnProxy, Profile } from '../lib/api/types';
  import { app } from '../lib/app.svelte';
  import { formatSize } from '../lib/format';
  import { t } from '../lib/i18n';
  import { Plus } from '../lib/icons';
  import Badge from './Badge.svelte';
  import Button from './Button.svelte';
  import Confirm from './Confirm.svelte';
  import FileNames from './FileNames.svelte';
  import Loader from './Loader.svelte';
  import Notice from './Notice.svelte';
  import OwnProxyDialog from './OwnProxyDialog.svelte';
  import Toggle from './Toggle.svelte';

  /** Раздел настроек: DLL пользователя и профили, где они включены. */
  let editing = $state.raw<OwnProxy | 'new' | null>(null);
  let removing = $state.raw<OwnProxy | null>(null);
  let choosing = $state.raw<{ item: OwnProxy; rival: OwnProxy; profile: Profile } | null>(null);

  const suitable = $derived(app.profiles.filter((p) => p.separateSave && !p.overhaul));
  const names = (paths: string[]) => ({ paths, total: paths.length });

  function toggle(list: OwnProxy[], item: OwnProxy, profile: Profile, enabled: boolean) {
    const rival = list.find(
      (x) =>
        x.id !== item.id &&
        x.profiles.includes(profile.id) &&
        x.target.toLowerCase() === item.target.toLowerCase(),
    );
    if (enabled && rival) choosing = { item, rival, profile };
    else
      void app.act(
        () => backend.setOwnProxy({ id: item.id, profileId: profile.id, enabled }),
        app.changed(),
      );
  }

  const resolve = ({ id, changes }: OwnProxy, accept: boolean) =>
    app.act(
      () => backend.resolveOwnProxy(id, changes?.digest ?? '', accept),
      accept ? t.ownProxy.accepted : t.ownProxy.restored,
    );
</script>

<p class="small muted">{t.ownProxy.hint}</p>
<Loader load={() => backend.listOwnProxies()} rows={1}>
  {#snippet children(list)}
    {#each list as item (item.id)}
      <article>
        <div class="row wrap">
          <strong class="grow clip" title={item.title}>{item.title}</strong>
          <Badge tone="warning">{t.ownProxy.unverified}</Badge>
          {#if !item.peX64}<Badge tone="warning">{t.ownProxy.notPeBadge}</Badge>{/if}
        </div>
        <p class="small">{t.ownProxy.size(item.target, formatSize(item.sizeBytes))}</p>
        <code class="small muted">{item.folder}</code>
        <FileNames title={t.ownProxy.files} names={names(item.files)} />
        {#if item.changes}
          <Notice tone="blocker">
            <strong>{t.ownProxy.changedTitle}</strong>
            <p>{t.ownProxy.changedBody}</p>
            {#if item.issue}<p>{item.issue.message}. {item.issue.fix}</p>{/if}
            <FileNames title={t.ownProxy.changed} names={names(item.changes.changed)} open />
            <FileNames title={t.ownProxy.missing} names={names(item.changes.missing)} open />
            <FileNames title={t.ownProxy.added} names={names(item.changes.added)} open />
            <div class="row wrap">
              {#if !item.issue}
                <Button small onclick={() => resolve(item, true)}>{t.ownProxy.accept}</Button>
              {/if}
              <Button small onclick={() => resolve(item, false)}>{t.ownProxy.restore}</Button>
            </div>
          </Notice>
        {/if}
        <h3>{t.ownProxy.profiles}</h3>
        {#each suitable as profile (profile.id)}
          <div class="row">
            <span class="grow clip" title={profile.name} aria-hidden="true">{profile.name}</span>
            <Toggle
              kind="switch"
              checked={item.profiles.includes(profile.id)}
              label={t.ownProxy.enable(item.title, profile.name)}
              disabled={!!app.sessionOf(profile.id)}
              onchange={(on) => toggle(list, item, profile, on)}
            />
          </div>
          {#if app.sessionOf(profile.id)}<p class="small muted">{t.ownProxy.busy}</p>{/if}
        {:else}<p class="small muted">{t.ownProxy.noProfiles}</p>{/each}
        <div class="row wrap">
          <Button small disabled={!!item.changes} onclick={() => (editing = item)}>
            {t.ownProxy.edit}
          </Button>
          <Button small variant="danger" onclick={() => (removing = item)}>
            {t.ownProxy.remove}
          </Button>
        </div>
      </article>
    {:else}<p class="muted">{t.ownProxy.empty}</p>{/each}
    {#if list.length}<p class="small muted">{t.ownProxy.risk}</p>{/if}
  {/snippet}
</Loader>
<div>
  <Button small icon={Plus} feature="ownProxy" onclick={() => (editing = 'new')}>
    {t.ownProxy.add}
  </Button>
</div>

{#if editing}
  <OwnProxyDialog item={editing === 'new' ? null : editing} onclose={() => (editing = null)} />
{/if}
{#if removing}
  {const { id, title } = $derived(removing)}
  <Confirm
    title={t.ownProxy.removeTitle(title)}
    body={t.ownProxy.removeBody}
    action={t.common.delete}
    onconfirm={() => void app.act(() => backend.removeOwnProxy(id), app.changed())}
    onclose={() => (removing = null)}
  />
{/if}
{#if choosing}
  {const { item, rival, profile } = $derived(choosing)}
  <Confirm
    title={t.ownProxy.chooseTitle(item.target)}
    body={t.ownProxy.chooseBody(rival.title, item.title, profile.name)}
    action={t.ownProxy.choose(item.title)}
    onconfirm={() =>
      void app.act(
        () =>
          backend.setOwnProxy({
            id: item.id,
            profileId: profile.id,
            enabled: true,
            replace: true,
          }),
        app.changed(),
      )}
    onclose={() => (choosing = null)}
  />
{/if}

<style>
  article {
    display: grid;
    gap: var(--s2);
    padding: 12px 14px;
    border: 1px solid var(--line);
    border-radius: var(--r-control);
    background: #12171a;
  }
  h3 {
    color: var(--text-2);
    font-size: var(--fs-small);
    font-weight: 500;
  }
  code {
    overflow-wrap: anywhere;
  }
</style>
