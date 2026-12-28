/** Контракт UI ↔ ядро. В приложении его реализует tauri.ts, в браузере и тестах — mock.ts. */

export type Id = string;
export type Cover =
  'radiance' | 'pilgrims' | 'citadel' | 'moonlit' | 'ashen' | 'ember' | 'vigil' | 'wanderer';

/** Функции, которые интерфейс уже показывает, а ядро ещё не умеет. */
export type Feature =
  | 'install'
  | 'launch'
  | 'saves'
  | 'filePicker'
  | 'engine'
  | 'logs'
  | 'rollback'
  | 'safeMode'
  | 'report'
  | 'nexus'
  | 'github'
  | 'downloads'
  | 'packs'
  | 'compare'
  | 'modConfig'
  | 'english'
  | 'folderImport'
  | 'moveLibrary'
  | 'removeMod';

export interface AppInfo {
  demo: boolean;
  version: string;
  platform: string;
  capabilities: Record<Feature, boolean>;
  /** Сколько прерванных импортов убрано при старте. */
  recovered: number;
  notices: Issue[];
}

export type SupportStatus =
  'detected' | 'configured' | 'supported' | 'experimental' | 'unsupported' | 'missing';

export interface Installation {
  id: Id;
  name: string;
  source: 'steam' | 'manual';
  path: string;
  gameVersion: string | null;
  status: SupportStatus;
}

export interface Runtime {
  id: Id;
  kind: 'windows_native' | 'steam_proton' | 'wine_custom' | 'external_supported';
  name: string;
  version: string;
  /** Папка prefix, если она выбрана. */
  prefix?: string | null;
  status: SupportStatus;
}

export type ModSource = 'nexus' | 'github' | 'local';
export type Compatibility = 'compatible' | 'partial' | 'unknown' | 'incompatible';
export type Category = 'gameplay' | 'graphics' | 'interface' | 'balance' | 'content' | 'tools';

export interface Dependency {
  name: string;
  modId: Id | null;
  relation: 'required' | 'optional' | 'incompatible';
}

export interface ModVersion {
  id: Id;
  label: string;
}

export interface Mod {
  id: Id;
  name: string;
  summary: string;
  description: string;
  author: string | null;
  source: ModSource;
  /** Самая новая из versions. */
  version: string;
  /** От новых к старым. */
  versions: ModVersion[];
  gameVersion: string | null;
  compatibility: Compatibility;
  categories: Category[];
  cover: Cover;
  dependencies: Dependency[];
  /** Размер в каталоге. У установленных модов его даёт listModFiles. */
  sizeBytes: number | null;
  downloads: number | null;
  updatedAt: string;
  installed: boolean;
}

export interface ProfileMod {
  modId: Id;
  versionId: Id;
  enabled: boolean;
}

export interface Snapshot {
  id: Id;
  createdAt: string;
  /** Ядро причину пока не хранит. */
  reason: null | 'created' | 'mods-changed' | 'order-changed' | 'settings-changed';
  modCount: number;
}

export type Template = 'empty' | 'vanilla' | 'performance' | 'coop' | 'overhaul';

export interface Profile {
  id: Id;
  name: string;
  template: Template;
  cover: Cover;
  installationId: Id;
  runtimeId: Id;
  engineVersion: string | null;
  separateSave: boolean;
  /** Порядок массива — порядок загрузки. */
  mods: ProfileMod[];
  updatedAt: string;
  history: Snapshot[];
}

export type NewProfile = Pick<
  Profile,
  'name' | 'template' | 'installationId' | 'runtimeId' | 'separateSave'
>;
export type ProfilePatch = Partial<
  Pick<Profile, 'name' | 'installationId' | 'runtimeId' | 'separateSave'>
>;

export type Severity = 'ok' | 'info' | 'warning' | 'blocker';
export type CheckId =
  'game' | 'engine' | 'runtime' | 'dependencies' | 'conflicts' | 'saves' | 'folder';

export interface Issue {
  id: Id;
  /** Коды ядра. Для известных текст даёт словарь, для остальных — message и fix. */
  code: string;
  severity: Exclude<Severity, 'ok'>;
  modIds: Id[];
  /** Файл или имя зависимости, о которых идёт речь. */
  subject: string;
  fileCount?: number;
  message?: string;
  fix?: string;
}

export interface Check {
  id: CheckId;
  severity: Severity;
  value: string | null;
  issues: Issue[];
}

export interface PlanItem {
  source: string;
  role: 'package' | 'native' | 'proxy' | 'config' | 'readme' | 'unknown';
  target: string | null;
}

export interface InstallPlan {
  /** Не больше 500 строк, всего их total. */
  items: PlanItem[];
  total: number;
  warnings: Issue[];
  collisions: Issue[];
}

