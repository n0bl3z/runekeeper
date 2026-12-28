import { version } from '../../../package.json';
import { t } from '../i18n';
import { templateCover } from './covers';
import {
  BackendError,
  type AgentAccess,
  type AgentRequest,
  type Archive,
  type FileKind,
  type PlanItem,
  type Split,
  type Backend,
  type Base,
  type BuildManifest,
  type BuildSetting,
  type BuildRequest,
  type Check,
  type ContentKind,
  type Dependency,
  type Download,
  type Feature,
  type Id,
  type Installation,
  type InstallPlan,
  type Issue,
  type LayoutChoice,
  type Mod,
  type OwnProxy,
  type Profile,
  type Relation,
  type Runtime,
  type SaveBackup,
  type SafeMode,
  type Session,
  type Settings,
  type Snapshot,
  type SourceFolder,
  type SourceInventory,
  type SourceReview,
  type TaskProgress,
  type Integrity,
  type Leftover,
  type RecipePreview,
  type DependencyInput,
  type DependencyStep,
  type FreedVersion,
} from './types';

/** Состояния, которые можно открыть адресом ?demo=… или из Настроек. */
export const scenarios = [
  'default',
  'empty',
  'first-run',
  'loading',
  'error',
  'session',
  'hung',
  'recovery',
  'safe-mode',
  'agent',
] as const;
export type Scenario = (typeof scenarios)[number];

export function scenarioFromUrl(search: string): Scenario {
  const value = new URLSearchParams(search).get('demo');
  return scenarios.find((s) => s === value) ?? 'default';
}

const ago = (hours: number) => new Date(Date.now() - hours * 3_600_000).toISOString();
const MB = 1024 ** 2;
const GAME = '1.16.1';
const ENGINE = '0.9.0';

/** Что демо умеет показать. Остальное закрыто, как и в приложении. Игру демо не запускает. */
const available: Feature[] = [
  'install',
  'filePicker',
  'launch',
  'saves',
  'engine',
  'logs',
  'rollback',
  'snapshotRemoval',
  'report',
  'folderImport',
  'safeMode',
  'ownProxy',
];

const demoProxies = (profiles: Profile[]): OwnProxy[] => [
  {
    id: 'own-light',
    title: 'Мягкий свет',
    target: 'dxgi.dll',
    loadOrder: 'n,b',
    files: ['soft-light.ini', 'soft-light/bloom.fx', 'soft-light/tone.fx'],
    sizeBytes: 4_300_000,
    sha256: null,
    folder: '/demo/runekeeper/proxies/own-light/files',
    peX64: true,
    profiles: profiles
      .filter((p) => p.separateSave && !p.overhaul)
      .slice(0, 1)
      .map((p) => p.id),
    changes: null,
    issue: null,
  },
  {
    id: 'own-contrast',
    title: 'Контраст',
    target: 'dxgi.dll',
    loadOrder: 'n,b',
    files: [],
    sizeBytes: 900_000,
    sha256: null,
    folder: '/demo/runekeeper/proxies/own-contrast/files',
    peX64: true,
    profiles: [],
    changes: { digest: 'demo', changed: ['dxgi.dll'], missing: [], added: ['contrast.log'] },
    issue: null,
  },
];

const installations: Installation[] = [
  {
    id: 'inst-steam',
    name: 'Elden Ring (Steam)',
    source: 'steam',
    path: '/demo/SteamLibrary/steamapps/common/ELDEN RING/Game',
    gameVersion: GAME,
    status: 'supported',
  },
  {
    id: 'inst-manual',
    name: 'Elden Ring (папка вручную)',
    source: 'manual',
    path: '/demo/Диск с играми/ELDEN RING/Game',
    gameVersion: GAME,
    status: 'experimental',
  },
];

const baseRuntimes: Runtime[] = [
  {
    id: 'rt-proton',
    kind: 'steam_proton',
    name: 'Proton 11.0',
    version: '11.0-3',
    prefix: '/demo/SteamLibrary/steamapps/compatdata/1245620/pfx',
    status: 'supported',
    proton: {
      label: 'Elden Ring · Steam',
      hasSaves: true,
      preferred: true,
      problem: null,
    },
    unavailable: {
      'inst-manual': 'Для игры вне Steam выберите Proton с Windows ME3 или настройте Wine',
    },
  },
  {
    id: 'rt-proton-10-save',
    kind: 'steam_proton',
    name: 'Proton 10.0',
    version: '10.0-2',
    prefix: '/demo/SteamLibrary/steamapps/compatdata/1245620/pfx',
    status: 'supported',
    proton: {
      label: 'Elden Ring · Steam',
      hasSaves: true,
      preferred: false,
      problem: null,
    },
    unavailable: {
      'inst-manual': 'Для игры вне Steam выберите Proton с Windows ME3 или настройте Wine',
    },
  },
  {
    id: 'rt-proton-9-save',
    kind: 'steam_proton',
    name: 'Proton 9.0',
    version: '9.0-4',
    prefix: '/demo/SteamLibrary/steamapps/compatdata/1245620/pfx',
    status: 'supported',
    proton: {
      label: 'Elden Ring · Steam',
      hasSaves: true,
      preferred: false,
      problem: null,
    },
    unavailable: {
      'inst-manual': 'Для игры вне Steam выберите Proton с Windows ME3 или настройте Wine',
    },
  },
  {
    id: 'rt-proton-11-empty',
    kind: 'steam_proton',
    name: 'Proton 11.0',
    version: '11.0-3',
    prefix: '/demo/SteamLibrary/steamapps/compatdata/3000000001/pfx',
    status: 'supported',
    proton: {
      label: 'Ярлык Elden Ring',
      hasSaves: false,
      preferred: false,
      problem: null,
    },
    unavailable: {
      'inst-steam': 'Steam использует собственный префикс игры',
      'inst-manual': 'Для игры вне Steam выберите Proton с Windows ME3 или настройте Wine',
    },
  },
  {
    id: 'rt-proton-10-empty',
    kind: 'steam_proton',
    name: 'Proton 10.0',
    version: '10.0-2',
    prefix: '/demo/SteamLibrary/steamapps/compatdata/3000000001/pfx',
    status: 'supported',
    proton: {
      label: 'Ярлык Elden Ring',
      hasSaves: false,
      preferred: false,
      problem: null,
    },
    unavailable: {
      'inst-steam': 'Steam использует собственный префикс игры',
      'inst-manual': 'Для игры вне Steam выберите Proton с Windows ME3 или настройте Wine',
    },
  },
  {
    id: 'rt-proton-9-empty',
    kind: 'steam_proton',
    name: 'Proton 9.0',
    version: '9.0-4',
    prefix: '/demo/SteamLibrary/steamapps/compatdata/3000000001/pfx',
    status: 'supported',
    proton: {
      label: 'Ярлык Elden Ring',
      hasSaves: false,
      preferred: false,
      problem: null,
    },
    unavailable: {
      'inst-steam': 'Steam использует собственный префикс игры',
      'inst-manual': 'Для игры вне Steam выберите Proton с Windows ME3 или настройте Wine',
    },
  },
  {
    id: 'rt-wine',
    kind: 'wine_custom',
    name: 'Системный Wine',
    version: '11.23',
    runner: '/usr/bin/wine',
    prefix: '/demo/.wine',
    plainWine: true,
    status: 'experimental',
    unavailable: {
      'inst-steam': 'Для этой установки выберите Proton из Steam с нативным ME3',
    },
  },
];

type DemoMod = Mod & { files: string[] };
const versionId = (id: Id, label: string) => `${id}@${label}`;

/** Прежние версии, которые остались в библиотеке. */
const older: Record<Id, string[]> = { balance: ['2.0.3'], 'map-marks': ['1.0'] };

