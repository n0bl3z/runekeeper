import { invoke, type InvokeArgs } from '@tauri-apps/api/core';
import { listen } from '@tauri-apps/api/event';
import { t } from '../i18n';
import { coverOf, templateCover } from './covers';
import {
  BackendError,
  type AppInfo,
  type Backend,
  type Check,
  type Compatibility,
  type Dependency,
  type Feature,
  type Id,
  type Installation,
  type Issue,
  type Mod,
  type ModSource,
  type Profile,
  type Runtime,
  type Settings,
  type Snapshot,
  type TaskProgress,
  type Template,
} from './types';

// Ответы команд, которые отличаются от типов интерфейса. Источник — src-tauri/src/views.rs.
interface RawInfo extends Pick<AppInfo, 'version' | 'platform' | 'recovered' | 'notices'> {
  features: Feature[];
}
type RawInstallation = Omit<Installation, 'gameVersion'> & { exeVersion: string | null };
type RawRuntime = Omit<Runtime, 'version'> & { version: string | null };
type RawProfile = Omit<Profile, 'template' | 'cover' | 'history'> & {
  template: Template | null;
  history: Omit<Snapshot, 'reason'>[];
};
interface RawMod {
  id: Id;
  name: string;
  author: string | null;
  source: ModSource;
  versions: {
    id: Id;
    label: string;
    sourceFile: string | null;
    installedAt: number;
    compatibility: Compatibility;
    dependencies: { name: string; mod_id: Id | null; relation: Dependency['relation'] }[];
  }[];
}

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
  onprogress: (p: TaskProgress) => void,
  run: () => Promise<T>,
): Promise<T> {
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
  const template = raw.template ?? 'empty';
  return {
    ...raw,
    template,
    cover: templateCover[template],
    history: raw.history.map((s) => ({ ...s, reason: null })),
  };
};

function toMod({ versions, ...raw }: RawMod): Mod {
  const [latest] = versions;
  const from = latest.sourceFile ? t.mod.fromArchive(latest.sourceFile) : t.mod.fromFolder;
  return {
    ...raw,
    summary: from,
    description: from,
    version: latest.label,
    versions: versions.map(({ id, label }) => ({ id, label })),
    gameVersion: null,
    compatibility: latest.compatibility,
    categories: [],
    cover: coverOf(raw.id),
    dependencies: latest.dependencies.map(({ name, mod_id, relation }) => ({
      name,
      modId: mod_id,
      relation,
    })),
    sizeBytes: null,
    downloads: null,
    updatedAt: new Date(latest.installedAt * 1000).toISOString(),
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
  async getSettings() {
    const raw = await call<Omit<Settings, 'backupLimit'>>('get_settings');
    // Предел копий начнёт действовать вместе с сохранениями.
    return { ...raw, backupLimit: 10 };
  },
  updateSettings: () => Promise.reject(new BackendError('NOT_AVAILABLE', 'update_settings')),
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
  pickArchive: () => call('pick_archive'),
  inspectArchive: (id, onprogress) =>
    withProgress(id, onprogress, () => call('inspect_archive', { id })),
  previewInstall: (id, layout, modId, profileId) =>
    call('preview_install', { id, layout, modId, profileId }),
  installMod: (id, request, onprogress) =>
    withProgress(id, onprogress, () => call('install_mod', { id, request })),
  cancelTask: (id) => call('cancel_task', { id }),
  discardArchive: (id) => call('discard_archive', { id }),
  analyzeProfile: async (profileId) =>
    (await call<Check[]>('analyze_profile', { profileId })).map((check) =>
      check.id === 'game' && check.value
        ? { ...check, value: t.common.exeVersion(check.value) }
        : check,
    ),
  // Копий и загрузок приложение ещё не создаёт: списки честно пусты.
  listBackups: async () => [],
  listDownloads: async () => [],
  onChanged: (listener) => void listen('installation/changed', listener),
});
