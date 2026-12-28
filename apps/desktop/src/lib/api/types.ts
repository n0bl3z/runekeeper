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
  /** Сессии, которые завершило восстановление при старте. */
  finished: Session[];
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
  actions?: Action[];
}

/** Что предложить пользователю: список — `Action` в er-launch. */
export type Action =
  | 'retry'
  | 'edit_profile'
  | 'refresh_installations'
  | 'install_engine'
  | 'reinstall_mod'
  | 'select_account'
  | 'confirm_first_copy'
  | 'restore_backup'
  | 'free_space'
  | 'close_game'
  | 'recover_session'
  | 'clean_game_folder';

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
  stage: 'hashing' | 'downloading' | 'extracting';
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
  /** Имя на момент копирования: профиль могли удалить. */
  profileName: string;
  orphaned: boolean;
  /** Копия обычного сохранения, а не сохранения с модами. */
  vanilla: boolean;
  createdAt: string;
  sizeBytes: number;
  pinned: boolean;
  label: string | null;
}

/** Копии сверх предела. */
export interface Retention {
  ids: Id[];
  sizeBytes: number;
}

/** Папка сохранений одного аккаунта. id обезличен, на экран он не выводится. */
export interface Account {
  id: string;
  modifiedAt: string | null;
  hasOwnSave: boolean;
  hasVanillaSave: boolean;
}

export interface Accounts {
  accounts: Account[];
  /** Выбор при прошлом запуске профиля. */
  lastUsed: string | null;
}

export interface Engine {
  /** Номер задачи для cancelTask. */
  id: Id;
  version: string;
  supported: boolean;
  installed: boolean;
  url: string;
  sizeBytes: number;
  sha256: string;
  folder: string;
}

export interface LaunchRequest {
  profileId: Id;
  accountRef: string | null;
  confirmFirstCopy: boolean;
}

export interface LaunchPlan {
  mode: 'vanilla' | 'modded' | 'seamless_coop';
  program: string;
  argv: string[];
  saveName: string;
  backsUpSave: boolean;
  copiesVanillaSave: boolean;
}

export interface Preflight {
  checks: Issue[];
  /** null — запускать нельзя. */
  plan: LaunchPlan | null;
}

export type SessionStatus =
  | 'preflight'
  | 'plan_ready'
  | 'preparing'
  | 'starting'
  | 'running'
  | 'cleaning'
  | 'completed'
  | 'recovery_required'
  | 'failed';

export interface Session {
  id: Id;
  profileId: Id;
  installationId: Id;
  status: SessionStatus;
  errorCode: string | null;
  /** Сессия не завершена, и за ней никто не следит. */
  needsRecovery: boolean;
}

export interface SessionLog {
  session: Session;
  /** Последние строки: состояние сессии или вывод ME3. Всего их total. */
  lines: {
    time: number | null;
    status: SessionStatus | null;
    code: string | null;
    text: string | null;
  }[];
  total: number;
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
  updateSettings(patch: Pick<Settings, 'backupLimit'>): Promise<void>;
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
  getEngine(): Promise<Engine>;
  /** Скачивает и ставит закреплённую ME3. Прерывает cancelTask(engine.id). */
  installEngine(id: Id, onprogress: (p: TaskProgress) => void): Promise<void>;
  preflight(request: LaunchRequest): Promise<Preflight>;
  /** Возвращается сразу после старта, дальше состояние приходит в onSession. */
  startSession(request: LaunchRequest): Promise<Session>;
  /** Незавершённые сессии. */
  listSessions(): Promise<Session[]>;
  recoverSession(): Promise<{ finished: Session[]; issues: Issue[] }>;
  /** Закрывает сессию без копии сохранения. Только после подтверждения. */
  dismissSession(id: Id): Promise<void>;
  getSessionLog(profileId: Id): Promise<SessionLog | null>;
  listAccounts(profileId: Id): Promise<Accounts>;
  listBackups(): Promise<SaveBackup[]>;
  createBackup(profileId: Id, accountId: string): Promise<Id>;
  /** Сверяет копию с записанным SHA-256. */
  verifyBackup(id: Id): Promise<void>;
  pinBackup(id: Id, pinned: boolean, label: string | null): Promise<void>;
  restoreBackup(id: Id, profileId: Id): Promise<Issue[]>;
  planRetention(): Promise<Retention>;
  /** Удаляет показанные копии, закреплённые пропускает. Возвращает число удалённых. */
  removeBackups(ids: Id[]): Promise<number>;
  listDownloads(): Promise<Download[]>;
  /** Данные изменились не по команде окна, например закончился поиск игры. */
  onChanged(listener: () => void): void;
  onSession(listener: (session: Session) => void): void;
}
