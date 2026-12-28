import { invoke, type InvokeArgs } from '@tauri-apps/api/core';
import { listen } from '@tauri-apps/api/event';
import { t } from '../i18n';
import { coverOf, templateCover } from './covers';
import {
  BackendError,
  type Accounts,
  type AddonTarget,
  type AppInfo,
  type Backend,
  type Check,
  type Compatibility,
  type ContentKind,
  type Dependency,
  type Feature,
  type Id,
  type ImportedMods,
  type Installation,
  type Issue,
  type Leftover,
  type Mod,
  type ModSource,
  type OnProgress,
  type Profile,
  type Runtime,
  type SaveBackup,
  type Session,
  type Settings,
  type Snapshot,
  type TaskProgress,
  type Template,
} from './types';

// Ответы команд, которые отличаются от типов интерфейса. Источник — src-tauri/src/views.rs.
interface RawInfo extends Pick<
  AppInfo,
  'version' | 'platform' | 'recovered' | 'notices' | 'finished'
> {
  features: Feature[];
}
type RawInstallation = Omit<Installation, 'gameVersion'> & { exeVersion: string | null };
type RawRuntime = Omit<Runtime, 'version'> & { version: string | null };
type RawProfile = Omit<Profile, 'template' | 'cover' | 'history'> & {
  template: Template | null;
  history: (Omit<Snapshot, 'reason' | 'current'> & { current?: boolean })[];
};
interface RawDependency extends Pick<Dependency, 'name' | 'relation' | 'evidence'> {
  mod_id: Id | null;
  version_label: string | null;
  version_range?: string;
}
interface RawMod {
  id: Id;
  name: string;
  author: string | null;
  source: ModSource;
  kind: ContentKind;
  versions: {
    id: Id;
    label: string;
    sourceFile: string | null;
    installedAt: number;
    compatibility: Compatibility;
    managed: boolean;
    folder: boolean;
    addonTarget: AddonTarget | null;
    dependencies: RawDependency[];
  }[];
}

const toIso = (seconds: number) => new Date(seconds * 1000).toISOString();

/** Ошибка ядра — объект с кодом, сбой самого вызова — строка. */
function toError(e: unknown): BackendError {
  if (typeof e !== 'object' || e === null || !('code' in e))
    return new BackendError('UNKNOWN', String(e));
  const { code, detail, message, fix } = e as Record<string, string>;
  return new BackendError(code, detail, message, fix);
}

const call = <T>(command: string, args?: InvokeArgs) =>
  invoke<T>(command, args).catch((e: unknown) => {
    throw toError(e);
  });

async function withProgress<T>(
  id: Id,
  onprogress: OnProgress | undefined,
  run: () => Promise<T>,
): Promise<T> {
  if (!onprogress) return run();
  const stop = await listen<TaskProgress & { id: Id }>('task/progress', ({ payload }) => {
    if (payload.id === id) onprogress(payload);
  });
  try {
    return await run();
  } finally {
    stop();
  }
}

const toInstallation = ({ exeVersion, ...raw }: RawInstallation): Installation => ({
  ...raw,
  name: `${raw.name} (${t.common.foundBy[raw.source]})`,
  gameVersion: exeVersion && t.common.exeVersion(exeVersion),
});

const toProfile = (raw: RawProfile): Profile => {
  const template = raw.template ?? (raw.overhaul ? 'overhaul' : 'empty');
  return {
    ...raw,
    template,
    cover: templateCover[template],
    history: raw.history.map((s) => ({ ...s, reason: null, current: s.current ?? false })),
  };
};

const toDependency = ({ mod_id, version_label, version_range, ...raw }: RawDependency) => ({
  name: raw.name,
  relation: raw.relation,
  evidence: raw.evidence,
  modId: mod_id,
  versions: [version_label, version_range].filter(Boolean).join(', ') || null,
});

