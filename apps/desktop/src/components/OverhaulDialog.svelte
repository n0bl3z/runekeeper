<script lang="ts">
  import { onDestroy } from 'svelte';
  import { backend } from '../lib/api';
  import type {
    BackendError,
    BuildComponent,
    BuildManifest,
    BuildSetting,
    ComponentRole,
    Id,
    Needs,
    Overrides,
    ReviewChoice,
    SavedRecipe,
    Runtime,
    SettingValue,
    SourceInventory,
    SourceReview,
    TaskProgress,
  } from '../lib/api/types';
  import { app, toBackendError, type PickedRecipe } from '../lib/app.svelte';
  import { formatSize } from '../lib/format';
  import { t } from '../lib/i18n';
  import { ArrowDown, ArrowUp, FileText, Folder, X } from '../lib/icons';
  import { go } from '../lib/router.svelte';
  import { errorText } from '../lib/text';
  import Badge from './Badge.svelte';
  import Button from './Button.svelte';
  import Dialog from './Dialog.svelte';
  import ErrorState from './ErrorState.svelte';
  import ManifestView from './ManifestView.svelte';
  import Notice from './Notice.svelte';
  import RecipeDialog from './RecipeDialog.svelte';
  import Select from './Select.svelte';
  import SourceTree from './SourceTree.svelte';
  import Toggle from './Toggle.svelte';

  /** Мастер большого мода. Источник уже выбран: проверка, состав, требования, предпросмотр. */
  let { id, onclose }: { id: Id; onclose: () => void } = $props();

  const steps = ['source', 'parts', 'needs', 'preview'] as const;
  const NEW = 'new';
  let step = $state<(typeof steps)[number]>('source');
  let source = $state.raw<SourceInventory | null>(null);
  let review = $state.raw<SourceReview | null>(null);
  let manifest = $state.raw<BuildManifest | null>(null);
  let progress = $state.raw<TaskProgress | null>(null);
  let busy = $state<keyof typeof t.overhaul.busy | null>(null);
  /** Источник не открылся: дальше идти не с чем. */
  let broken = $state.raw<BackendError | null>(null);
  let error = $state.raw<BackendError | null>(null);

  let from = $state(NEW);
  let modName = $state('');
  let version = $state('');
  let variant = $state('');
  let parts = $state<BuildComponent[]>([]);
  let needs = $state.raw<Needs | null>(null);
  let profileName = $state('');
  let installationId = $state(app.active?.installationId ?? app.installations[0]?.id ?? '');
  let runtimeId = $state(app.active?.runtimeId ?? app.runtimes[0]?.id ?? '');
  let overrides = $state.raw<Overrides>({});
  /** План построен по текущим настройкам. */
  let fresh = $state(false);
  let accepted = $state(false);
  let saveRecipe = $state(true);

  const recipe = $derived(source?.recipes.find((r) => r.id === from) ?? null);
  const known = $derived(app.mods.find((m) => m.id === from) ?? null);
  const variants = $derived(source?.variants.filter((v) => v.usable) ?? []);
  const exact = $derived(review?.lookup === 'exact');
  const author = $derived(review?.method === 'me3' || review?.method === 'me2');
  const marked = $derived(new Set(parts.map((p) => p.path)));
  const named = $derived(!!recipe || (!!version.trim() && (!!known || !!modName.trim())));
  const ready = $derived(named && (variants.length < 2 || !!variant));
  const title = $derived(recipe?.name ?? known?.name ?? modName.trim());
  const nameProblem = $derived(
    !profileName.trim()
      ? t.profiles.nameRequired
      : app.nameTaken(profileName)
        ? t.profiles.nameTaken
        : null,
  );
  const choice = $derived<ReviewChoice>({
    recipe: recipe?.id ?? null,
    modId: known?.id ?? null,
    version: version.trim(),
    variant: variant || null,
  });
  let reviewed = '';
  /** Чужой рецепт, открытый из мастера. */
  let foreign = $state.raw<PickedRecipe | null>(null);

  /** Сохранённый рецепт этого источника сразу становится выбором: распаковывать заново не нужно. */
  function useRecipe(saved: SavedRecipe) {
    if (!source || foreign?.found?.hash !== source.hash) return;
    source = { ...source, recipes: [saved, ...source.recipes.filter((r) => r.id !== saved.id)] };
    from = saved.id;
    reviewed = '';
  }

  async function inspect() {
    broken = error = null;
    progress = null;
    source = null;
    review = null;
    step = 'source';
    reviewed = '';
    try {
      const found = await backend.inspectOverhaul(id, (p) => (progress = p));
      if (!modName) modName = found.suggestedName;
      from = found.recipes[0]?.id ?? NEW;
      const usable = found.variants.filter((v) => v.usable);
      variant = usable.length === 1 ? usable[0].path : '';
      source = found;
    } catch (e) {
      broken = toBackendError(e);
    }
  }
  void inspect();
  onDestroy(() => void backend.discardOverhaul(id).catch(() => {}));

  /** Выполняет вызов ядра. Потерянный снимок источника начинает проверку заново. */
  async function run<T>(kind: typeof busy, call: () => Promise<T>): Promise<T | null> {
    busy = kind;
    error = null;
    try {
      return await call();
    } catch (e) {
      const found = toBackendError(e);
      if (found.code === 'OVERHAUL_NOT_INSPECTED') broken = found;
      else error = found;
      return null;
    } finally {
      busy = null;
    }
  }

  async function openParts() {
    const key = JSON.stringify(choice);
    if (reviewed !== key) {
      const found = await run('review', () => backend.reviewOverhaul(id, choice));
      if (!found) return;
      review = found;
      parts = found.components;
      needs = found.needs;
      overrides = {};
      reviewed = key;
      if (!profileName) profileName = app.freeName(title);
    }
    step = 'parts';
  }

  async function plan() {
    if (!needs) return;
    fresh = false;
    const request = {
      components: parts.map(({ path, role, required }) => ({ path, role, required })),
      needs,
      overrides,
      installationId,
      runtimeId,
    };
    const found = await run('plan', () => backend.planOverhaul(id, request));
    if (!found) return;
    manifest = found;
    fresh = true;
    step = 'preview';
  }

  async function set(row: BuildSetting, value: SettingValue | undefined) {
    const file = { ...overrides[row.file] };
    if (value === undefined) delete file[row.key];
    else file[row.key] = value;
    overrides = { ...overrides, [row.file]: file };
    await plan();
  }

  async function create() {
    const name = profileName.trim();
    const request = { modName: title || name, profileName: name, saveRecipe };
    const made = await run('install', () => backend.confirmOverhaul(id, request));
    if (!made) {
      // Ядро отдало план установке. Снова построить его можно только из источника.
      fresh = false;
      return;
    }
    await app.act(
      async () => {},
      (made.reused ? t.overhaul.createdReused : t.overhaul.created)(name),
    );
    if (made.notices.length) app.notify(t.overhaul.recipeFailed, 'error');
    onclose();
    go('profiles', made.profileId);
  }

  function next() {
    if (step === 'source') void openParts();
    else if (step === 'parts') step = 'needs';
    else if (step === 'needs') void plan();
    else void create();
  }
  function back() {
    error = null;
    step = steps[steps.indexOf(step) - 1];
  }
  const open = $derived(
    step === 'source'
      ? ready
      : step === 'parts'
        ? parts.length > 0
        : step === 'needs'
          ? !nameProblem && !!installationId && !!runtimeId
          : fresh && accepted,
  );

  function add(path: string, role: ComponentRole) {
    // Обязательный состав задал автор, добавить к нему можно только необязательное.
    const required = !author && role !== 'config' && role !== 'unknown';
    parts = [...parts, { path, role, required, evidence: '', locked: false }];
  }
  function move(i: number, by: number) {
    const list = [...parts];
    [list[i], list[i + by]] = [list[i + by], list[i]];
    parts = list;
  }
  const split = (text: string) =>
    text
      .split(',')
      .map((x) => x.trim())
      .filter(Boolean);
  const lists = ['gamePatches', 'gameVersions', 'dlc', 'me3Versions'] as const;
  const kinds: Runtime['kind'][] = ['steam_proton', 'wine_custom', 'windows_native'];
  const formId = $props.id();
