/** Контракт UI ↔ ядро. Сейчас его реализует mock.ts, позже — команды Tauri с теми же именами (SPEC, раздел 13). */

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
  | 'english';

export interface AppInfo {
  demo: boolean;
  version: string;
  platform: string;
  capabilities: Record<Feature, boolean>;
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
  status: SupportStatus;
}

export type ModSource = 'nexus' | 'github' | 'local';
export type Compatibility = 'compatible' | 'partial' | 'unknown';
export type Category = 'gameplay' | 'graphics' | 'interface' | 'balance' | 'content' | 'tools';

export interface Dependency {
  name: string;
  modId: Id | null;
  relation: 'required' | 'optional' | 'incompatible';
}

export interface Mod {
  id: Id;
  name: string;
  summary: string;
  description: string;
  author: string;
  source: ModSource;
  version: string;
  gameVersion: string;
  compatibility: Compatibility;
  categories: Category[];
  cover: Cover;
  dependencies: Dependency[];
  files: string[];
  sizeBytes: number;
  downloads: number | null;
  updatedAt: string;
  installed: boolean;
}

export interface ProfileMod {
  modId: Id;
  enabled: boolean;
}

export interface Snapshot {
  id: Id;
  createdAt: string;
  reason: 'created' | 'mods-changed' | 'order-changed' | 'settings-changed';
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
  engineVersion: string;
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
export type IssueCode =
  'MISSING_DEPENDENCY' | 'FILE_OVERWRITE' | 'MERGE_REQUIRED' | 'SAVE_ISOLATION_UNVERIFIED';

export interface Issue {
  id: Id;
  code: IssueCode;
  severity: Exclude<Severity, 'ok'>;
  modIds: Id[];
  /** Файл или имя зависимости, о которых идёт речь. */
  subject: string;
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
  modId: Id;
  profileId: Id;
  items: PlanItem[];
  collisions: Issue[];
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
  engineVersion: string;
  backupLimit: number;
}

export type ErrorCode = 'STORAGE_UNAVAILABLE' | 'NOT_FOUND' | 'UNKNOWN';

/** Структурированная ошибка: текст для человека подбирает словарь по коду. */
export class BackendError extends Error {
  constructor(
    readonly code: ErrorCode,
    readonly details: string,
  ) {
    super(details);
  }
}

export interface Backend {
  getAppInfo(): Promise<AppInfo>;
  getSettings(): Promise<Settings>;
  updateSettings(patch: Partial<Settings>): Promise<void>;
  listInstallations(): Promise<Installation[]>;
  discoverInstallations(): Promise<Installation[]>;
  listRuntimes(): Promise<Runtime[]>;
  listProfiles(): Promise<{ profiles: Profile[]; activeId: Id | null }>;
  createProfile(input: NewProfile): Promise<Id>;
  cloneProfile(id: Id, name: string): Promise<Id>;
  updateProfile(id: Id, patch: ProfilePatch): Promise<void>;
  removeProfile(id: Id): Promise<void>;
  setActiveProfile(id: Id): Promise<void>;
  setModEnabled(profileId: Id, modId: Id, enabled: boolean): Promise<void>;
  setLoadOrder(profileId: Id, modIds: Id[]): Promise<void>;
  listMods(): Promise<Mod[]>;
  previewInstall(modId: Id, profileId: Id): Promise<InstallPlan>;
  analyzeProfile(profileId: Id): Promise<Check[]>;
  listBackups(): Promise<SaveBackup[]>;
  listDownloads(): Promise<Download[]>;
}