const catalog: DemoMod[] = (
  [
    {
      id: 'party',
      name: 'Общий поход',
      summary: 'Бесшовный кооператив в открытом мире без ограничений и разрывов.',
      description:
        'Позволяет пройти игру вместе от начала до конца: отряд не распадается после боссов и туманных врат. Использует отдельное сохранение и не работает с официальным онлайном.',
      author: 'Автор-пример А',
      source: 'nexus',
      version: '1.8.2',
      gameVersion: GAME,
      compatibility: 'compatible',
      categories: ['gameplay'],
      cover: 'pilgrims',
      dependencies: [],
      files: ['party/party.dll', 'party/party_settings.ini'],
      sizeBytes: 18.4 * MB,
      downloads: 4_200_000,
      updatedAt: ago(24 * 20),
      installed: true,
    },
    {
      id: 'balance',
      name: 'Большой ребаланс',
      summary: 'Комплексный ребаланс с переработанными врагами, боссами и снаряжением.',
      description:
        'Меняет баланс оружия, врагов и прогрессии. Правит общие таблицы параметров, поэтому почти всегда пересекается с другими крупными модами.',
      author: 'Автор-пример Б',
      source: 'nexus',
      version: '2.1.0',
      gameVersion: GAME,
      compatibility: 'compatible',
      categories: ['balance', 'content'],
      cover: 'citadel',
      dependencies: [
        {
          name: 'Звуки большого ребаланса',
          modId: null,
          relation: 'optional',
          versions: null,
          evidence: 'author',
        },
      ],
      files: ['regulation.bin', 'event/common.emevd.dcx', 'msg/engus/item.msgbnd.dcx'],
      sizeBytes: 1331 * MB,
      downloads: 2_100_000,
      updatedAt: ago(24 * 27),
      installed: true,
    },
    {
      id: 'arsenal',
      name: 'Новые школы магии',
      summary: 'Новые классы, заклинания и оружие для обычной игры.',
      description:
        'Добавляет классы, оружие и заклинания. Правит те же таблицы параметров, что и моды на баланс.',
      author: 'Автор-пример В',
      source: 'nexus',
      version: '2.2.1',
      gameVersion: GAME,
      compatibility: 'compatible',
      categories: ['content', 'gameplay'],
      cover: 'moonlit',
      dependencies: [
        {
          name: 'Performance Tweaks',
          modId: 'performance',
          relation: 'required',
          versions: '>=3',
          evidence: 'user',
        },
      ],
      files: ['regulation.bin', 'chr/c0000.anibnd.dcx', 'map/m60/m60_42_36_00.msb.dcx'],
      sizeBytes: 915 * MB,
      downloads: 1_600_000,
      updatedAt: ago(24 * 35),
      installed: true,
    },
    {
      id: 'upscaler',
      name: 'Резкий взгляд',
      summary: 'Масштабирование кадра, генерация кадров и настройки графики.',
      description:
        'Подменяет графическую библиотеку игры. Такие моды требуют файлов в папке игры, поэтому их установка появится отдельно и только с восстановлением после выхода.',
      author: 'Автор-пример Г',
      source: 'github',
      version: '0.7.4',
      gameVersion: GAME,
      compatibility: 'partial',
      categories: ['graphics', 'tools'],
      cover: 'radiance',
      dependencies: [],
      files: ['dxgi.dll', 'upscaler.ini'],
      sizeBytes: 12.7 * MB,
      downloads: 1_300_000,
      updatedAt: ago(24 * 22),
      installed: false,
    },
    {
      id: 'shuffle',
      name: 'Случайные находки',
      summary: 'Меняет расположение предметов, снаряжения и врагов.',
      description:
        'Создаёт новый расклад предметов и врагов. Работает через собственную программу, её запуск из Runekeeper пока не поддерживается.',
      author: 'Автор-пример Д',
      source: 'nexus',
      version: '0.9.8',
      gameVersion: '1.16.0',
      compatibility: 'partial',
      categories: ['gameplay'],
      cover: 'ember',
      dependencies: [],
      files: ['regulation.bin', 'script/talk/m00_00_00_00.talkesdbnd.dcx'],
      sizeBytes: 36.1 * MB,
      downloads: 948_000,
      updatedAt: ago(24 * 41),
      installed: false,
    },
    {
      id: 'ui-tweaks',
      name: 'UI Tweaks',
      summary: 'Больше информации на экране, настройка HUD и удобные фильтры.',
      description: 'Добавляет подсказки, компактный HUD и фильтры инвентаря.',
      author: 'Автор-пример Е',
      source: 'nexus',
      version: '1.0.7',
      gameVersion: GAME,
      compatibility: 'compatible',
      categories: ['interface'],
      cover: 'vigil',
      dependencies: [],
      files: ['menu/02_120_worldmap.gfx', 'menu/01_000_fe.gfx'],
      sizeBytes: 2.9 * MB,
      downloads: 712_000,
      updatedAt: ago(24 * 26),
      installed: true,
    },
    {
      id: 'map-marks',
      name: 'Карта старьёвщика',
      summary: 'Отмечает на карте предметы, боссов и квестовых персонажей.',
      description: 'Добавляет значки на карту мира. Заменяет файл карты в интерфейсе.',
      author: 'Автор-пример Ж',
      source: 'nexus',
      version: '1.4.3',
      gameVersion: GAME,
      compatibility: 'compatible',
      categories: ['interface', 'tools'],
      cover: 'wanderer',
      dependencies: [
        {
          name: 'UI Tweaks',
          modId: 'ui-tweaks',
          relation: 'required',
          versions: null,
          evidence: 'user',
        },
        {
          name: 'UI Tweaks',
          modId: 'ui-tweaks',
          relation: 'load_after',
          versions: null,
          evidence: 'author',
        },
      ],
      files: ['menu/02_120_worldmap.gfx', 'map/mark_icons.param'],
      sizeBytes: 6.3 * MB,
      downloads: 530_000,
      updatedAt: ago(24 * 18),
      installed: true,
    },
    {
      id: 'performance',
      name: 'Performance Tweaks',
      summary: 'Снижает статтеры и убирает тяжёлые эффекты.',
      description: 'Облегчает траву, туман и тени. Картинка становится проще, кадры — ровнее.',
      author: 'Автор-пример И',
      source: 'github',
      version: '3.0.1',
      gameVersion: GAME,
      compatibility: 'compatible',
      categories: ['graphics'],
      cover: 'ashen',
      dependencies: [],
      files: ['sfx/light_fog.ffxbnd.dcx', 'other/grass_density.param'],
      sizeBytes: 9.8 * MB,
      downloads: 402_000,
      updatedAt: ago(24 * 9),
      installed: true,
    },
    {
      id: 'community-fixes',
      name: 'Большой набор исправлений текстур, звука и перевода для старых версий от сообщества',
      summary: 'Собран вручную из нескольких архивов. Происхождение части файлов неизвестно.',
      description: 'Локальный мод, добавленный вручную. Версию и источник указал пользователь.',
      author: 'Не указан',
      source: 'local',
      version: '2025.11-rc.3+local',
      gameVersion: '1.12.3',
      compatibility: 'unknown',
      categories: ['content'],
      cover: 'ashen',
      dependencies: [],
      files: ['parts/am_m_1010.partsbnd.dcx', 'sound/cs_main.bnk'],
      sizeBytes: 214 * MB,
      downloads: null,
      updatedAt: ago(24 * 48),
      installed: true,
    },
    {
      id: 'duskfall',
      name: 'Сумеречный предел',
      summary: 'Большой мод: другая карта, боссы и развитие персонажа.',
      description:
        'Вымышленный большой мод для демо. Автор приложил профиль ME3, поэтому состав определяется сам. Играют в него отдельной сборкой.',
      author: 'Автор-пример К',
      source: 'local',
      kind: 'overhaul',
      version: '1.4.0',
      gameVersion: GAME,
      compatibility: 'unknown',
      categories: ['content', 'gameplay'],
      cover: 'moonlit',
      dependencies: [],
      files: ['regulation.bin', 'map/m60/m60_42_36_00.msb.dcx', 'bin/dusk.dll'],
      sizeBytes: 6350 * MB,
      downloads: null,
      updatedAt: ago(24 * 4),
      installed: true,
    },
    {
      id: 'hollow-crown',
      name: 'Полая корона',
      summary: 'Большой мод: новая кампания, фракции и правила боя.',
      description:
        'Вымышленный большой мод для демо. Структура незнакомая, состав размечен вручную и сохранён рецептом.',
      author: 'Автор-пример Л',
      source: 'local',
      kind: 'overhaul',
      version: 'r7',
      gameVersion: null,
      compatibility: 'unknown',
      categories: ['content'],
      cover: 'ember',
      dependencies: [],
      files: ['regulation.bin', 'msg/item.msgbnd.dcx'],
      sizeBytes: 3120 * MB,
      downloads: null,
      updatedAt: ago(24 * 2),
      installed: true,
    },
    {
      id: 'dusk-voices',
      name: 'Голоса предела',
      summary: 'Дополнение к «Сумеречному пределу»: озвучка новых персонажей.',
      description: 'Вымышленное дополнение для демо. Подходит только к своей основе.',
      author: 'Автор-пример К',
      source: 'local',
      kind: 'overhaul_addon',
      version: '1.1',
      gameVersion: null,
      compatibility: 'unknown',
      categories: ['content'],
      cover: 'vigil',
      dependencies: [],
      files: ['sound/dusk_voices.bnk'],
      sizeBytes: 420 * MB,
      downloads: null,
      updatedAt: ago(24 * 3),
      installed: true,
    },
  ] satisfies (Omit<DemoMod, 'versions' | 'kind'> & Partial<Pick<DemoMod, 'kind'>>)[]
).map((mod) => {
  const kind: ContentKind = ('kind' in mod && mod.kind) || 'ordinary';
  const target = { modId: 'duskfall', versionIds: [versionId('duskfall', '1.4.0')] };
  return {
    ...mod,
    kind: mod.id === 'community-fixes' ? 'unknown' : kind,
    versions: [
      {
        id: versionId(mod.id, mod.version),
        label: mod.version,
        installedAt: mod.updatedAt,
        managed: kind === 'overhaul',
        folder: false,
        addonTarget: kind === 'overhaul_addon' ? target : null,
        dependencies: mod.dependencies,
      },
      ...(older[mod.id] ?? []).map((label) => ({
        id: versionId(mod.id, label),
        label,
        installedAt: ago(24 * 90),
        managed: false,
        folder: false,
        addonTarget: null,
        dependencies: [],
      })),
    ],
  };
});

/** Архив, который демо «выбирает» вместо системного диалога. */
const sample: Archive = {
  id: 'demo-archive',
  suggestedName: 'Больше значков на карте',
  sizeBytes: 3.4 * MB,
  format: 'seven_z',
  packageRoots: ['Обычный', 'Крупные значки', ''],
  nativeRoots: ['', 'Обычный', 'Крупные значки'],
  recommended: null,
  installed: [],
  optional: [],
  split: null,
};
const hints = (role: FileKind, ...paths: string[]) => paths.map((path) => ({ path, role }));
const alone = (name: string, config: string) => ({
  name,
  loader: false,
  files: [...hints('native', `${name}.dll`), ...hints('config', config)],
});
/** Папка демо: несколько независимых DLL, журналы и второй загрузчик. */
const crowdSplit: Split = {
  mods: [
    alone('better_bosses', 'better_bosses.toml'),
    {
      name: 'grace_travel',
      loader: false,
      files: [
        ...hints('native', 'grace_travel.dll'),
        ...hints('backup', 'grace_travel.dll.bak-20261220'),
        ...hints('config', 'grace_travel.toml'),
        ...hints('log', 'grace_travel.log'),
        ...hints('unknown', 'grace_maps/shadow.rgba', 'grace_maps/surface.rgba'),
      ],
    },
    alone('minimap-2700', 'minimap.ini'),
    alone('WideView', 'WideView/settings.ini'),
    { name: 'lua', loader: true, files: hints('loader', 'lua.dll') },
    { name: 'modengine2', loader: true, files: hints('loader', 'modengine2.dll') },
  ],
  loose: [
    ...hints('config', 'MapPins.ini'),
    ...hints('log', ...[15, 16, 18, 19, 20].map((day) => `logs/modengine_2026-12-${day}.log`)),
  ],
};
const crowdFiles = [...crowdSplit.mods.flatMap((m) => m.files), ...crowdSplit.loose];
const countKinds = (items: PlanItem[]) => {
  const counts: InstallPlan['counts'] = {};
  for (const { role } of items) counts[role] = (counts[role] ?? 0) + 1;
  return counts;
};
const optionalRoles: FileKind[] = ['log', 'backup', 'dump', 'system', 'loader'];
const crowd: Archive = {
  ...sample,
  suggestedName: 'mods',
  format: 'folder',
  packageRoots: [''],
  nativeRoots: [''],
  recommended: { package_root: null, native_root: '' },
  optional: crowdFiles.filter((f) => optionalRoles.includes(f.role)),
  split: crowdSplit,
};
const sampleFiles = ['menu/02_120_worldmap.gfx', 'menu/hi/01_common.tpf.dcx'];