</script>

{#snippet waiting(text: string)}
  <div class="stack" role="status">
    <p>{text}</p>
    <progress
      max={progress && !busy ? progress.total || 1 : undefined}
      value={progress && !busy ? progress.done : undefined}
      aria-label={text}
    ></progress>
    {#if progress && !busy}
      <p class="small muted">
        {t.import.progress(formatSize(progress.done), formatSize(progress.total))}
      </p>
    {/if}
  </div>
{/snippet}

{#snippet pickUnpacked()}
  <Button
    variant="primary"
    icon={Folder}
    onclick={() => {
      onclose();
      void app.pickOverhaul(true);
    }}
  >
    {t.errors.pickUnpacked}
  </Button>
{/snippet}

<Dialog
  title={t.overhaul.title}
  wide
  onclose={() => {
    // Во время установки результат нужно дождаться.
    if (busy !== 'install') onclose();
  }}
>
  {#if broken}
    {const unpack = $derived(t.errors.unpack.includes(broken.code))}
    <ErrorState error={broken} retry={inspect} action={unpack ? pickUnpacked : undefined} />
  {:else if !source}
    {@render waiting(t.overhaul.stages[progress?.stage ?? 'hashing'])}
  {:else}
    <p class="gold small" aria-live="polite">
      {t.overhaul.step(steps.indexOf(step) + 1, t.overhaul.steps[step])}
    </p>
    {#if error}
      <Notice tone="blocker">
        <strong>{errorText(error).title}</strong>
        <p>{errorText(error).body}</p>
        <code class="small">{error.details}</code>
      </Notice>
    {/if}
    {#if busy === 'install' || busy === 'review'}
      {@render waiting(t.overhaul.busy[busy])}
    {:else if step === 'source'}
      <dl class="facts small">
        <div>
          <dt>{t.overhaul.size}</dt>
          <dd>{formatSize(source.sizeBytes)}</dd>
        </div>
        <div>
          <dt>{t.overhaul.count}</dt>
          <dd>{source.fileCount}</dd>
        </div>
        <div>
          <dt>{t.overhaul.free}</dt>
          <dd>{formatSize(source.freeBytes)}</dd>
        </div>
        <div class="hash">
          <dt>{t.overhaul.hash}</dt>
          <dd><code>{source.hash}</code></dd>
        </div>
      </dl>
      {#each source.installed as item (item.modId + item.version)}
        <Notice>
          {t.overhaul.installed(app.mod(item.modId)?.name ?? t.common.unknown, item.version)}
        </Notice>
      {/each}
      <div class="two">
        <Select
          label={t.overhaul.from}
          bind:value={from}
          options={[
            ...source.recipes.map((r) => ({
              value: r.id,
              label: t.overhaul.fromRecipe(r.name ?? t.overhaul.unnamed, r.version),
            })),
            { value: NEW, label: t.overhaul.fromNew },
            ...app.mods
              .filter((m) => m.versions.some((v) => v.managed))
              .map((m) => ({ value: m.id, label: t.overhaul.fromMod(m.name) })),
          ]}
        />
        {#if variants.length > 1}
          <Select
            label={t.overhaul.variant}
            bind:value={variant}
            options={[
              { value: '', label: t.overhaul.variantNone },
              ...variants.map((v) => ({
                value: v.path,
                label: `${v.path} (${t.overhaul.methods[v.method]})`,
              })),
            ]}
          />
        {/if}
        {#if !recipe}
          {#if !known}
            <label>
              <span class="small muted">{t.overhaul.name}</span>
              <input
                class="input"
                bind:value={modName}
                maxlength="120"
                aria-invalid={!modName.trim()}
              />
            </label>
          {/if}
          <label>
            <span class="small muted">{t.overhaul.version}</span>
            <input
              class="input"
              bind:value={version}
              maxlength="60"
              aria-invalid={!version.trim()}
              aria-describedby="{formId}-version"
            />
          </label>
        {/if}
      </div>
      <p id="{formId}-version" class="small {named ? 'muted' : 'blocker'}">
        {recipe ? t.overhaul.recipeHint : named ? t.overhaul.versionHint : t.overhaul.required}
      </p>
      {#if variants.length > 1}<p class="small muted">{t.overhaul.variantHint}</p>{/if}
      <div>
        <Button
          small
          icon={FileText}
          onclick={() => void app.pickRecipe().then((picked) => (foreign = picked))}
        >
          {t.overhaul.recipe.open}
        </Button>
      </div>
      {#each source.variants.filter((v) => v.blockers.length) as item (item.path)}
        <Notice tone="warning">
          {t.overhaul.variantBroken(item.path)}
          <code class="small">{item.blockers.join('; ')}</code>
        </Notice>
      {/each}
      <Notice tone="locked">
        {t.overhaul.safe}
        {#if source.excluded.length}
          <details class="small">
            <summary>{t.overhaul.excluded(source.excluded.length)}</summary>
            {#each source.excluded as path (path)}<code class="path">{path}</code>{/each}
          </details>
        {/if}
      </Notice>
    {:else if step === 'parts' && review}
      <section class="stack tight">
        <div class="row wrap">
          <h3>{t.overhaul.classification[review.classification]}</h3>
          <Badge>{t.overhaul.basedOn(t.overhaul.methods[review.method])}</Badge>
        </div>
        {#if review.evidence.length}
          <p class="small muted">{t.overhaul.evidence}: {review.evidence.join('; ')}</p>
        {:else}<p class="small muted">{t.overhaul.noEvidence}</p>{/if}
      </section>
      {#if exact}<Notice tone="locked">{t.overhaul.exact}</Notice>
      {:else if review.lookup === 'outdated'}
        <Notice tone="warning">{t.overhaul.outdated}</Notice>
      {/if}
      {#if review.method === 'heuristic'}<Notice>{t.overhaul.manual}</Notice>{/if}
      {#if review.differences.length}
        <Notice tone="warning">
          <strong>{t.overhaul.differences}</strong>
          {#each review.differences as line (line)}<p class="small">{line}</p>{/each}
        </Notice>
      {/if}
      <section class="stack tight">
        <h3>{t.overhaul.parts}</h3>
        <ol class="card">
          {#each parts as part, i (part.path)}
            <li class="row">
              <code class="grow small">{part.path === '.' ? t.overhaul.treeRoot : part.path}</code>
              {#if !part.locked && (part.role === 'package' || part.role === 'optional_addon')}
                <span class="role">
                  <Select
                    bare
                    label="{t.overhaul.role}: {part.path}"
                    bind:value={part.role}
                    options={(['package', 'optional_addon'] as const).map((value) => ({
                      value: value as ComponentRole,
                      label: t.overhaul.roles[value],
                    }))}
                  />
                </span>
              {:else}<Badge>{t.overhaul.roles[part.role]}</Badge>{/if}
              {#if part.locked}
                <span class="small muted need">{t.overhaul.lockedPart}</span>
              {:else}
                <span class="row need small">
                  {#if author && part.role !== 'config' && part.role !== 'unknown'}
                    {t.overhaul.optional}
                  {:else}
                    <Toggle
                      checked={part.required}
                      label={t.overhaul.mandatoryOf(part.path)}
                      onchange={(on) => (part.required = on)}
                    />
                    <span aria-hidden="true">{t.overhaul.mandatory}</span>
                  {/if}
                </span>
                <Button
                  variant="ghost"
                  small
                  icon={ArrowUp}
                  label={t.overhaul.up(part.path)}
                  disabled={!i}
                  onclick={() => move(i, -1)}
                />
                <Button
                  variant="ghost"
                  small
                  icon={ArrowDown}
                  label={t.overhaul.down(part.path)}
                  disabled={i === parts.length - 1}
                  onclick={() => move(i, 1)}
                />
                <Button
                  variant="ghost"
                  small
                  icon={X}
                  label={t.overhaul.removePath(part.path)}
                  onclick={() => (parts = parts.filter((p) => p !== part))}
                />
              {/if}
            </li>
          {:else}<li class="muted small">{t.overhaul.partsEmpty}</li>{/each}
        </ol>
      </section>
      <section class="stack tight">
        <h3>{t.overhaul.tree}</h3>
        <div class="card tree"><SourceTree {id} {marked} readonly={exact} onadd={add} /></div>
      </section>
    {:else if step === 'needs' && needs}
      {const current = $derived(needs)}
      <section class="stack tight">
        <h3>{t.overhaul.profile}</h3>
        <div class="two">
          <label class="full">
            <span class="small muted">{t.overhaul.profileName}</span>
            <input
              class="input"
              bind:value={profileName}
              maxlength="80"
              aria-invalid={!!nameProblem}
              aria-describedby="{formId}-name"
            />
            <span id="{formId}-name" class="small blocker" role="alert">{nameProblem ?? ''}</span>
          </label>
          <Select
            label={t.profiles.installation}
            bind:value={installationId}
            options={app.installations.map((i) => ({ value: i.id, label: i.name }))}
          />
          <Select
            label={t.profiles.runtime}
            bind:value={runtimeId}
            options={app.runtimes.map((r) => ({
              value: r.id,
              label: `${r.name} ${r.version}`.trim(),
            }))}
          />
        </div>
      </section>
      <section class="stack tight">
        <h3>{t.overhaul.needsList}</h3>
        <p class="small muted">
          {exact ? t.overhaul.exact : `${t.overhaul.needsIntro} ${t.overhaul.needsHint}`}
        </p>
        <fieldset class="two" disabled={exact}>
          {#each lists as field (field)}
            <label>
              <span class="small muted">{t.overhaul.needs[field]}</span>
              <input
                class="input"
                value={current[field].join(', ')}
                maxlength="200"
                onchange={(e) => (needs = { ...current, [field]: split(e.currentTarget.value) })}
              />
            </label>
          {/each}
          <Select
            label={t.overhaul.needs.savePolicy}
            value={current.savePolicy}
            options={(Object.keys(t.overhaul.savePolicies) as Needs['savePolicy'][]).map(
              (value) => ({ value, label: t.overhaul.savePolicies[value] }),
            )}
            onchange={(savePolicy) => (needs = { ...current, savePolicy })}
          />
          <label>
            <span class="small muted">{t.overhaul.needs.sourceUrl}</span>
            <input
              class="input"
              type="url"
              placeholder="https://"
              value={current.sourceUrl ?? ''}
              onchange={(e) => (needs = { ...current, sourceUrl: e.currentTarget.value || null })}
            />
          </label>
          <label class="full">
            <span class="small muted">{t.overhaul.needs.unsupportedStep}</span>
            <input
              class="input"
              value={current.unsupportedStep ?? ''}
              maxlength="300"
              aria-describedby="{formId}-step"
              onchange={(e) =>
                (needs = { ...current, unsupportedStep: e.currentTarget.value || null })}
            />
            <span id="{formId}-step" class="small muted">{t.overhaul.stepHint}</span>
          </label>
          <div class="full" role="group" aria-label={t.overhaul.needs.runtimes}>
            <span class="small muted">{t.overhaul.needs.runtimes}</span>
            <div class="row wrap">
              {#each kinds as kind (kind)}
                <span class="row check">
                  <Toggle
                    checked={current.runtimes.includes(kind)}
                    label={t.overhaul.runtimes[kind]}
                    onchange={(on) =>
                      (needs = {
                        ...current,
                        runtimes: on
                          ? [...current.runtimes, kind]
                          : current.runtimes.filter((r) => r !== kind),
                      })}
                  />
                  <span aria-hidden="true">{t.overhaul.runtimes[kind]}</span>
                </span>
              {/each}
            </div>
          </div>
        </fieldset>
      </section>
    {:else if manifest}
      <ManifestView {manifest} onset={set} />
      {#if error && Object.keys(overrides).length}
        <div>
          <Button
            onclick={() => {
              overrides = {};
              void plan();
            }}
          >
            {t.overhaul.resetAll}
          </Button>
        </div>
      {/if}
      <div class="stack tight">
        <div class="row">
          <Toggle checked={accepted} label={t.overhaul.accept} onchange={(on) => (accepted = on)} />
          <span aria-hidden="true">{t.overhaul.accept}</span>
        </div>
        {#if !exact}
          <div class="row">
            <Toggle
              checked={saveRecipe}
              label={t.overhaul.saveRecipe}
              onchange={(on) => (saveRecipe = on)}
            />
            <span aria-hidden="true">{t.overhaul.saveRecipe}</span>
          </div>
        {/if}
      </div>
    {/if}
  {/if}
  {#snippet footer()}
    <Button onclick={onclose} disabled={busy === 'install'}>{t.common.cancel}</Button>
    {#if source && !broken}
      {#if step !== 'source'}
        <Button onclick={back} disabled={!!busy}>{t.common.back}</Button>
      {/if}
      <Button variant="primary" disabled={!open || !!busy} onclick={next}>
        {busy === 'plan'
          ? t.overhaul.busy.plan
          : step === 'preview'
            ? t.overhaul.create
            : t.common.next}
      </Button>
    {/if}
  {/snippet}
</Dialog>
{#if foreign}
  <RecipeDialog
    picked={foreign}
    source={source?.hash}
    onsaved={useRecipe}
    onclose={() => (foreign = null)}
  />
{/if}

<style>
  .two {
    display: grid;
    grid-template-columns: minmax(0, 1fr) minmax(0, 1fr);
    gap: var(--s3) var(--s4);
  }
  .full {
    grid-column: 1 / -1;
  }
  label {
    display: grid;
    gap: var(--s1);
    align-content: start;
  }
  fieldset {
    margin: 0;
    padding: 0;
    border: 0;
  }
  fieldset:disabled {
    opacity: 0.65;
  }
  .tight {
    gap: var(--s2);
  }
  .facts {
    display: flex;
    flex-wrap: wrap;
    gap: var(--s2) var(--s5);
  }
  .facts dt {
    color: var(--text-2);
  }
  .facts dd {
    margin: 0;
  }
  .hash {
    flex-basis: 100%;
  }
  progress {
    width: 100%;
    accent-color: var(--gold);
  }
  ol li {
    min-height: 48px;
    padding: 4px var(--s2) 4px var(--s3);
    gap: var(--s2);
  }
  ol li + li {
    border-top: 1px solid var(--line);
  }
  .role {
    width: 164px;
  }
  .need {
    gap: 0;
    width: 146px;
  }
  .check {
    gap: 0;
    margin-right: var(--s4);
  }
  .tree {
    padding: var(--s2) var(--s3);
  }
  .path {
    display: block;
  }
  summary {
    min-height: 32px;
    cursor: pointer;
  }
  [role='alert']:empty {
    display: none;
  }
</style>