/** Папки архива: '' — корень, null — такой части нет. Имена полей — как в ядре. */
export interface LayoutChoice {
  package_root: string | null;
  native_root: string | null;
}

export interface Archive {
  id: Id;
  suggestedName: string;
  sizeBytes: number;
  packageRoots: string[];
  nativeRoots: string[];
  /** null — папки выбирает пользователь. */
  recommended: LayoutChoice | null;
  installed: { modId: Id; version: string }[];
}

export interface TaskProgress {
  stage: 'hashing' | 'extracting';
  done: number;
  total: number;
}

export interface InstallRequest {
  layout: LayoutChoice;
  /** Мод, которому добавляется версия. null — новый мод. */
  modId: Id | null;
  name: string;
  version: string;
}

export interface Imported {
  modId: Id;
  versionId: Id;
  alreadyInstalled: boolean;
}

export interface ModFiles {
  /** Не больше 500 путей, всего их total. */
  paths: string[];
  total: number;
  sizeBytes: number;
}

export interface SaveBackup {
  id: Id;
  profileId: Id;
  createdAt: string;
  sizeBytes: number;
  pinned: boolean;
  label: string | null;
  verified: boolean;
}

export interface Download {
  id: Id;
  modId: Id;
  status: 'active' | 'queued' | 'paused' | 'done' | 'failed';
  receivedBytes: number;
  totalBytes: number;
  error: 'NETWORK_TIMEOUT' | null;
}

export interface Settings {
  libraryPath: string;
  engineVersion: string | null;
  backupLimit: number;
}

/** Структурированная ошибка: текст для человека подбирает errorText() по коду. */
export class BackendError extends Error {
  constructor(
    readonly code: string,
    readonly details: string,
    readonly title?: string,
    readonly fix?: string,
  ) {
    super(details);
  }
}

export interface Backend {
  getAppInfo(): Promise<AppInfo>;
  getSettings(): Promise<Settings>;
  updateSettings(patch: Partial<Settings>): Promise<void>;
  listInstallations(): Promise<Installation[]>;
  discoverInstallations(): Promise<{ installations: Installation[]; issues: Issue[] }>;
  /** Папку выбирают в системном диалоге. null — пользователь передумал. */
  addManualInstallation(): Promise<Installation | null>;
  listRuntimes(): Promise<Runtime[]>;
  validateRuntime(
    installationId: Id,
    runtimeId: Id,
  ): Promise<{ status: SupportStatus; issues: Issue[] }>;
  listProfiles(): Promise<{ profiles: Profile[]; activeId: Id | null }>;
  createProfile(input: NewProfile): Promise<Id>;
  cloneProfile(id: Id, name: string): Promise<Id>;
  updateProfile(id: Id, patch: ProfilePatch): Promise<void>;
  removeProfile(id: Id): Promise<void>;
  setActiveProfile(id: Id): Promise<void>;
  setModEnabled(profileId: Id, modId: Id, enabled: boolean): Promise<void>;
  setLoadOrder(profileId: Id, modIds: Id[]): Promise<void>;
  /** Добавляет мод последним или меняет его версию на месте. */
  setProfileMod(profileId: Id, modId: Id, versionId: Id): Promise<void>;
  removeProfileMod(profileId: Id, modId: Id): Promise<void>;
  listMods(): Promise<Mod[]>;
  listModFiles(versionId: Id): Promise<ModFiles>;
  /** Предпросмотр мода из каталога. Локальные архивы — previewInstall. */
  previewCatalogMod(modId: Id, profileId: Id): Promise<InstallPlan>;
  /** Номер выбранного архива; путь остаётся в ядре. null — пользователь передумал. */
  pickArchive(): Promise<Id | null>;
  inspectArchive(id: Id, onprogress: (p: TaskProgress) => void): Promise<Archive>;
  previewInstall(
    id: Id,
    layout: LayoutChoice,
    modId: Id | null,
    profileId: Id | null,
  ): Promise<InstallPlan>;
  installMod(
    id: Id,
    request: InstallRequest,
    onprogress: (p: TaskProgress) => void,
  ): Promise<Imported>;
  /** Прерывает проверку или установку: её вызов завершится ошибкой CANCELLED. */
  cancelTask(id: Id): Promise<void>;
  discardArchive(id: Id): Promise<void>;
  analyzeProfile(profileId: Id): Promise<Check[]>;
  listBackups(): Promise<SaveBackup[]>;
  listDownloads(): Promise<Download[]>;
  /** Данные изменились не по команде окна, например закончился поиск игры. */
  onChanged(listener: () => void): void;
}