const snap = (
  id: string,
  hours: number,
  reason: Snapshot['reason'],
  modCount: number,
  current = false,
): Snapshot => ({
  id,
  createdAt: ago(hours),
  reason,
  modCount,
  current,
});

const entry = (modId: Id, enabled: boolean) => ({
  modId,
  versionId: catalog.find((m) => m.id === modId)!.versions[0].id,
  enabled,
});

function demoProfiles(): Profile[] {
  const base = {
    installationId: 'inst-steam',
    runtimeId: 'rt-proton',
    engineVersion: ENGINE,
    overhaul: null as Base | null,
  };
  const built = (modId: Id, launchStrategy: Base['launchStrategy']): Base => ({
    modId,
    versionId: entry(modId, true).versionId,
    launchStrategy,
  });
  const on = (...ids: Id[]) => ids.map((modId) => entry(modId, true));
  return [
    {
      ...base,
      id: 'friends',
      name: 'Поход с друзьями',
      template: 'coop',
      cover: 'radiance',
      separateSave: true,
      mods: [
        ...on('party', 'balance', 'map-marks', 'ui-tweaks', 'performance'),
        entry('community-fixes', false),
      ],
      updatedAt: ago(1),
      history: [
        snap('s3', 1, 'order-changed', 6),
        snap('s2', 52, 'mods-changed', 6),
        snap('s1', 240, 'created', 0),
      ],
    },
    {
      ...base,
      id: 'vanilla',
      name: 'Vanilla+',
      template: 'vanilla',
      cover: 'citadel',
      separateSave: true,
      mods: on('ui-tweaks', 'performance'),
      updatedAt: ago(60),
      history: [snap('s4', 60, 'created', 2)],
    },
    {
      ...base,
      id: 'performance',
      name: 'Performance',
      template: 'performance',
      cover: 'ashen',
      separateSave: true,
      mods: on('performance'),
      updatedAt: ago(120),
      history: [snap('s5', 120, 'created', 1)],
    },
    {
      ...base,
      id: 'heavy',
      name: 'Всё сразу',
      template: 'empty',
      cover: 'wanderer',
      separateSave: true,
      mods: on('arsenal', 'balance', 'map-marks', 'ui-tweaks'),
      updatedAt: ago(200),
      history: [snap('s6', 200, 'created', 4)],
    },
    {
      ...base,
      id: 'dusk',
      name: 'Сумеречный предел',
      template: 'overhaul',
      cover: 'moonlit',
      separateSave: false,
      overhaul: built('duskfall', 'me3_managed'),
      mods: [...on('dusk-voices', 'ui-tweaks'), entry('performance', false)],
      updatedAt: ago(30),
      history: [snap('s7', 90, 'created', 1)],
    },
    {
      ...base,
      id: 'crown',
      name: 'Полая корона',
      template: 'overhaul',
      cover: 'ember',
      separateSave: false,
      overhaul: built('hollow-crown', 'import_only'),
      mods: [],
      updatedAt: ago(40),
      history: [],
    },
  ];
}

const demoBackups = (): SaveBackup[] =>
  [
    ['b1', 'friends', 2, 27.4, false, null],
    ['b2', 'friends', 26, 27.4, true, 'Перед Маленией'],
    ['b3', 'friends', 74, 27.3, false, null],
    ['b4', 'vanilla', 61, 26.9, false, null],
    ['b5', 'удалён', 121, 26.9, false, null],
  ].map(([id, profileId, hours, size, pinned, label]) => ({
    id: id as string,
    profileId: profileId as string,
    profileName: 'Старая сборка',
    orphaned: id === 'b5',
    vanilla: id === 'b3',
    createdAt: ago(hours as number),
    sizeBytes: (size as number) * MB,
    pinned: pinned as boolean,
    label: label as string | null,
  }));

const names = (paths: string[]) => ({ total: paths.length, paths });
const integrityOf = (broken: boolean): Integrity => ({
  intact: !broken,
  missing: names(broken ? ['package/msg/engus/item.msgbnd.dcx'] : []),
  changed: names(broken ? ['package/regulation.bin'] : []),
  extra: names([]),
});
const demoLeftovers = (): Leftover[] => [
  {
    id: null,
    kind: 'stuck',
    name: null,
    version: null,
    path: '/demo/runekeeper/staging/import-demo',
    sizeBytes: null,
    modified: null,
    issue: {
      id: 'stuck',
      code: 'CLEANUP_STUCK',
      severity: 'warning',
      modIds: [],
      subject: '/demo/runekeeper/staging/import-demo: Permission denied',
      message: 'Не удалось стереть папку удалённого мода',
      fix: 'Верните себе право записи на папку и повторите уборку в разделе «Мои моды»',
    },
  },
  {
    id: 'kept',
    kind: 'damaged',
    name: 'Большой ребаланс',
    version: '2.1.0',
    path: '/demo/runekeeper/staging/damaged-demo',
    sizeBytes: 1331 * MB,
    modified: ago(30),
    issue: null,
  },
];
const demoReport = JSON.stringify(
  {
    schemaVersion: 1,
    os: 'linux',
    arch: 'x86_64',
    checks: [
      {
        code: 'MERGE_REQUIRED',
        severity: 'BLOCKER',
        message: 'Несколько модов меняют общий файл параметров',
        fix: 'Оставьте один мод или найдите готовый патч',
        actions: ['edit_profile', 'retry'],
      },
    ],
  },
  null,
  2,
);

const downloads: Download[] = [
  {
    id: 'd1',
    modId: 'upscaler',
    status: 'active',
    receivedBytes: 8.1 * MB,
    totalBytes: 12.7 * MB,
    error: null,
  },
  {
    id: 'd2',
    modId: 'shuffle',
    status: 'queued',
    receivedBytes: 0,
    totalBytes: 36.1 * MB,
    error: null,
  },
  {
    id: 'd3',
    modId: 'arsenal',
    status: 'failed',
    receivedBytes: 210 * MB,
    totalBytes: 915 * MB,
    error: 'NETWORK_TIMEOUT',
  },
  {
    id: 'd4',
    modId: 'ui-tweaks',
    status: 'done',
    receivedBytes: 2.9 * MB,
    totalBytes: 2.9 * MB,
    error: null,
  },
];

const roleOf = (file: string): 'package' | 'native' | 'proxy' | 'config' => {
  if (/^(dxgi|dinput8|winmm)\.dll$/.test(file)) return 'proxy';
  if (file.endsWith('.dll')) return 'native';
  return file.endsWith('.ini') ? 'config' : 'package';
};

/** Пересечения файлов без учёта регистра. regulation.bin нельзя просто перекрыть — нужен merge. */
function collisions(active: DemoMod[]): Issue[] {
  const owners = new Map<string, Id[]>();
  for (const mod of active)
    for (const file of mod.files) {
      const key = file.toLowerCase();
      owners.set(key, [...(owners.get(key) ?? []), mod.id]);
    }
  return [...owners]
    .filter(([, ids]) => ids.length > 1)
    .map(([file, modIds]) => ({
      id: `file:${file}`,
      code: file === 'regulation.bin' ? 'MERGE_REQUIRED' : 'FILE_OVERWRITE',
      severity: file === 'regulation.bin' ? 'blocker' : 'warning',
      modIds,
      subject: file,
    }));
}

/** Большой мод, который демо «выбирает» вместо системного диалога. */
const source: SourceInventory = {
  id: 'demo-source',
  suggestedName: 'Стеклянная пустошь',
  hash: 'a41f0c7be25d9380b6c1f4e7702d95ab3ce8f61d07b4295ea8d3160fc97be254',
  sizeBytes: 4280 * MB,
  freeBytes: 96_400 * MB,
  fileCount: 1846,
  excluded: ['Glasswaste/start.exe', 'Glasswaste/update.bat'],
  variants: [
    {
      path: 'Glasswaste/profiles/normal.me3',
      method: 'me3',
      components: 3,
      blockers: [],
      usable: true,
    },
    {
      path: 'Glasswaste/profiles/hard.me3',
      method: 'me3',
      components: 3,
      blockers: [],
      usable: true,
    },
  ],
  recipes: [],
  installed: [],
};
const branch = (path: string, files: number, size: number) => ({
  path,
  files,
  sizeBytes: size * MB,
  role: 'package' as const,
  excluded: false,
});
const leaf = (path: string, size: number, role: 'native' | 'config' | null, excluded = false) => ({
  path,
  files: 1,
  sizeBytes: size * MB,
  role,
  excluded,
});
const sourceTree: Record<string, SourceFolder> = {
  '': { folders: [branch('Glasswaste', 1846, 4280)], files: [], total: 1 },
  Glasswaste: {
    folders: [
      branch('Glasswaste/bin', 3, 6),
      branch('Glasswaste/data', 1790, 4100),
      branch('Glasswaste/hard', 48, 172),
      branch('Glasswaste/profiles', 2, 0.01),
    ],
    files: [
      leaf('Glasswaste/readme.txt', 0.02, null),
      leaf('Glasswaste/start.exe', 1.8, null, true),
      leaf('Glasswaste/update.bat', 0.01, null, true),
    ],
    total: 7,
  },
  'Glasswaste/bin': {
    folders: [],
    files: [
      leaf('Glasswaste/bin/glass.dll', 5.9, 'native'),
      leaf('Glasswaste/bin/glass.ini', 0.01, 'config'),
      leaf('Glasswaste/bin/license.txt', 0.01, null),
    ],
    total: 3,
  },
  'Glasswaste/data': {
    folders: [branch('Glasswaste/data/map', 1200, 3400), branch('Glasswaste/data/msg', 14, 60)],
    files: [leaf('Glasswaste/data/regulation.bin', 2.1, null)],
    total: 3,
  },
};
const sourceSettings: BuildSetting[] = [
  {
    file: 'Glasswaste/bin/glass.ini',
    key: 'combat.damage_scale',
    author: 1.5,
    effective: 1.5,
    layer: 'author',
    allowed: [1, 1.5, 2],
  },
  {
    file: 'Glasswaste/bin/glass.ini',
    key: 'online.enabled',
    author: true,
    effective: false,
    layer: 'mandatory',
    allowed: null,
  },
  {
    file: 'Glasswaste/bin/glass.ini',
    key: 'ui.hints',
    author: true,
    effective: true,
    layer: 'author',
    allowed: null,
  },
];
const sourceReview: SourceReview = {
  classification: 'probable_overhaul',
  confidence: 65,
  evidence: ['Профиль автора: Glasswaste/profiles/normal.me3', 'Несколько пакетов'],
  method: 'me3',
  source: 'Glasswaste/profiles/normal.me3',
  lookup: 'missing',
  differences: [],
  components: [
    ['Glasswaste/data', 'package', true, true],
    ['Glasswaste/bin/glass.dll', 'native', true, true],
    ['Glasswaste/bin/glass.ini', 'config', false, false],
  ].map(([path, role, required, locked]) => ({
    path: path as string,
    role: role as 'package' | 'native' | 'config',
    required: required as boolean,
    evidence: locked ? 'Glasswaste/profiles/normal.me3' : 'Соседний конфиг выбранного компонента',
    locked: locked as boolean,
  })),
  needs: {
    gameVersions: [],
    gamePatches: [],
    dlc: [],
    me3Versions: [],
    runtimes: [],
    unsupportedStep: null,
    savePolicy: 'unknown',
    sourceUrl: null,
  },
  saveHint: { file_name: 'GLASS.sl2', extensions: [], evidence: 'Glasswaste/profiles/normal.me3' },
};

