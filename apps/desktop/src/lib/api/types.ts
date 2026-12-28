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
  | 'wine'
  | 'engine'
  | 'logs'
  | 'rollback'
  | 'snapshotRemoval'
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
  | 'ownProxy'
  | 'moveLibrary';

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
  runner?: string | null;
  plainWine?: boolean;
  prefix?: string | null;
  proton?: { label: string; hasSaves: boolean; preferred: boolean; problem: string | null } | null;
  unavailable?: Record<Id, string>;
  status: SupportStatus;
}

export type ModSource = 'nexus' | 'github' | 'local';
export type Compatibility = 'compatible' | 'partial' | 'unknown' | 'incompatible';
export type Category = 'gameplay' | 'graphics' | 'interface' | 'balance' | 'content' | 'tools';

export type Relation = 'required' | 'optional' | 'incompatible' | 'load_before' | 'load_after';

export interface Dependency {
  name: string;
  modId: Id | null;
  relation: Relation;
  /** Точная метка или диапазон. null — любая версия. */
  versions: string | null;
  /** Кто указал связь. Менять в приложении можно только свои. */
  evidence: 'author' | 'user' | 'recipe' | 'heuristic';
}

/** Связь, которую указывает человек. Различаются отношением и модом. */
export interface DependencyInput {
  relation: Relation;
  /** null — мода нет в библиотеке, известно только название. */
  modId: Id | null;
  name: string;
  versionRange: string | null;
}

/** Предложение: само ничего не выполняется. */
export type DependencyStep =
  | { kind: 'enable'; modId: Id }
  | { kind: 'add'; modId: Id; versionId: Id }
  | { kind: 'switch_version'; modId: Id; from: Id; to: Id }
  | {
      kind: 'install';
      name: string;
      modId: Id | null;
      versionLabel: string | null;
      versionRange: string | null;
    }
  /** Полный порядок после остальных шагов. */
  | { kind: 'reorder'; modIds: Id[] };

/** Списки замечаний — то, что останется после шагов. Пустые не означают совместимость. */
export interface DependencyPlan {
  steps: DependencyStep[];
  missing: Issue[];
  conflicts: Issue[];
  cycles: Issue[];
  unknown: Issue[];
}

/** Назначение мода. Его задаёт человек или мастер, состав файлов ничего не доказывает. */
export type ContentKind =
  | 'ordinary'
  | 'graphics'
  | 'utility'
  | 'overhaul'
  | 'overhaul_addon'
  | 'compatibility_patch'
  | 'unknown';

/** Для какой основы и каких её версий сделано дополнение. */
export interface AddonTarget {
  modId: Id;
  versionIds: Id[];
}

export interface ModVersion {
  id: Id;
  label: string;
  installedAt: string;
  /** Установлена мастером большого мода. */
  managed: boolean;
  /** Обычный мод установлен из папки. */
  folder: boolean;
  addonTarget: AddonTarget | null;
  dependencies: Dependency[];
}

export interface Mod {
  id: Id;
  name: string;
  summary: string;
  description: string;
  author: string | null;
  source: ModSource;
  kind: ContentKind;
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
  /** Совпадает с нынешней сборкой профиля: такой снимок удалить нельзя. */
  current: boolean;
}

export type Template = 'empty' | 'vanilla' | 'performance' | 'coop' | 'overhaul';

export interface Base {
  modId: Id;
  versionId: Id;
  launchStrategy: 'me3_managed' | 'me2_managed_legacy' | 'import_only';
}