function toMod({ versions, ...raw }: RawMod): Mod {
  const [latest] = versions;
  const from = !latest.sourceFile
    ? t.mod.fromFolder
    : latest.folder
      ? t.mod.fromFolderNamed(latest.sourceFile)
      : t.mod.fromArchive(latest.sourceFile);
  return {
    ...raw,
    summary: from,
    description: from,
    version: latest.label,
    versions: versions.map((v) => ({
      id: v.id,
      label: v.label,
      installedAt: toIso(v.installedAt),
      managed: v.managed,
      folder: v.folder,
      addonTarget: v.addonTarget,
      dependencies: v.dependencies.map(toDependency),
    })),
    gameVersion: null,
    compatibility: latest.compatibility,
    categories: [],
    cover: coverOf(raw.id),
    dependencies: latest.dependencies.map(toDependency),
    sizeBytes: null,
    downloads: null,
    updatedAt: toIso(latest.installedAt),
    installed: true,
  };
}

/** Команды `src-tauri/src/commands.rs`. */
export const createTauriBackend = (): Backend => ({
  async getAppInfo() {
    const { features, ...info } = await call<RawInfo>('get_app_info');
    const capabilities = Object.fromEntries(
      Object.keys(t.locked).map((f) => [f, features.includes(f as Feature)]),
    ) as AppInfo['capabilities'];
    return { ...info, demo: false, capabilities };
  },
  getSettings: () => call<Settings>('get_settings'),
  updateSettings: (patch) => call('update_settings', { patch }),
  listInstallations: async () =>
    (await call<RawInstallation[]>('list_installations')).map(toInstallation),
  async discoverInstallations() {
    const found = await call<{ installations: RawInstallation[]; issues: Issue[] }>(
      'discover_installations',
    );
    return { ...found, installations: found.installations.map(toInstallation) };
  },
  async addManualInstallation() {
    const found = await call<RawInstallation | null>('add_manual_installation');
    return found && toInstallation(found);
  },
  protonSpace: (runtimeId) => call('proton_space', { runtimeId }),
  configureProton: (runtimeId, copy) => call('configure_proton', { runtimeId, copy }),
  configureWine: () => call('configure_wine'),
  listRuntimes: async () =>
    (await call<RawRuntime[]>('list_runtimes')).map((r) => ({ ...r, version: r.version ?? '' })),
  validateRuntime: (installationId, runtimeId) =>
    call('validate_runtime', { installationId, runtimeId }),
  async listProfiles() {
    const list = await call<{ profiles: RawProfile[]; activeId: Id | null }>('list_profiles');
    return { ...list, profiles: list.profiles.map(toProfile) };
  },
  createProfile: (input) => call('create_profile', { input }),
  cloneProfile: (id, name) => call('clone_profile', { id, name }),
  updateProfile: (id, patch) => call('update_profile', { id, patch }),
  removeProfile: (id) => call('remove_profile', { id }),
  setActiveProfile: (id) => call('set_active_profile', { id }),
  setModEnabled: (profileId, modId, enabled) =>
    call('set_mod_enabled', { profileId, modId, enabled }),
  setLoadOrder: (profileId, modIds) => call('set_load_order', { profileId, modIds }),
  setProfileMod: (profileId, modId, versionId) =>
    call('set_profile_mod', { profileId, modId, versionId }),
  removeProfileMod: (profileId, modId) => call('remove_profile_mod', { profileId, modId }),
  listMods: async () => (await call<RawMod[]>('list_mods')).map(toMod),
  listModFiles: (versionId) => call('list_mod_files', { versionId }),
  // Каталогов пока нет, поэтому и открыть предпросмотр неоткуда.
  previewCatalogMod: () => Promise.reject(new BackendError('NOT_AVAILABLE', 'catalog')),
  pickArchive: (folder) => call('pick_archive', { folder }),
  inspectArchive: (id, onprogress) =>
    withProgress(id, onprogress, () => call('inspect_archive', { id })),
  previewInstall: (id, layout, modId, profileId) =>
    call('preview_install', { id, layout, modId, profileId }),
  installMod: (id, request, onprogress) =>
    withProgress(id, onprogress, () => call('install_mod', { id, request })),
  previewMods: (id, mods, profileId) => call('preview_mods', { id, mods, profileId }),
  installMods: (id, request, onprogress) =>
    withProgress(id, onprogress, async () => {
      const done = await call<ImportedMods>('install_mods', { id, request });
      return { ...done, profileError: done.profileError && toError(done.profileError) };
    }),
  cancelTask: (id) => call('cancel_task', { id }),
  discardArchive: (id) => call('discard_archive', { id }),
  analyzeProfile: async (profileId, onprogress) => {
    const run = () => call<Check[]>('analyze_profile', { profileId });
    return (await withProgress(profileId, onprogress, run)).map((check) =>
      check.id === 'game' && check.value
        ? { ...check, value: t.common.exeVersion(check.value) }
        : check,
    );
  },
  planVersionChange: (profileId, change, onprogress) =>
    withProgress(profileId, onprogress, () => call('plan_version_change', { profileId, change })),
  applyVersionChange: (profileId, planId, onprogress) =>
    withProgress(profileId, onprogress, () => call('apply_version_change', { profileId, planId })),
  verifyModVersion: (versionId, onprogress) =>
    withProgress(versionId, onprogress, () => call('verify_mod_version', { versionId })),
  repairModVersion: (versionId, sourceId, managed, onprogress) =>
    withProgress(sourceId, onprogress, () =>
      call('repair_mod_version', { versionId, sourceId, managed }),
    ),
  planVersionRemoval: (versionId, onprogress) =>
    withProgress(versionId, onprogress, () => call('plan_version_removal', { versionId })),
  removeModVersion: (planId, onprogress) =>
    withProgress(planId, onprogress, () => call('remove_mod_version', { planId })),
  planSnapshotRemoval: (profileId, snapshotId) =>
    call('plan_snapshot_removal', { profileId, snapshotId }),
  removeSnapshot: (planId) => call('remove_snapshot', { planId }),
  async listLeftovers() {
    type Raw = Omit<Leftover, 'modified'> & { modified: number | null };
    const list = await call<Raw[]>('list_leftovers');
    return list.map((x) => ({ ...x, modified: x.modified === null ? null : toIso(x.modified) }));
  },
  removeLeftover: (id) => call('remove_leftover', { id }),
  previewReport: (profileId, onprogress) =>
    withProgress(profileId, onprogress, () => call('preview_report', { profileId })),
  saveReport: (id) => call('save_report', { id }),
  getEngine: () => call('get_engine'),
  installEngine: (id, onprogress) => withProgress(id, onprogress, () => call('install_engine')),
  preflight: (request, onprogress) =>
    withProgress(request.profileId, onprogress, () => call('preflight', { request })),
  startSession: (request) => call('start_session', { request }),
  listSessions: () => call('list_sessions'),
  recoverSession: () => call('recover_session'),
  closeSession: (id) => call('close_session', { id }),
  keepSession: (id) => call('keep_session', { id }),
  dismissSession: (id) => call('dismiss_session', { id }),
  leaveSessionFiles: (id, digest) => call('leave_session_files', { id, digest }),
  resetProxySettings: (profileId) => call('reset_proxy_settings', { profileId }),
  getSessionLog: (profileId, summaryOnly) => call('get_session_log', { profileId, summaryOnly }),
  async listAccounts(profileId) {
    type Raw = Omit<Accounts, 'accounts'> & {
      accounts: (Omit<Accounts['accounts'][number], 'modifiedAt'> & {
        modifiedAt: number | null;
      })[];
    };
    const { accounts, lastUsed } = await call<Raw>('list_accounts', { profileId });
    return {
      lastUsed,
      accounts: accounts.map((a) => ({
        ...a,
        modifiedAt: a.modifiedAt === null ? null : toIso(a.modifiedAt),
      })),
    };
  },
  async listBackups() {
    type Raw = Omit<SaveBackup, 'createdAt'> & { createdAt: number };
    const list = await call<Raw[]>('list_backups');
    return list.map((b) => ({ ...b, createdAt: toIso(b.createdAt) }));
  },
  createBackup: (profileId, accountId) => call('create_backup', { profileId, accountId }),
  verifyBackup: (id) => call('verify_backup', { id }),
  pinBackup: (id, pinned, label) => call('pin_backup', { id, pinned, label }),
  restoreBackup: (id, profileId) => call('restore_backup', { id, profileId }),
  planRetention: () => call('plan_retention'),
  removeBackups: (ids) => call('remove_backups', { ids }),
  pickOverhaul: (folder) => call('pick_overhaul', { folder }),
  inspectOverhaul: (id, onprogress) =>
    withProgress(id, onprogress, () => call('inspect_overhaul', { id })),
  listOverhaulFolder: (id, folder) => call('list_overhaul_folder', { id, folder }),
  reviewOverhaul: (id, choice) => call('review_overhaul', { id, choice }),
  planOverhaul: (id, request) => call('plan_overhaul', { id, request }),
  confirmOverhaul: (id, request) => call('confirm_overhaul', { id, request }),
  discardOverhaul: (id) => call('discard_overhaul', { id }),
  createOverhaulProfile: (input) => call('create_overhaul_profile', { input }),
  getOverhaul: (profileId) => call('get_overhaul', { profileId }),
  configureOverhaul: (profileId, overrides) => call('configure_overhaul', { profileId, overrides }),
  pickRecipe: () => call('pick_recipe'),
  saveRecipe: (id) => call('save_recipe', { id }),
  compareBases: (profileId, versionId) => call('compare_bases', { profileId, versionId }),
  classifyMod: (modId, kind) => call('classify_mod', { modId, kind }),
  setAddonTarget: (versionId, target) => call('set_addon_target', { versionId, target }),
  resolveDependencies: (profileId) => call('resolve_dependencies', { profileId }),
  disableImpact: (profileId, modId) => call('disable_impact', { profileId, modId }),
  addDependency: (versionId, item) => call('add_dependency', { versionId, item }),
  removeDependency: (versionId, item) => call('remove_dependency', { versionId, item }),
  listSafeModes: () => call('list_safe_modes'),
  startSafeMode: (profileId) => call('start_safe_mode', { profileId }),
  rateSafeMode: (id, verdict) => call('rate_safe_mode', { id, verdict }),
  setSafeModeGroup: (id, modIds) => call('set_safe_mode_group', { id, modIds }),
  finishSafeMode: (id, leaveSave) => call('finish_safe_mode', { id, leaveSave }),
  listOwnProxies: () => call('list_own_proxies'),
  pickOwnProxy: (kind) => call('pick_own_proxy', { kind }),
  saveOwnProxy: (input) => call('save_own_proxy', { input }),
  resolveOwnProxy: (id, digest, accept) => call('resolve_own_proxy', { id, digest, accept }),
  removeOwnProxy: (id) => call('remove_own_proxy', { id }),
  setOwnProxy: (input) => call('set_own_proxy', { input }),
  getAgentAccess: () => call('get_agent_access'),
  setAgentAccess: (access) => call('set_agent_access', { access }),
  agentState: () => call('agent_state'),
  answerAgent: (id, approved) => call('answer_agent', { id, approved }),
  // Загрузок приложение ещё не ведёт: список честно пуст.
  listDownloads: async () => [],
  onChanged: (listener) => void listen('installation/changed', listener),
  onSession: (listener) =>
    void listen<Session>('session/state', ({ payload }) => listener(payload)),
});