/** Рецепт того же мода, который демо «открывает» из файла. */
const recipe: RecipePreview = {
  id: 'demo-recipe',
  hash: source.hash,
  provider: 'local',
  modId: '0c0f8a14-5d1c-4f0e-9a57-31b2f0f7c9d2',
  name: null,
  version: '2.0',
  recipeVersion: 3,
  components: sourceReview.components,
  needs: { ...sourceReview.needs, runtimes: ['steam_proton'], gamePatches: ['1.16'] },
  rules: [
    { file: 'Glasswaste/bin/glass.ini', key: 'online.enabled', values: [false], mandatory: true },
    {
      file: 'Glasswaste/bin/glass.ini',
      key: 'combat.damage_scale',
      values: [1, 1.5, 2],
      mandatory: false,
    },
  ],
  claims: 1,
  current: null,
  saved: false,
};

/** Замечания основы: код, уровень и подробность. Текст даёт словарь. */
const baseIssues = (modIds: Id[], step: string | null): Issue[] =>
  (
    [
      ['OVERHAUL_SAVE_ISOLATION_UNVERIFIED', 'blocker', ''],
      ...(step ? [['OVERHAUL_MANAGED_LAUNCH_UNSUPPORTED', 'blocker', step] as const] : []),
      ['OVERHAUL_RECIPE_MISSING', 'warning', ''],
      ['OVERHAUL_RUNTIME_UNSUPPORTED', 'warning', 'steam_proton'],
      ['GAME_VERSION_UNCONFIRMED', 'warning', GAME],
    ] as const
  ).map(([code, severity, subject]) => ({
    id: code,
    code,
    severity,
    modIds,
    subject,
    files: subject ? [subject] : [],
  }));

function demoManifest(request: BuildRequest, version: string, modIds: Id[]): BuildManifest {
  const settings = sourceSettings.map((row): BuildSetting => {
    const own = request.overrides[row.file]?.[row.key];
    if (own === undefined || own === row.effective) return row;
    if (row.layer === 'mandatory')
      throw new BackendError(
        'OVERHAUL_SETTING_CONFLICT',
        `${row.file} / ${row.key}`,
        'Настройка противоречит требованию релиза',
        'Измените или снимите пользовательскую настройку',
      );
    return { ...row, effective: own, layer: 'user' };
  });
  return {
    version,
    hash: source.hash,
    recipeVersion: 1,
    launch: 'import_only',
    support: ['importable', 'configured', 'import_only'],
    issues: baseIssues(modIds, request.needs.unsupportedStep),
    components: request.components.map((c) => ({
      ...c,
      evidence: sourceReview.components.find((x) => x.path === c.path)?.evidence ?? 'Выбрано вами',
      locked: true,
    })),
    collisions: [],
    collisionCount: 0,
    excluded: [...source.excluded, 'Glasswaste/readme.txt'],
    excludedCount: 3,
    settings,
    drift: [],
    needs: request.needs,
    saveHint: sourceReview.saveHint,
  };
}

const needs = (relation: Relation) => relation === 'required' || relation === 'optional';

function dependents(list: DemoMod[], id: Id | undefined): Issue[] {
  const modIds = list
    .filter((m) => m.dependencies.some((d) => d.relation === 'required' && d.modId === id))
    .map((m) => m.id);
  const code = 'DEPENDENTS_AFFECTED';
  return modIds.length ? [{ id: code, code, severity: 'warning', modIds, subject: '' }] : [];
}

/** Проверки безопасного режима на разных этапах. */
function demoChecks(): SafeMode[] {
  const make = (
    id: Id,
    source: Id | null,
    mods: Id[],
    rest: Partial<SafeMode>,
    ...trials: [Id[], SafeMode['trials'][number]['verdict']][]
  ): SafeMode => ({
    id,
    sourceProfileId: source,
    copyProfileId: `${id}-copy`,
    closing: false,
    step: null,
    outcome: null,
    name: 'Диагностика 1f0c9a2e: Старая сборка',
    installationId: 'inst-steam',
    overhaul: null,
    mods,
    launched: false,
    trials: trials.map(([enabled, verdict], i) => ({ enabled, verdict, sessionId: `${id}-${i}` })),
    ...rest,
  });
  const heavy = ['arsenal', 'balance', 'map-marks', 'ui-tweaks'];
  const friends = ['party', 'balance', 'map-marks', 'ui-tweaks', 'performance'];
  return [
    make(
      'check-step',
      'heavy',
      heavy,
      {
        launched: true,
        step: {
          stage: 'narrow',
          enabled: ['map-marks', 'ui-tweaks'],
          disabled: ['arsenal', 'balance'],
        },
      },
      [heavy, 'broken'],
      [[], 'works'],
    ),
    make(
      'check-found',
      'friends',
      friends,
      { outcome: { kind: 'suspect', modId: 'map-marks', dependencies: ['ui-tweaks'] } },
      [friends, 'broken'],
      [[], 'works'],
      [['ui-tweaks', 'map-marks'], 'broken'],
      [['ui-tweaks'], 'works'],
      [['party', 'balance', 'ui-tweaks', 'performance'], 'works'],
    ),
    make(
      'check-unsure',
      null,
      heavy,
      {
        outcome: {
          kind: 'undetermined',
          reason: 'combination',
          suspects: ['arsenal', 'balance'],
        },
      },
      [heavy, 'broken'],
      [[], 'works'],
      [['arsenal'], 'unclear'],
      [['arsenal'], 'works'],
      [['balance'], 'works'],
    ),
    make('check-closing', 'performance', ['performance'], { closing: true }),
  ];
}