export interface Profile {
  id: Id;
  name: string;
  template: Template;
  cover: Cover;
  installationId: Id;
  runtimeId: Id;
  engineVersion: string | null;
  separateSave: boolean;
  /** Основа сборки. В mods и порядок загрузки она не входит. */
  overhaul: Base | null;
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
  'overhaul' | 'game' | 'engine' | 'runtime' | 'dependencies' | 'conflicts' | 'saves' | 'folder';

export interface Issue {
  id: Id;
  /** Коды ядра. Для известных текст даёт словарь, для остальных — message и fix. */
  code: string;
  severity: Exclude<Severity, 'ok'>;
  modIds: Id[];
  /** Файл или имя зависимости, о которых идёт речь. */
  subject: string;
  fileCount?: number;
  /** Первые файлы или подробности. */
  files?: string[];
  message?: string;
  fix?: string;
  actions?: Action[];
}

/** Что предложить пользователю: список — `Action` в er-launch. */
export type Action =
  | 'retry'
  | 'edit_profile'
  | 'create_separate_profile'
  | 'refresh_installations'
  | 'install_engine'
  | 'reinstall_mod'
  | 'select_account'
  | 'confirm_first_copy'
  | 'restore_backup'
  | 'free_space'
  | 'close_game'
  | 'recover_session'
  | 'clean_game_folder'
  | 'view_log'
  | 'install_dependency'
  | 'open_proxies';

export interface Check {
  id: CheckId;
  severity: Severity;
  value: string | null;
  issues: Issue[];
}

/** Что это за файл. Вторая строка — по умолчанию не ставятся. */
export type FileKind =
  | 'package'
  | 'native'
  | 'proxy'
  | 'config'
  | 'readme'
  | 'program'
  | 'idle_dll'
  | 'unknown'
  | OptionalKind;
export type OptionalKind = 'log' | 'backup' | 'dump' | 'system' | 'loader';

export interface FileHint {
  path: string;
  role: FileKind;
}

export interface PlanItem {
  source: string;
  role: FileKind;
  target: string | null;
}

export interface InstallPlan {
  /** Не больше 500 строк каждого вида, всего их counts. */
  items: PlanItem[];
  counts: Partial<Record<FileKind, number>>;
  total: number;
  warnings: Issue[];
  collisions: Issue[];
}

/** Папки архива: '' — корень, null — такой части нет. Имена полей — как в ядре. */
export interface LayoutChoice {
  package_root: string | null;
  native_root: string | null;
  /** Какие файлы из Archive.optional взять. */
  service_files?: string[];
}

/** Папка с несколькими модами: предложение, которое человек правит. */
export interface Split {
  mods: { name: string; loader: boolean; files: FileHint[] }[];
  /** Файлы без понятного хозяина. */
  loose: FileHint[];
}

export interface Archive {
  id: Id;
  suggestedName: string;
  sizeBytes: number;
  format: 'zip' | 'seven_z' | 'folder';
  packageRoots: string[];
  nativeRoots: string[];
  /** null — папки выбирает пользователь. */
  recommended: LayoutChoice | null;
  installed: { modId: Id; version: string }[];
  /** Журналы, копии, дампы и другие загрузчики: по умолчанию не ставятся. */
  optional: FileHint[];
  split: Split | null;
}

export interface TaskProgress {
  stage: 'hashing' | 'downloading' | 'extracting' | 'verifying';
  done: number;
  total: number;
}

export type OnProgress = (p: TaskProgress) => void;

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

export interface SplitMod {
  name: string;
  files: string[];
}

export interface InstallModsRequest {
  mods: SplitMod[];
  version: string;
  profileId: Id | null;
}

export interface ImportedMods {
  mods: Imported[];
  /** Моды в библиотеке, но профиль не изменился. */
  profileError: BackendError | null;
}

export interface ModFiles {
  /** Не больше 500 путей, всего их total. */
  paths: string[];
  total: number;
  sizeBytes: number;
}

/** Первые имена файлов, всего их total. */
export interface Names {
  total: number;
  paths: string[];
}

/** set — другая версия мода в профиле. rollback — к снимку, modId null — вся сборка. */
export type VersionChange =
  | { kind: 'set'; modId: Id; versionId: Id }
  | { kind: 'rollback'; snapshotId: Id; modId: Id | null };

interface ChangeSide {
  label: string;
  enabled: boolean;
  dependencies: string[];
}

/** Разница и последствия. Применяется по id один раз. */
export interface ChangePlan {
  id: Id;
  mods: {
    modId: Id;
    base: boolean;
    /** null — мода не было или его не станет. */
    before: ChangeSide | null;
    after: ChangeSide | null;
    files: Record<'added' | 'removed' | 'changed', Names> | null;
  }[];
  other: {
    what: 'engine' | 'installation' | 'runtime' | 'mode' | 'game';
    before: string | null;
    after: string | null;
  }[];
  orderChanged: boolean;
  settingsChanged: boolean;
  /** Игра изменилась после снимка. Откат её не возвращает. */
  gameChanged: boolean;
  checks: Issue[];
  blocked: boolean;
}

/** Сверка папки версии с тем, что было установлено. */
export interface Integrity {
  intact: boolean;
  missing: Names;
  changed: Names;
  /** Файлы, которых Runekeeper не ставил. */
  extra: Names;
}

export interface RemovalPlan {
  id: Id;
  removable: boolean;
  profiles: Id[];
  snapshots: { id: Id; profileId: Id; createdAt: string }[];
  /** Профили незавершённых сессий. */
  sessions: Id[];
  sizeBytes: number;
  fileCount: number;
  /** null — версию держат ссылки, папку не проверяли. */
  files: Integrity | null;
  /** Кто в библиотеке останется без подходящей версии. */
  impact: Issue[];
}

export interface FreedVersion {
  modId: Id;
  versionId: Id;
  name: string;
  label: string;
  sizeBytes: number;
}

export interface SnapshotRemovalPlan {
  id: Id;
  removable: boolean;
  blocker: Issue | null;
  freedVersions: FreedVersion[];
  freedBytes: number;
}

export interface SnapshotRemoved {
  freedVersions: FreedVersion[];
  freedBytes: number;
  /** Замечание — снимок уже удалён, но старый слот настроек стереть не удалось. */
  stuck: Issue | null;
}

/** Папка, которую не удалось стереть, или отложенная копия. */
export interface Leftover {
  /** null у застрявшей уборки: её повторяет каждый listLeftovers. */
  id: Id | null;
  kind: 'stuck' | 'damaged' | 'config';
  name: string | null;
  version: string | null;
  path: string;
  sizeBytes: number | null;
  modified: string | null;
  issue: Issue | null;
}

/** Мастер большого мода. Источник и план остаются в ядре, окно знает номер источника. */
export type ComponentRole =
  'package' | 'native' | 'config' | 'proxy' | 'optional_addon' | 'tool_metadata' | 'unknown';
export type DiscoveryMethod = 'me3' | 'me2' | 'recipe' | 'heuristic';
export type SettingValue = boolean | number | string;

export interface SourceInventory {
  id: Id;
  suggestedName: string;
  hash: string;
  sizeBytes: number;
  freeBytes: number;
  fileCount: number;
  /** Программы и скрипты: они не устанавливаются. */
  excluded: string[];
  variants: {
    path: string;
    method: DiscoveryMethod;
    components: number;
    blockers: string[];
    usable: boolean;
  }[];
  recipes: {
    id: Id;
    name: string | null;
    version: string;
    recipeVersion: number;
    origin: 'builtin' | 'user';
  }[];
  installed: { modId: Id; version: string }[];
}

export interface SourceEntry {
  path: string;
  sizeBytes: number;
  files: number;
  /** null — файл отдельно не размечается. */
  role: ComponentRole | null;
  excluded: boolean;
}

export interface SourceFolder {
  folders: SourceEntry[];
  files: SourceEntry[];
  total: number;
}

export interface ReviewChoice {
  recipe: Id | null;
  modId: Id | null;
  version: string;
  variant: string | null;
}

export interface BuildComponent {
  path: string;
  role: ComponentRole;
  required: boolean;
  evidence: string;
  /** Состав задан автором или рецептом. */
  locked: boolean;
}

export interface Needs {
  gameVersions: string[];
  gamePatches: string[];
  dlc: string[];
  me3Versions: string[];
  runtimes: Runtime['kind'][];
  unsupportedStep: string | null;
  savePolicy: 'unknown' | 'documented_native' | 'me3_isolated';
  sourceUrl: string | null;
}

/** Что автор сообщает о сейве. Это не доказательство отдельного сохранения. */
export interface SaveHint {
  file_name: string | null;
  extensions: string[];
  evidence: string;
}

export interface SourceReview {
  classification: 'overhaul' | 'probable_overhaul' | 'non_overhaul' | 'unknown';
  confidence: number;
  evidence: string[];
  method: DiscoveryMethod;
  source: string;
  lookup: 'exact' | 'outdated' | 'missing';
  differences: string[];
  components: BuildComponent[];
  needs: Needs;
  saveHint: SaveHint | null;
}

/** Файл → ключ → значение. */
export type Overrides = Record<string, Record<string, SettingValue>>;

export interface BuildRequest {
  components: Pick<BuildComponent, 'path' | 'role' | 'required'>[];
  needs: Needs;
  overrides: Overrides;
  installationId: Id;
  runtimeId: Id;
}

export interface BuildSetting {
  file: string;
  key: string;
  author: SettingValue;
  effective: SettingValue;
  layer: 'author' | 'user' | 'mandatory';
  allowed: SettingValue[] | null;
}

/** Манифест сборки: до установки и в готовом профиле. */
export interface BuildManifest {
  version: string;
  hash: string;
  recipeVersion: number;
  launch: Base['launchStrategy'];
  support: string[];
  issues: Issue[];
  components: BuildComponent[];
  collisions: { path: string; previous: string; winner: string; identical: boolean }[];
  collisionCount: number;
  excluded: string[];
  excludedCount: number;
  settings: BuildSetting[];
  /** Файлы настроек готовой сборки, которые изменили вручную или удалили. */
  drift: string[];
  needs: Needs;
  saveHint: SaveHint | null;
}

export type SavedRecipe = SourceInventory['recipes'][number];

/** Рецепт из чужого файла. Содержимое уже проверено, но слова автора — нет. */
export interface RecipePreview {
  /** Одноразовый номер для saveRecipe. */
  id: Id;
  /** Хеш источника, для которого он написан. */
  hash: string;
  provider: string;
  modId: string;
  /** null — такого мода в библиотеке нет. */
  name: string | null;
  version: string;
  recipeVersion: number;
  components: BuildComponent[];
  needs: Needs;
  /** Обязательное значение или список разрешённых. */
  rules: { file: string; key: string; values: SettingValue[]; mandatory: boolean }[];
  /** Сколько испытаний заявляет автор рецепта. */
  claims: number;
  /** Старшая сохранённая редакция того же релиза. */
  current: number | null;
  saved: boolean;
}

export interface BuildCreated {
  profileId: Id;
  modId: Id;
  versionId: Id;
  reused: boolean;
  recipeSaved: boolean;
  notices: Issue[];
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
  /** Разместить и proxy-DLL модов по их рецептам. */
  modProxies?: boolean;
  /** Хеш показанного плана размещения. */
  proxy?: string;
  /** «Всё равно запустить»: хеш показанного списка чужих DLL. */
  foreignDlls?: string;
  rememberForeignDlls?: boolean;
}

export interface LaunchPlan {
  mode: 'vanilla' | 'modded' | 'seamless_coop';
  program: string;
  argv: string[];
  envOverrides?: Record<string, string>;
  proxy?: {
    root: string;
    confirmation: string;
    files: {
      source: string;
      name: string;
      sha256: string;
      keepExisting: boolean;
      /** Хеш файла мода, вместо которого ставятся настройки с прошлой игры. */
      base?: string | null;
    }[];
  } | null;
  /** Чужие DLL в папке игры: имя и SHA-256. remembered — на этот состав уже согласились. */
  foreignDlls?: { files: [string, string][]; confirmation: string; remembered: boolean } | null;
  saveName: string;
  backsUpSave: boolean;
  copiesVanillaSave: boolean;
  /** Сохранение основного профиля, с копии которого начинается проверка. */
  copiesProfileSave: string | null;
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
  /** Закрытие игры. hung — окно исчезло, игра закроется сама в момент at (секунды). */
  closing?: { state: 'hung' | 'kept' | 'requested'; at: number } | null;
  /** Сессия не завершена, и за ней никто не следит. */
  needsRecovery: boolean;
  proxyFiles?: string[];
  /** Что с папкой игры, пока сессия требует восстановления. null — в ней ничего нашего нет. */
  proxy?: ProxyReport | null;
}

export interface ProxyReport {
  folder: string;
  state: 'found' | 'missing' | 'other' | 'unreadable' | 'journal_damaged';
  files: { path: string; state: 'placed' | 'changed' | 'kept_changed' | 'unknown' }[];
  digest: string;
}

export type Verdict = 'works' | 'broken' | 'unclear';

/** Безопасный режим: поиск причины сбоя в отдельной копии профиля. */
export interface SafeMode {
  id: Id;
  /** null — основной профиль удалён. */
  sourceProfileId: Id | null;
  /** Этот профиль запускают. В списке профилей его нет. */
  copyProfileId: Id;
  /** Уборка начата, остаётся её закончить. */
  closing: boolean;
  /** null — поиск закончен. */
  step: {
    stage: 'all_mods' | 'no_mods' | 'narrow' | 'suspects_only' | 'without_suspect' | 'custom';
    enabled: Id[];
    disabled: Id[];
  } | null;
  outcome:
    | null
    | { kind: 'not_reproduced' }
    | { kind: 'not_in_mods' }
    | { kind: 'suspect'; modId: Id; dependencies: Id[] }
    | {
        kind: 'undetermined';
        reason: 'combination' | 'several_causes' | 'unclear_answers';
        suspects: Id[];
      };
  trials: { enabled: Id[]; verdict: Verdict; sessionId: Id }[];
  name: string;
  installationId: Id;
  overhaul: Base | null;
  /** Моды копии в порядке загрузки. */
  mods: Id[];
  /** Текущий шаг запускали, его можно оценить. */
  launched: boolean;
}

export interface SessionLog {
  exit?: {
    early: boolean;
    exception: string | null;
    launcherExit: number | null;
    loaders: string[] | null;
    recent: string[];
  } | null;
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

/** Уровни доступа ИИ-агента: каждый включает предыдущие. */
export type AgentLevel = 'read' | 'change' | 'launch';
export interface AgentAccess {
  enabled: boolean;
  level: AgentLevel;
  /** Агент сам даёт согласие, которое обычно даёт человек. */
  consent: boolean;
}
export interface AgentSettings {
  access: AgentAccess;
  /** Готовые команды для терминала. */
  claude: string;
  codex: string;
  /** Последние действия, от новых к старым. at — секунды Unix. */
  log: { id: number; at: number; tool: string; subject: string; code: string | null }[];
}
/** Агент ждёт согласия человека. */
export interface AgentRequest {
  id: Id;
  title: string;
  details: string[];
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

export type LoadOrder = 'n,b' | 'b,n' | 'n';

/** DLL, которую человек добавил сам. Включается отдельно в каждом профиле. */
export interface OwnProxy {
  id: Id;
  title: string;
  /** Имя, под которым DLL ляжет в папку игры. */
  target: string;
  loadOrder: LoadOrder | null;
  /** Сопутствующие файлы, без самой DLL. */
  files: string[];
  sizeBytes: number;
  sha256: string | null;
  folder: string;
  peX64: boolean;
  profiles: Id[];
  /** Папка в хранилище отличается от принятой. */
  changes: { digest: string; changed: string[]; missing: string[]; added: string[] } | null;
  /** Папку не удалось сверить. */
  issue: Issue | null;
}

/** Файл или папка из системного диалога. Путь остаётся в ядре. */
export interface PickedProxy {
  id: Id;
  name: string;
  folder: boolean;
  files: number;
  sizeBytes: number;
  /** Подсказка имени подмены. null — похоже на обычную DLL мода. */
  target: string | null;
  peX64: boolean;
}

export interface OwnProxyInput {
  id: Id | null;
  title: string;
  target: string;
  loadOrder: LoadOrder | null;
  /** Номер выбранной DLL. null при правке оставляет прежнюю. */
  dll: Id | null;
  add: Id[];
  /** Прежние сопутствующие файлы, которые нужно убрать. */
  remove: string[];
  trusted: boolean;
}

export interface Backend {
  getAppInfo(): Promise<AppInfo>;
  getSettings(): Promise<Settings>;
  updateSettings(patch: Pick<Settings, 'backupLimit'>): Promise<void>;
  listInstallations(): Promise<Installation[]>;
  discoverInstallations(): Promise<{ installations: Installation[]; issues: Issue[] }>;
  /** Папку выбирают в системном диалоге. null — пользователь передумал. */
  addManualInstallation(): Promise<Installation | null>;
  protonSpace(runtimeId: Id): Promise<{ bytes: number; free: number }>;
  configureProton(runtimeId: Id, copy: boolean): Promise<Id>;
  configureWine(): Promise<Id | null>;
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
  /** Добавляет мод последним. Другую версию ставит только applyVersionChange. */
  setProfileMod(profileId: Id, modId: Id, versionId: Id): Promise<void>;
  removeProfileMod(profileId: Id, modId: Id): Promise<void>;
  listMods(): Promise<Mod[]>;
  listModFiles(versionId: Id): Promise<ModFiles>;
  /** Предпросмотр мода из каталога. Локальные архивы — previewInstall. */
  previewCatalogMod(modId: Id, profileId: Id): Promise<InstallPlan>;
  /** Номер выбранного архива или папки; путь остаётся в ядре. null — пользователь передумал. */
  pickArchive(folder: boolean): Promise<Id | null>;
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
  /** Пересечения будущих модов с профилем. Отказ — какой-то мод нельзя собрать. */
  previewMods(id: Id, mods: SplitMod[], profileId: Id | null): Promise<Issue[]>;
  /** Все моды или ни одного, и в библиотеку, и в профиль. */
  installMods(
    id: Id,
    request: InstallModsRequest,
    onprogress: (p: TaskProgress) => void,
  ): Promise<ImportedMods>;
  /** Прерывает проверку или установку: её вызов завершится ошибкой CANCELLED. */
  cancelTask(id: Id): Promise<void>;
  discardArchive(id: Id): Promise<void>;
  /** Полная сверка больших модов длится секунды: ход приходит в onprogress. */
  analyzeProfile(profileId: Id, onprogress?: OnProgress): Promise<Check[]>;
  planVersionChange(
    profileId: Id,
    change: VersionChange,
    onprogress?: OnProgress,
  ): Promise<ChangePlan>;
  /** Возвращает проверку новой сборки. Сохранения не меняются. */
  applyVersionChange(profileId: Id, planId: Id, onprogress?: OnProgress): Promise<Issue[]>;
  verifyModVersion(versionId: Id, onprogress?: OnProgress): Promise<Integrity>;
  /** sourceId — осмотренный архив, а у большого мода (managed) — осмотренный источник мастера. */
  repairModVersion(
    versionId: Id,
    sourceId: Id,
    managed: boolean,
    onprogress?: OnProgress,
  ): Promise<void>;
  planVersionRemoval(versionId: Id, onprogress?: OnProgress): Promise<RemovalPlan>;
  /** Замечание — версии уже нет, но её папку стереть не удалось. */
  removeModVersion(planId: Id, onprogress?: OnProgress): Promise<Issue | null>;
  planSnapshotRemoval(profileId: Id, snapshotId: Id): Promise<SnapshotRemovalPlan>;
  removeSnapshot(planId: Id): Promise<SnapshotRemoved>;
  listLeftovers(): Promise<Leftover[]>;
  removeLeftover(id: Id): Promise<void>;
  /** text — ровно то, что попадёт в файл. */
  previewReport(profileId: Id, onprogress?: OnProgress): Promise<{ id: Id; text: string }>;
  /** Место выбирают в системном диалоге. false — пользователь передумал. */
  saveReport(id: Id): Promise<boolean>;
  getEngine(): Promise<Engine>;
  /** Скачивает и ставит закреплённую ME3. Прерывает cancelTask(engine.id). */
  installEngine(id: Id, onprogress: (p: TaskProgress) => void): Promise<void>;
  preflight(request: LaunchRequest, onprogress?: OnProgress): Promise<Preflight>;
  /** Возвращается сразу после старта, дальше состояние приходит в onSession. */
  startSession(request: LaunchRequest): Promise<Session>;
  /** Незавершённые сессии. */
  listSessions(): Promise<Session[]>;
  recoverSession(): Promise<{ finished: Session[]; issues: Issue[] }>;
  /** Закрывает игру сессии. Только после подтверждения. */
  closeSession(id: Id): Promise<void>;
  /** Останавливает отсчёт до закрытия зависшей игры. */
  keepSession(id: Id): Promise<void>;
  /** Закрывает сессию без копии сохранения. Только после подтверждения. */
  dismissSession(id: Id): Promise<void>;
  /** Закрывает сессию, оставив в папке игры файлы из показанного отчёта. */
  leaveSessionFiles(id: Id, digest: string): Promise<void>;
  /** Забыть настройки, которые плагины изменили в этом профиле. */
  resetProxySettings(profileId: Id): Promise<void>;
  getSessionLog(profileId: Id, summaryOnly?: boolean): Promise<SessionLog | null>;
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
  /** Номер выбранного архива или папки. null — пользователь передумал. */
  pickOverhaul(folder: boolean): Promise<Id | null>;
  inspectOverhaul(id: Id, onprogress: (p: TaskProgress) => void): Promise<SourceInventory>;
  listOverhaulFolder(id: Id, folder: string): Promise<SourceFolder>;
  reviewOverhaul(id: Id, choice: ReviewChoice): Promise<SourceReview>;
  planOverhaul(id: Id, request: BuildRequest): Promise<BuildManifest>;
  confirmOverhaul(
    id: Id,
    request: { modName: string; profileName: string; saveRecipe: boolean },
  ): Promise<BuildCreated>;
  discardOverhaul(id: Id): Promise<void>;
  /** Новый профиль на уже установленной основе. */
  createOverhaulProfile(input: {
    name: string;
    installationId: Id;
    runtimeId: Id;
    modId: Id;
    versionId: Id;
  }): Promise<Id>;
  /** null — основу назначили вручную, манифеста у неё нет. */
  getOverhaul(profileId: Id): Promise<BuildManifest | null>;
  /** Заменяет все ваши значения готовой сборки. Прежняя сборка остаётся в истории. */
  configureOverhaul(
    profileId: Id,
    overrides: Overrides,
  ): Promise<{ changed: boolean; kept: boolean }>;
  /** Выбор файла и предпросмотр. null — пользователь передумал. */
  pickRecipe(): Promise<RecipePreview | null>;
  saveRecipe(id: Id): Promise<SavedRecipe>;
  /** Файлы, которые пересеклись бы у основы профиля и другой основы. */
  compareBases(profileId: Id, versionId: Id): Promise<Issue[]>;
  classifyMod(modId: Id, kind: ContentKind): Promise<void>;
  setAddonTarget(versionId: Id, target: AddonTarget | null): Promise<void>;
  resolveDependencies(profileId: Id): Promise<DependencyPlan>;
  /** Кого затронет выключение мода или удаление его из профиля. */
  disableImpact(profileId: Id, modId: Id): Promise<Issue[]>;
  /** Такая же связь, указанная раньше, заменяется. */
  addDependency(versionId: Id, item: DependencyInput): Promise<void>;
  /** Только связь, которую указал человек. */
  removeDependency(versionId: Id, item: DependencyInput): Promise<void>;
  listSafeModes(): Promise<SafeMode[]>;
  /** Создаёт копию профиля. Игру не запускает. */
  startSafeMode(profileId: Id): Promise<SafeMode>;
  rateSafeMode(id: Id, verdict: Verdict): Promise<SafeMode>;
  /** Следующим шагом отключить группу. Пустой список возвращает обычный порядок. */
  setSafeModeGroup(id: Id, modIds: Id[]): Promise<SafeMode>;
  /** Завершение и отмена. leaveSave — оставить тестовое сохранение, если его папка недоступна. */
  finishSafeMode(id: Id, leaveSave: boolean): Promise<void>;
  listOwnProxies(): Promise<OwnProxy[]>;
  /** null — пользователь передумал. */
  pickOwnProxy(kind: 'dll' | 'file' | 'folder'): Promise<PickedProxy | null>;
  saveOwnProxy(input: OwnProxyInput): Promise<Id>;
  /** Изменившаяся папка: accept — принять, иначе вернуть прежние файлы. */
  resolveOwnProxy(id: Id, digest: string, accept: boolean): Promise<void>;
  removeOwnProxy(id: Id): Promise<void>;
  /** replace — выключить в профиле другую DLL с тем же именем. */
  setOwnProxy(input: { id: Id; profileId: Id; enabled: boolean; replace?: boolean }): Promise<void>;
  listDownloads(): Promise<Download[]>;
  getAgentAccess(): Promise<AgentSettings>;
  setAgentAccess(access: AgentAccess): Promise<void>;
  /** token меняется, когда агент в другом процессе изменил данные. */
  agentState(): Promise<{ token: string; requests: AgentRequest[] }>;
  answerAgent(id: Id, approved: boolean): Promise<void>;
  /** Данные изменились не по команде окна, например закончился поиск игры. */
  onChanged(listener: () => void): void;
  onSession(listener: (session: Session) => void): void;
}