export function createMockBackend(scenario: Scenario = 'default', delayMs = 120): Backend {
  const blank = scenario === 'first-run' || scenario === 'empty';
  let profiles = blank ? [] : demoProfiles();
  let activeId: Id | null = profiles[0]?.id ?? null;
  let mods = blank ? catalog.map((mod) => ({ ...mod, installed: false })) : catalog;
  let cancelled = false;
  let backups = blank ? [] : demoBackups();
  let sessions: Session[] =
    scenario === 'session' || scenario === 'hung' || scenario === 'recovery'
      ? [
          {
            id: 'session-1',
            profileId: 'friends',
            installationId: 'inst-steam',
            status: scenario === 'recovery' ? 'recovery_required' : 'running',
            errorCode: scenario === 'recovery' ? 'PROXY_CHANGED' : null,
            closing:
              scenario === 'hung'
                ? { state: 'hung', at: Math.floor(Date.now() / 1000) + 30 }
                : null,
            needsRecovery: scenario === 'recovery',
            proxy:
              scenario === 'recovery'
                ? {
                    folder: '/demo/SteamLibrary/steamapps/common/ELDEN RING/Game',
                    state: 'found',
                    files: [{ path: 'dxgi.dll', state: 'changed' }],
                    digest: 'demo',
                  }
                : null,
          },
        ]
      : [];
  let known = scenario === 'first-run' ? [] : installations;
  let runtimes = structuredClone(baseRuntimes);
  let nextId = 1;
  let draftPlan: BuildManifest | null = null;
  let picksFolder = false;
  let sourceVersion = '';
  let nextChange: { id: Id; profileId: Id; mods: Profile['mods'] } | null = null;
  let runs = scenario === 'safe-mode' ? demoChecks() : [];
  let nextRemoval: { id: Id; versionId: Id } | null = null;
  let nextSnapshotRemoval: {
    id: Id;
    profileId: Id;
    snapshotId: Id;
    freedVersions: FreedVersion[];
    freedBytes: number;
  } | null = null;
  const damaged = new Set(blank ? [] : [versionId('balance', '2.0.3')]);
  let leftovers = blank ? [] : demoLeftovers();
  let ownProxies = blank ? [] : demoProxies(profiles);
  /** Состав сборки в снимках. У снимков из примера его задаёт savedMods. */
  const saved: Record<Id, Profile['mods']> = {};
  const manifests: Record<Id, BuildManifest> = {};
  let settings: Settings = {
    libraryPath: '/demo/runekeeper',
    engineVersion: ENGINE,
    backupLimit: 10,
  };

  let agentAccess: AgentAccess = { enabled: scenario === 'agent', level: 'launch', consent: false };
  let agentRequests: AgentRequest[] =
    scenario === 'agent'
      ? [
          {
            id: 'agent-launch',
            title: 'Запустить игру с профилем «Поход с друзьями»',
            details: [
              'Обычное сохранение будет скопировано в отдельное сохранение профиля',
              'На время игры в папку игры будет помещён файл dxgi.dll',
              'Пока игра работает, менять профиль нельзя',
            ],
          },
        ]
      : [];

  async function reply<T>(make: () => T): Promise<T> {
    if (scenario === 'loading') return new Promise<T>(() => {});
    if (delayMs) await new Promise((done) => setTimeout(done, delayMs));
    if (scenario === 'error')
      throw new BackendError('STORAGE_UNAVAILABLE', 'demo: launcher.sqlite is locked');
    return structuredClone(make());
  }

  const find = (id: Id) => {
    const profile = profiles.find((p) => p.id === id);
    if (!profile) throw new BackendError('NOT_FOUND', `profile ${id}`);
    return profile;
  };
  const touch = (profile: Profile, reason: Snapshot['reason']) => {
    profile.updatedAt = new Date().toISOString();
    profile.history.unshift({
      id: `n${nextId++}`,
      createdAt: profile.updatedAt,
      reason,
      modCount: profile.mods.length,
      current: true,
    });
  };
  const savedMods = (profile: Profile, snapshotId: Id): Profile['mods'] => {
    if (saved[snapshotId]) return saved[snapshotId];
    const found = profile.history.find((s) => s.id === snapshotId);
    if (found?.reason === 'created' && found.modCount === 0 && profile.mods.length > 0) return [];
    // Снимок s2 сделан до обновления одного мода, остальные совпадают с нынешней сборкой.
    const mods = structuredClone(profile.mods);
    if (snapshotId === 's2')
      for (const m of mods) if (m.modId === 'balance') m.versionId = versionId('balance', '2.0.3');
    return mods;
  };
  const isCurrentSnap = (profile: Profile, snapshot: Snapshot): boolean => {
    const old = savedMods(profile, snapshot.id);
    return (
      old.length === profile.mods.length &&
      old.every(
        (m, i) =>
          m.modId === profile.mods[i]?.modId &&
          m.versionId === profile.mods[i]?.versionId &&
          m.enabled === profile.mods[i]?.enabled,
      )
    );
  };
  const versionOf = (id: Id) => mods.flatMap((m) => m.versions).find((v) => v.id === id);
  const plan = (mod: DemoMod, profileId: Id | null): InstallPlan => {
    const others = profileId ? modsOf(find(profileId), true).filter((m) => m.id !== mod.id) : [];
    const items = [
      ...mod.files.map((file) => ({
        source: file,
        role: roleOf(file),
        target: roleOf(file) === 'proxy' ? null : `mods/${mod.id}/${mod.version}/${file}`,
      })),
      { source: 'README.txt', role: 'readme' as const, target: null },
    ];
    return {
      items,
      counts: countKinds(items),
      total: items.length,
      warnings: [],
      collisions: collisions([...others, mod]).filter((i) => i.modIds.includes(mod.id)),
    };
  };
  /** Файлы архива для выбранной папки. */
  const picked = (id: Id, name: string, label: string, layout: LayoutChoice): DemoMod => {
    if (picksFolder ? layout.native_root === null : layout.package_root === null)
      throw new BackendError(
        'LAYOUT_EMPTY',
        'demo',
        'В выбранных папках нет файлов мода',
        'Выберите папку, в которой лежат parts, regulation.bin или DLL мода',
      );
    return {
      id,
      name,
      summary: t.mod.fromArchive(`${sample.suggestedName}.zip`),
      description: t.mod.fromArchive(`${sample.suggestedName}.zip`),
      author: null,
      source: 'local',
      version: label,
      kind: 'unknown',
      versions: [
        {
          id: versionId(id, label),
          label,
          installedAt: new Date().toISOString(),
          managed: false,
          folder: false,
          addonTarget: null,
          dependencies: [],
        },
      ],
      gameVersion: null,
      compatibility: 'unknown',
      categories: [],
      cover: 'wanderer',
      dependencies: [],
      files: picksFolder
        ? crowdFiles
            .filter((f) => !crowd.optional.includes(f) || layout.service_files?.includes(f.path))
            .map((f) => f.path)
        : sampleFiles,
      sizeBytes: null,
      downloads: null,
      updatedAt: new Date().toISOString(),
      installed: true,
    };
  };
  async function work(stage: TaskProgress['stage'], onprogress: (p: TaskProgress) => void) {
    cancelled = false;
    for (let done = 0; done <= 4; done++) {
      onprogress({ stage, done: done * MB, total: 4 * MB });
      if (delayMs) await new Promise((next) => setTimeout(next, delayMs));
      if (cancelled) throw new BackendError('CANCELLED', 'demo');
    }
  }
  const manifestOf = (profile: Profile): BuildManifest | null => {
    if (!profile.overhaul) return null;
    if (manifests[profile.id]) return manifests[profile.id];
    const { modId } = profile.overhaul;
    const { version } = mods.find((m) => m.id === modId)!;
    const step = modId === 'hollow-crown' ? 'Программа автора собирает файлы карты' : null;
    const overrides = { 'Glasswaste/bin/glass.ini': { 'combat.damage_scale': 2 } };
    const { components, needs } = sourceReview;
    const request = {
      components,
      overrides,
      needs: { ...needs, unsupportedStep: step },
      installationId: profile.installationId,
      runtimeId: profile.runtimeId,
    };
    return demoManifest(request, version, [modId]);
  };
  const modsOf = (profile: Profile, enabledOnly: boolean) =>
    profile.mods
      .filter((m) => m.enabled || !enabledOnly)
      .flatMap((m) => mods.find((mod) => mod.id === m.modId) ?? []);

  function link(version: Id, item: DependencyInput, add: boolean) {
    const name = mods.find((m) => m.id === item.modId)?.name ?? item.name.trim();
    const change = (list: Dependency[]) => [
      ...list.filter(
        (d) =>
          d.evidence !== 'user' ||
          d.relation !== item.relation ||
          d.modId !== item.modId ||
          d.name !== name,
      ),
      ...(add
        ? [
            {
              name,
              modId: item.modId,
              relation: item.relation,
              versions: item.versionRange,
              evidence: 'user' as const,
            },
          ]
        : []),
    ];
    mods = mods.map((m) => {
      const versions = m.versions.map((v) =>
        v.id === version ? { ...v, dependencies: change(v.dependencies) } : v,
      );
      return { ...m, versions, dependencies: versions[0].dependencies };
    });
  }

  return {
    getAppInfo: async () => ({
      demo: true,
      version,
      platform: /Windows/.test(navigator.userAgent) ? 'Windows' : 'Linux',
      capabilities: Object.fromEntries(
        Object.keys(t.locked).map((f) => [f, available.includes(f as Feature)]),
      ) as Record<Feature, boolean>,
      recovered: 0,
      notices: [],
      finished: [],
    }),
    getSettings: () => reply(() => settings),
    updateSettings: (patch) =>
      reply(() => {
        settings = { ...settings, ...patch };
      }),
    listInstallations: () => reply(() => known),
    discoverInstallations: () =>
      reply(() => ({ installations: (known = installations), issues: [] })),
    addManualInstallation: () =>
      reply(() => {
        known = installations;
        return installations[1];
      }),
    protonSpace: () => reply(() => ({ bytes: 420 * MB, free: 48_000 * MB })),
    configureProton: (runtimeId, copy) =>
      reply(() => {
        const src = runtimes.find((r) => r.id === runtimeId);
        const id = `rt-proton-ready-${nextId++}`;
        runtimes = [
          ...runtimes,
          {
            id,
            kind: 'wine_custom',
            name: `${src?.name ?? 'Proton'} · Windows ME3 · ${copy ? 'копия' : 'исходный префикс'}`,
            version: src?.version ?? '',
            prefix: copy ? `/demo/runekeeper/proton-${nextId}/pfx` : src?.prefix,
            plainWine: false,
            status: 'experimental',
            unavailable: {
              'inst-steam': 'Для этой установки выберите Proton из Steam с нативным ME3',
            },
          },
        ];
        return id;
      }),
    configureWine: () => reply(() => null),
    listRuntimes: () => reply(() => runtimes),
    validateRuntime: (_, runtimeId) =>
      reply(() => ({
        status: runtimes.find((r) => r.id === runtimeId)?.status ?? 'missing',
        issues: [],
      })),
    listProfiles: () =>
      reply(() => ({
        profiles: profiles.map((p) => ({
          ...p,
          history: p.history.map((s) => ({ ...s, current: isCurrentSnap(p, s) })),
        })),
        activeId,
      })),
    createProfile: (input) =>
      reply(() => {
        const profile: Profile = {
          ...input,
          id: `profile-${nextId++}`,
          cover: templateCover[input.template],
          engineVersion: ENGINE,
          overhaul: null,
          mods: [],
          updatedAt: '',
          history: [],
        };
        touch(profile, 'created');
        profiles.push(profile);
        activeId ??= profile.id;
        return profile.id;
      }),
    cloneProfile: (id, name) =>
      reply(() => {
        const copy = { ...structuredClone(find(id)), id: `profile-${nextId++}`, name, history: [] };
        touch(copy, 'created');
        profiles.push(copy);
        return copy.id;
      }),
    updateProfile: (id, patch) =>
      reply(() => {
        const profile = Object.assign(find(id), patch);
        touch(profile, 'settings-changed');
      }),
    removeProfile: (id) =>
      reply(() => {
        find(id);
        profiles = profiles.filter((p) => p.id !== id);
        if (activeId === id) activeId = profiles[0]?.id ?? null;
      }),
    setActiveProfile: (id) =>
      reply(() => {
        activeId = find(id).id;
      }),
    setModEnabled: (profileId, modId, enabled) =>
      reply(() => {
        const profile = find(profileId);
        const entry = profile.mods.find((m) => m.modId === modId);
        if (!entry) throw new BackendError('NOT_FOUND', `mod ${modId}`);
        entry.enabled = enabled;
        touch(profile, 'mods-changed');
      }),
    setLoadOrder: (profileId, modIds) =>
      reply(() => {
        const profile = find(profileId);
        const next = modIds.flatMap((id) => profile.mods.find((m) => m.modId === id) ?? []);
        if (next.length !== profile.mods.length || new Set(modIds).size !== next.length)
          throw new BackendError('UNKNOWN', 'load order must list every mod exactly once');
        profile.mods = next;
        touch(profile, 'order-changed');
      }),
    setProfileMod: (profileId, modId, version) =>
      reply(() => {
        const profile = find(profileId);
        if (mods.find((m) => m.id === modId)?.kind === 'overhaul')
          throw new BackendError('OVERHAUL_BASE_CONFLICT', modId);
        if (profile.mods.some((m) => m.modId === modId && m.versionId !== version))
          throw new BackendError('VERSION_PLAN_REQUIRED', modId);
        if (!profile.mods.some((m) => m.modId === modId))
          profile.mods.push({ modId, versionId: version, enabled: true });
        touch(profile, 'mods-changed');
      }),
    removeProfileMod: (profileId, modId) =>
      reply(() => {
        const profile = find(profileId);
        profile.mods = profile.mods.filter((m) => m.modId !== modId);
        touch(profile, 'mods-changed');
      }),
    listMods: () => reply(() => mods),
    listModFiles: (id) =>
      reply(() => {
        const mod = mods.find((m) => m.versions.some((v) => v.id === id));
        if (!mod) throw new BackendError('NOT_FOUND', id);
        return { paths: mod.files, total: mod.files.length, sizeBytes: mod.sizeBytes ?? 0 };
      }),
    previewCatalogMod: (modId, profileId) =>
      reply(() => {
        const mod = mods.find((m) => m.id === modId);
        if (!mod) throw new BackendError('NOT_FOUND', `mod ${modId}`);
        return plan(mod, profileId);
      }),
    pickArchive: (folder) =>
      reply(() => {
        picksFolder = folder;
        return sample.id;
      }),
    async inspectArchive(_, onprogress) {
      await work('hashing', onprogress);
      return reply(() => (picksFolder ? crowd : sample));
    },
    previewInstall: (id, layout, modId, profileId) =>
      reply(() => {
        const found = plan(picked(modId ?? id, '', '1.0', layout), profileId);
        if (!picksFolder) return found;
        const items = crowdFiles
          .filter((f) => !crowd.optional.includes(f) || layout.service_files?.includes(f.path))
          .map((f) => ({ source: f.path, role: f.role, target: `natives/${f.path}` }));
        return { ...found, items, counts: countKinds(items), total: items.length };
      }),
    previewMods: () => reply(() => []),
    async installMods(_, request, onprogress) {
      await work('extracting', onprogress);
      return reply(() => {
        const done = request.mods.map((m) => {
          const layout = { package_root: null, native_root: '' };
          const mod = { ...picked(`local-${nextId++}`, m.name, request.version, layout), ...m };
          mods = [...mods, mod];
          return { modId: mod.id, versionId: mod.versions[0].id, alreadyInstalled: false };
        });
        if (request.profileId) {
          const profile = find(request.profileId);
          profile.mods.push(
            ...done.map(({ modId, versionId }) => ({ modId, versionId, enabled: true })),
          );
          touch(profile, 'mods-changed');
        }
        return { mods: done, profileError: null };
      });
    },
    async installMod(_, request, onprogress) {
      await work('extracting', onprogress);
      return reply(() => {
        const id = request.modId ?? `local-${nextId++}`;
        const old = mods.find((m) => m.id === id);
        const mod = picked(id, old?.name ?? request.name, request.version, request.layout);
        mods = [
          ...mods.filter((m) => m.id !== id),
          { ...mod, versions: [...mod.versions, ...(old?.versions ?? [])] },
        ];
        return { modId: id, versionId: mod.versions[0].id, alreadyInstalled: false };
      });
    },
    cancelTask: async () => {
      cancelled = true;
    },
    discardArchive: async () => {
      cancelled = true;
    },
    analyzeProfile: (profileId) =>
      reply(() => {
        const profile = find(profileId);
        const active = modsOf(profile, true);
        const missing: Issue[] = active.flatMap((mod) =>
          mod.dependencies
            .filter((d) => needs(d.relation) && !active.some((m) => m.id === d.modId))
            .map((d) => ({
              id: `dep:${mod.id}:${d.name}`,
              code: 'MISSING_DEPENDENCY' as const,
              severity: d.relation === 'required' ? ('blocker' as const) : ('warning' as const),
              modIds: [mod.id],
              subject: d.name,
            })),
        );
        for (const mod of active) {
          const target = mod.versions[0].addonTarget;
          const fits = target && profile.overhaul?.modId === target.modId;
          if (mod.kind !== 'overhaul_addon' && !profile.overhaul) continue;
          if (fits) continue;
          missing.push({
            id: `addon:${mod.id}`,
            code: target ? 'OVERHAUL_ADDON_INCOMPATIBLE' : 'OVERHAUL_ADDON_UNKNOWN',
            severity: target ? 'blocker' : 'warning',
            modIds: [...(profile.overhaul ? [profile.overhaul.modId] : []), mod.id],
            subject: mod.name,
          });
        }
        const base = manifestOf(profile);
        const own = base?.issues.filter((i) => i.code !== 'OVERHAUL_SAVE_ISOLATION_UNVERIFIED');
        const files = collisions(active);
        const saves: Issue[] = base
          ? base.issues.filter((i) => i.code === 'OVERHAUL_SAVE_ISOLATION_UNVERIFIED')
          : profile.separateSave || !active.length
            ? []
            : [
                {
                  id: 'saves',
                  code: 'SAVE_ISOLATION_UNVERIFIED',
                  severity: 'blocker',
                  modIds: [],
                  subject: profile.name,
                },
              ];
        const worst = (issues: Issue[]): Check['severity'] =>
          issues.some((i) => i.severity === 'blocker')
            ? 'blocker'
            : issues.length
              ? 'warning'
              : 'ok';
        const ok = (id: Check['id'], value: string | null = null): Check => ({
          id,
          severity: 'ok',
          value,
          issues: [],
        });
        const runtime = runtimes.find((r) => r.id === profile.runtimeId);
        const about = mods.find((m) => m.id === profile.overhaul?.modId);
        return [
          ...(own && about
            ? [
                {
                  id: 'overhaul' as const,
                  severity: worst(own),
                  value: `${about.name}, ${about.version}`,
                  issues: own,
                },
              ]
            : []),
          ok('game', installations.find((i) => i.id === profile.installationId)?.gameVersion),
          ok('engine', profile.engineVersion),
          ok('runtime', runtime ? `${runtime.name} ${runtime.version}` : null),
          { id: 'dependencies', severity: worst(missing), value: null, issues: missing },
          { id: 'conflicts', severity: worst(files), value: null, issues: files },
          { id: 'saves', severity: worst(saves), value: null, issues: saves },
          ok('folder'),
        ] satisfies Check[];
      }),
    planVersionChange: (profileId, change) =>
      reply(() => {
        const profile = find(profileId);
        const next = structuredClone(profile.mods);
        if (change.kind === 'set') {
          for (const m of next) if (m.modId === change.modId) m.versionId = change.versionId;
        } else {
          const old = savedMods(profile, change.snapshotId);
          if (!change.modId) next.splice(0, next.length, ...old);
          for (const m of next)
            m.versionId = old.find((o) => o.modId === m.modId)?.versionId ?? m.versionId;
        }
        nextChange = { id: `plan-${nextId++}`, profileId, mods: next };
        const side = (list: Profile['mods'], id: Id) => {
          const m = list.find((x) => x.modId === id);
          return m
            ? {
                label: versionOf(m.versionId)?.label ?? '',
                enabled: m.enabled,
                dependencies: mods.find((x) => x.id === id)?.dependencies.map((d) => d.name) ?? [],
              }
            : null;
        };
        const ids = [...new Set([...next, ...profile.mods].map((m) => m.modId))];
        return {
          id: nextChange.id,
          mods: ids.flatMap((modId) => {
            const [before, after] = [side(profile.mods, modId), side(next, modId)];
            if (JSON.stringify(before) === JSON.stringify(after)) return [];
            const files = mods.find((m) => m.id === modId)?.files ?? [];
            const changed = before && after && before.label !== after.label;
            return {
              modId,
              base: false,
              before,
              after,
              files: changed
                ? {
                    changed: names(files.slice(0, 2)),
                    added: names(files.slice(2)),
                    removed: names([]),
                  }
                : null,
            };
          }),
          other: [],
          orderChanged:
            next.length === profile.mods.length &&
            next.some((m, i) => m.modId !== profile.mods[i].modId) &&
            next.every((m) => profile.mods.some((x) => x.modId === m.modId)),
          settingsChanged: false,
          gameChanged: false,
          checks: collisions(modsOf({ ...profile, mods: next }, true)).map((issue) => ({
            ...issue,
            severity: 'warning' as const,
          })),
          blocked: false,
        };
      }),
    applyVersionChange: (profileId, planId) =>
      reply(() => {
        if (nextChange?.id !== planId || nextChange.profileId !== profileId)
          throw new BackendError('PLAN_EXPIRED', planId, 'План устарел', 'Откройте его ещё раз');
        const profile = find(profileId);
        const before = profile.mods;
        profile.mods = nextChange.mods;
        nextChange = null;
        touch(profile, 'mods-changed');
        saved[profile.history[0].id] = before;
        return [];
      }),
    verifyModVersion: (id) => reply(() => integrityOf(damaged.has(id))),
    repairModVersion: (id) => reply(() => void damaged.delete(id)),
    planVersionRemoval: (id) =>
      reply(() => {
        const uses = (list: Profile['mods']) => list.some((m) => m.versionId === id);
        const used = profiles.filter((p) => uses(p.mods) || p.overhaul?.versionId === id);
        const snapshots = profiles.flatMap((p) =>
          p.history
            .filter((s) => s.reason !== 'created' && uses(savedMods(p, s.id)))
            .map((s) => ({ id: s.id, profileId: p.id, createdAt: s.createdAt })),
        );
        const removable = !used.length && !snapshots.length;
        nextRemoval = { id: `removal-${nextId++}`, versionId: id };
        return {
          id: nextRemoval.id,
          removable,
          profiles: used.map((p) => p.id),
          snapshots,
          sessions: [],
          sizeBytes: 3.4 * MB,
          fileCount: 2,
          files: removable
            ? { ...integrityOf(false), intact: false, extra: names(['package/menu/заметки.txt']) }
            : null,
          impact: dependents(
            mods.filter((m) => m.versions.length === 1),
            mods.find((m) => m.versions.length === 1 && m.versions[0].id === id)?.id,
          ),
        };
      }),
    removeModVersion: (planId) =>
      reply(() => {
        if (nextRemoval?.id !== planId)
          throw new BackendError('PLAN_EXPIRED', planId, 'План устарел', 'Откройте его ещё раз');
        const { versionId: gone } = nextRemoval;
        nextRemoval = null;
        mods = mods.flatMap((m) => {
          const versions = m.versions.filter((v) => v.id !== gone);
          return versions.length ? { ...m, versions, version: versions[0].label } : [];
        });
        return null;
      }),
    planSnapshotRemoval: (profileId, snapshotId) =>
      reply(() => {
        const profile = find(profileId);
        const snapshot = profile.history.find((s) => s.id === snapshotId);
        if (!snapshot) throw new BackendError('NOT_FOUND', `snapshot ${snapshotId}`);
        const busy = sessions.find(
          (s) => s.profileId === profileId || s.installationId === profile.installationId,
        );
        if (busy) {
          const recovery = busy.status === 'recovery_required';
          return {
            id: `snap-blocked-${nextId++}`,
            removable: false,
            blocker: {
              id: recovery ? 'RECOVERY_REQUIRED:0' : 'PROFILE_IN_SESSION:0',
              code: recovery ? 'RECOVERY_REQUIRED' : 'PROFILE_IN_SESSION',
              severity: 'blocker' as const,
              modIds: [],
              subject: '',
              message: recovery
                ? 'Сначала завершите восстановление после сбоя'
                : 'Профиль занят незавершённой сессией',
              fix: recovery
                ? 'Перейдите на экран восстановления и завершите прошлую сессию'
                : 'Закройте игру и дождитесь завершения сессии',
            },
            freedVersions: [],
            freedBytes: 0,
          };
        }
        if (isCurrentSnap(profile, snapshot)) {
          return {
            id: `snap-current-${nextId++}`,
            removable: false,
            blocker: {
              id: 'SNAPSHOT_IS_CURRENT:0',
              code: 'SNAPSHOT_IS_CURRENT',
              severity: 'blocker' as const,
              modIds: [],
              subject: '',
              message: 'Нельзя удалить снимок текущей сборки',
              fix: 'Этот снимок совпадает с нынешним состоянием профиля',
            },
            freedVersions: [],
            freedBytes: 0,
          };
        }
        const entries = snapshot.reason === 'created' ? [] : savedMods(profile, snapshotId);
        const freedVersions: FreedVersion[] = [];
        for (const item of entries) {
          const uses = (list: Profile['mods']) => list.some((m) => m.versionId === item.versionId);
          const inProfile = profiles.some(
            (p) => uses(p.mods) || p.overhaul?.versionId === item.versionId,
          );
          const inOtherSnap = profiles.some((p) =>
            p.history.some(
              (s) => s.id !== snapshotId && s.reason !== 'created' && uses(savedMods(p, s.id)),
            ),
          );
          if (!inProfile && !inOtherSnap) {
            const mod = mods.find((m) => m.id === item.modId);
            const ver = versionOf(item.versionId);
            if (mod && ver) {
              freedVersions.push({
                modId: mod.id,
                versionId: ver.id,
                name: mod.name,
                label: ver.label,
                sizeBytes: mod.sizeBytes ?? Math.round(3.4 * MB),
              });
            }
          }
        }
        const freedBytes = freedVersions.reduce((sum, v) => sum + v.sizeBytes, 0);
        const id = `snap-removal-${nextId++}`;
        nextSnapshotRemoval = { id, profileId, snapshotId, freedVersions, freedBytes };
        return { id, removable: true, blocker: null, freedVersions, freedBytes };
      }),
    removeSnapshot: (planId) =>
      reply(() => {
        if (nextSnapshotRemoval?.id !== planId)
          throw new BackendError('PLAN_EXPIRED', planId, 'План устарел', 'Откройте его ещё раз');
        const { profileId, snapshotId, freedVersions, freedBytes } = nextSnapshotRemoval;
        nextSnapshotRemoval = null;
        const profile = find(profileId);
        profile.history = profile.history.filter((s) => s.id !== snapshotId);
        delete saved[snapshotId];
        return { freedVersions, freedBytes, stuck: null };
      }),
    listLeftovers: () => reply(() => leftovers),
    removeLeftover: (id) =>
      reply(() => {
        leftovers = leftovers.filter((x) => x.id !== id);
      }),
    previewReport: () => reply(() => ({ id: 'report', text: demoReport })),
    // Файл в браузере не пишется: системного диалога здесь нет.
    saveReport: () => reply(() => false),
    getEngine: () =>
      reply(() => ({
        id: 'engine',
        version: '0.14.0',
        supported: true,
        installed: false,
        url: 'https://github.com/garyttierney/me3/releases/download/v0.14.0/me3-linux-amd64.tar.gz',
        sizeBytes: 11_599_276,
        sha256: '0284fe3e7b223f3f8d7cfbd6011915f3916375e94f417dc266613a10adcfba17',
        folder: '/demo/runekeeper/tools/me3/0.14.0/linux-amd64',
      })),
    installEngine: (_, onprogress) => work('downloading', onprogress),
    preflight: ({ profileId, accountRef, confirmFirstCopy }) =>
      reply(() => {
        // У копии безопасного режима своего профиля в демо нет.
        const copyOf = runs.find((c) => c.copyProfileId === profileId)?.sourceProfileId;
        const profile = find(copyOf ?? profileId);
        const ask = (code: string): Issue => ({
          id: code,
          code,
          severity: 'blocker',
          modIds: [],
          subject: '',
        });
        const base = manifestOf(profile);
        if (base) return { checks: base.issues, plan: null };
        const checks: Issue[] = [
          {
            id: 'steam',
            code: 'STEAM_NOT_RUNNING',
            severity: 'warning',
            modIds: [],
            subject: '',
            message: 'Steam не запущен',
            fix: 'Запустите Steam и войдите в аккаунт',
          },
        ];
        if (!accountRef) checks.push(ask('ACCOUNT_NOT_SELECTED'));
        else if (!confirmFirstCopy && profile.separateSave)
          checks.push(ask('FIRST_COPY_CONFIRMATION'));
        return {
          checks,
          plan: checks.some((c) => c.severity === 'blocker')
            ? null
            : {
                mode: profile.separateSave ? ('modded' as const) : ('vanilla' as const),
                program: '/demo/runekeeper/tools/me3/bin/me3',
                argv: ['launch', '--game', 'eldenring'],
                saveName: 'rk-demo.sl2',
                backsUpSave: true,
                copiesVanillaSave: profile.separateSave,
                copiesProfileSave: null,
              },
        };
      }),
    startSession: () =>
      Promise.reject(
        new BackendError('DEMO_ONLY', 'demo', t.launch.demo.title, t.launch.demo.body),
      ),
    listOwnProxies: () => reply(() => ownProxies),
    pickOwnProxy: (kind) =>
      reply(() => ({
        id: `pick-${nextId++}`,
        name: { dll: 'dxgi.dll', file: 'effects.ini', folder: 'effects' }[kind],
        folder: kind === 'folder',
        files: kind === 'folder' ? 12 : 1,
        sizeBytes: MB,
        target: kind === 'dll' ? 'dxgi.dll' : null,
        peX64: kind === 'dll',
      })),
    saveOwnProxy: (input) =>
      reply(() => {
        const old = ownProxies.find((x) => x.id === input.id);
        const id = old?.id ?? `own-${nextId++}`;
        const next = {
          ...(old ?? { ...demoProxies([])[0], files: [] }),
          id,
          title: input.title,
          target: input.target,
          loadOrder: input.loadOrder,
        };
        ownProxies = old ? ownProxies.map((x) => (x === old ? next : x)) : [...ownProxies, next];
        return id;
      }),
    resolveOwnProxy: (id) =>
      reply(() => {
        ownProxies = ownProxies.map((x) => (x.id === id ? { ...x, changes: null } : x));
      }),
    removeOwnProxy: (id) =>
      reply(() => {
        ownProxies = ownProxies.filter((x) => x.id !== id);
      }),
    setOwnProxy: ({ id, profileId, enabled }) =>
      reply(() => {
        const target = ownProxies.find((x) => x.id === id)?.target;
        ownProxies = ownProxies.map((x) => {
          if (x.target !== target) return x;
          const rest = x.profiles.filter((p) => p !== profileId);
          return { ...x, profiles: x.id === id && enabled ? [...rest, profileId] : rest };
        });
      }),
    listSessions: () => reply(() => sessions),
    recoverSession: () => reply(() => ({ finished: [], issues: [] })),
    leaveSessionFiles: (id) =>
      reply(() => {
        sessions = sessions.filter((s) => s.id !== id);
      }),
    resetProxySettings: () => reply(() => {}),
    closeSession: (id) =>
      reply(() => {
        sessions = sessions.filter((s) => s.id !== id);
      }),
    keepSession: (id) =>
      reply(() => {
        sessions = sessions.map((s) =>
          s.id === id ? { ...s, closing: { state: 'kept', at: 0 } } : s,
        );
      }),
    dismissSession: (id) =>
      reply(() => {
        sessions = sessions.filter((s) => s.id !== id);
      }),
    getSessionLog: () => reply(() => null),
    listAccounts: () =>
      reply(() => ({
        lastUsed: null,
        accounts: blank
          ? []
          : [
              { id: 'a', modifiedAt: ago(3), hasOwnSave: false, hasVanillaSave: true },
              { id: 'b', modifiedAt: null, hasOwnSave: false, hasVanillaSave: false },
            ],
      })),
    listBackups: () => reply(() => backups),
    createBackup: (profileId) =>
      reply(() => {
        const id = `backup-${nextId++}`;
        backups = [
          {
            id,
            profileId,
            profileName: find(profileId).name,
            orphaned: false,
            vanilla: false,
            createdAt: new Date().toISOString(),
            sizeBytes: 27.4 * MB,
            pinned: false,
            label: null,
          },
          ...backups,
        ];
        return id;
      }),
    verifyBackup: () => reply(() => undefined),
    pinBackup: (id, pinned, label) =>
      reply(() => {
        backups = backups.map((b) => (b.id === id ? { ...b, pinned, label } : b));
      }),
    restoreBackup: () => reply(() => []),
    planRetention: () =>
      reply(() => {
        const extra = backups.filter(
          (b) =>
            !b.pinned &&
            backups.filter((o) => !o.pinned && o.profileId === b.profileId).indexOf(b) >=
              settings.backupLimit,
        );
        return {
          ids: extra.map((b) => b.id),
          sizeBytes: extra.reduce((sum, b) => sum + b.sizeBytes, 0),
        };
      }),
    removeBackups: (ids) =>
      reply(() => {
        const left = backups.filter((b) => b.pinned || !ids.includes(b.id));
        const removed = backups.length - left.length;
        backups = left;
        return removed;
      }),
    pickOverhaul: () => reply(() => source.id),
    async inspectOverhaul(_, onprogress) {
      await work('hashing', onprogress);
      await work('extracting', onprogress);
      return reply(() => source);
    },
    listOverhaulFolder: (_, folder) =>
      reply(() => sourceTree[folder] ?? { folders: [], files: [], total: 0 }),
    reviewOverhaul: (_, choice) =>
      reply(() => {
        sourceVersion = choice.version;
        draftPlan = null;
        return sourceReview;
      }),
    planOverhaul: (_, request) =>
      reply(() => (draftPlan = demoManifest(request, sourceVersion, []))),
    confirmOverhaul: (_, { modName, profileName, saveRecipe }) =>
      reply(() => {
        if (!draftPlan) throw new BackendError('OVERHAUL_PLAN_REQUIRED', 'demo');
        const modId = `overhaul-${nextId++}`;
        const base = picked(modId, modName, sourceVersion, { package_root: '', native_root: null });
        base.kind = 'overhaul';
        base.versions[0].managed = true;
        mods = [...mods, { ...base, sizeBytes: source.sizeBytes, files: ['regulation.bin'] }];
        const id = `profile-${nextId++}`;
        const profile: Profile = {
          id,
          name: profileName,
          template: 'overhaul',
          cover: templateCover.overhaul,
          installationId: 'inst-steam',
          runtimeId: 'rt-proton',
          engineVersion: ENGINE,
          separateSave: false,
          overhaul: { modId, versionId: base.versions[0].id, launchStrategy: 'import_only' },
          mods: [],
          updatedAt: '',
          history: [],
        };
        touch(profile, 'created');
        profiles.push(profile);
        manifests[id] = draftPlan;
        activeId ??= id;
        return {
          profileId: id,
          modId,
          versionId: base.versions[0].id,
          reused: false,
          recipeSaved: saveRecipe,
          notices: [],
        };
      }),
    discardOverhaul: async () => {
      cancelled = true;
    },
    createOverhaulProfile: ({ modId, versionId, ...input }) =>
      reply(() => {
        const profile: Profile = {
          ...input,
          id: `profile-${nextId++}`,
          template: 'overhaul',
          cover: templateCover.overhaul,
          engineVersion: ENGINE,
          separateSave: false,
          overhaul: { modId, versionId, launchStrategy: 'import_only' },
          mods: [],
          updatedAt: '',
          history: [],
        };
        touch(profile, 'created');
        profiles.push(profile);
        activeId ??= profile.id;
        return profile.id;
      }),
    getOverhaul: (profileId) => reply(() => manifestOf(find(profileId))),
    configureOverhaul: (profileId, overrides) =>
      reply(() => {
        const profile = find(profileId);
        const old = manifestOf(profile)!;
        const next = demoManifest(
          { ...old, overrides, installationId: '', runtimeId: '' },
          old.version,
          [profile.overhaul!.modId],
        );
        touch(profile, 'settings-changed');
        manifests[profileId] = { ...old, settings: next.settings };
        return { changed: true, kept: false };
      }),
    pickRecipe: () => reply(() => recipe),
    saveRecipe: () =>
      reply(() => ({
        id: recipe.id,
        name: recipe.name,
        version: recipe.version,
        recipeVersion: recipe.recipeVersion,
        origin: 'user' as const,
      })),
    compareBases: (profileId, version) =>
      reply(() => {
        const ours = mods.filter((m) => m.id === find(profileId).overhaul?.modId);
        const other = mods.filter((m) => m.versions.some((v) => v.id === version));
        return collisions([...ours, ...other]);
      }),
    classifyMod: (modId, kind) =>
      reply(() => {
        const old = mods.find((m) => m.id === modId)?.kind;
        const used = profiles.some((p) => p.mods.some((m) => m.modId === modId));
        if (old === 'overhaul' || (kind === 'overhaul' && used))
          throw new BackendError('OVERHAUL_BASE_CONFLICT', modId);
        mods = mods.map((m) => (m.id === modId ? { ...m, kind } : m));
      }),
    setAddonTarget: (version, addonTarget) =>
      reply(() => {
        mods = mods.map((m) => ({
          ...m,
          versions: m.versions.map((v) => (v.id === version ? { ...v, addonTarget } : v)),
        }));
      }),
    resolveDependencies: (profileId) =>
      reply(() => {
        const profile = find(profileId);
        const active = modsOf(profile, true);
        const steps: DependencyStep[] = [];
        const missing: Issue[] = [];
        for (const mod of active)
          for (const d of mod.dependencies) {
            if (!needs(d.relation) || active.some((m) => m.id === d.modId)) continue;
            const installed = mods.find((m) => m.id === d.modId && m.installed);
            if (d.relation === 'required' && installed)
              steps.push(
                profile.mods.some((m) => m.modId === installed.id)
                  ? { kind: 'enable', modId: installed.id }
                  : { kind: 'add', modId: installed.id, versionId: installed.versions[0].id },
              );
            else
              missing.push({
                id: `dep:${mod.id}:${d.name}`,
                code: 'MISSING_DEPENDENCY',
                severity: d.relation === 'required' ? 'blocker' : 'warning',
                modIds: [mod.id],
                subject: d.name,
              });
          }
        const order = profile.mods.map((m) => m.modId);
        const wanted = [...order];
        for (const mod of active)
          for (const d of mod.dependencies) {
            const [from, to] = [wanted.indexOf(mod.id), wanted.indexOf(d.modId ?? '')];
            if (d.relation !== 'load_after' || to < from) continue;
            wanted.splice(to, 0, ...wanted.splice(from, 1));
          }
        if (wanted.join() !== order.join()) steps.push({ kind: 'reorder', modIds: wanted });
        return { steps, missing, conflicts: [], cycles: [], unknown: [] };
      }),
    disableImpact: (profileId, modId) =>
      reply(() => dependents(modsOf(find(profileId), true), modId)),
    addDependency: (version, item) => reply(() => link(version, item, true)),
    removeDependency: (version, item) => reply(() => link(version, item, false)),
    listSafeModes: () => reply(() => runs),
    startSafeMode: (profileId) =>
      reply(() => {
        const profile = find(profileId);
        const enabled = modsOf(profile, true).map((m) => m.id);
        const run: SafeMode = {
          id: `check-${nextId++}`,
          sourceProfileId: profileId,
          copyProfileId: `copy-${nextId++}`,
          closing: false,
          step: { stage: 'all_mods', enabled, disabled: [] },
          outcome: null,
          trials: [],
          name: profile.name,
          installationId: profile.installationId,
          overhaul: profile.overhaul,
          mods: profile.mods.map((m) => m.modId),
          launched: false,
        };
        runs = [...runs, run];
        return run;
      }),
    // Игра в браузере не запускается, поэтому и поиск дальше первого шага не идёт.
    rateSafeMode: () =>
      Promise.reject(
        new BackendError('DEMO_ONLY', 'demo', t.launch.demo.title, t.launch.demo.body),
      ),
    setSafeModeGroup: (id, modIds) =>
      reply(() => {
        const run = runs.find((c) => c.id === id)!;
        const all = run.step ? [...run.step.enabled, ...run.step.disabled] : run.mods;
        run.step = {
          stage: modIds.length ? 'custom' : 'all_mods',
          enabled: all.filter((x) => !modIds.includes(x)),
          disabled: modIds,
        };
        return run;
      }),
    finishSafeMode: (id) =>
      reply(() => {
        runs = runs.filter((c) => c.id !== id);
      }),
    getAgentAccess: () =>
      reply(() => ({
        access: agentAccess,
        claude: "claude mcp add --scope user runekeeper -- '/demo/Runekeeper.AppImage' mcp",
        codex: "codex mcp add runekeeper -- '/demo/Runekeeper.AppImage' mcp",
        log: agentAccess.enabled
          ? [
              { tool: 'execute_plan', subject: 'Запустить игру', code: 'CONSENT_REQUIRED' },
              { tool: 'set_mod_enabled', subject: 'Большой ребаланс', code: null },
              { tool: 'overview', subject: '', code: null },
            ].map((entry, id) => ({ ...entry, id, at: Date.now() / 1000 - id * 60 }))
          : [],
      })),
    setAgentAccess: (access) =>
      reply(() => {
        agentAccess = access;
      }),
    agentState: () => reply(() => ({ token: '', requests: agentRequests })),
    answerAgent: (id) =>
      reply(() => {
        agentRequests = agentRequests.filter((r) => r.id !== id);
      }),
    listDownloads: () => reply(() => (blank ? [] : downloads)),
    onChanged: () => {},
    onSession: () => {},
  };
}
