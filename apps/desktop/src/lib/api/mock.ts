import { version } from '../../../package.json';
import {
  BackendError,
  type Backend,
  type Check,
  type Cover,
  type Download,
  type Feature,
  type Id,
  type Installation,
  type Issue,
  type Mod,
  type Profile,
  type Runtime,
  type SaveBackup,
  type Settings,
  type Snapshot,
  type Template,
} from './types';

/** Состояния, которые можно открыть адресом ?demo=… или из Настроек. */
export const scenarios = ['default', 'empty', 'first-run', 'loading', 'error'] as const;
export type Scenario = (typeof scenarios)[number];

export function scenarioFromUrl(search: string): Scenario {
  const value = new URLSearchParams(search).get('demo');
  return scenarios.find((s) => s === value) ?? 'default';
}

const ago = (hours: number) => new Date(Date.now() - hours * 3_600_000).toISOString();
const MB = 1024 ** 2;
const GAME = '1.16.1';
const ENGINE = '0.9.0';

const features: Feature[] = [
  'install',
  'launch',
  'saves',
  'filePicker',
  'engine',
  'logs',
  'rollback',
  'safeMode',
  'report',
  'nexus',
  'github',
  'downloads',
  'packs',
  'compare',
  'modConfig',
  'english',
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

const runtimes: Runtime[] = [
  {
    id: 'rt-proton',
    kind: 'steam_proton',
    name: 'Steam Proton',
    version: '9.0',
    status: 'supported',
  },
  {
    id: 'rt-wine',
    kind: 'wine_custom',
    name: 'Wine (свой префикс)',
    version: '10.0',
    status: 'experimental',
  },
];

const mods: Mod[] = [
  {
    id: 'seamless-coop',
    name: 'Seamless Co-op',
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
    files: ['SeamlessCoop/ersc.dll', 'SeamlessCoop/ersc_settings.ini'],
    sizeBytes: 18.4 * MB,
    downloads: 4_200_000,
    updatedAt: ago(24 * 20),
    installed: true,
  },
  {
    id: 'reforged',
    name: 'Elden Ring Reforged',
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
    dependencies: [{ name: 'Reforged Audio Pack', modId: null, relation: 'optional' }],
    files: ['regulation.bin', 'event/common.emevd.dcx', 'msg/engus/item.msgbnd.dcx'],
    sizeBytes: 1331 * MB,
    downloads: 2_100_000,
    updatedAt: ago(24 * 27),
    installed: true,
  },
  {
    id: 'convergence',
    name: 'The Convergence',
    summary: 'Крупный контент-мод: новые классы, магия, локации и боссы.',
    description:
      'Полная переработка классов, оружия и заклинаний. Рассчитан на отдельный профиль и новое прохождение.',
    author: 'Автор-пример В',
    source: 'nexus',
    version: '2.2.1',
    gameVersion: GAME,
    compatibility: 'compatible',
    categories: ['content', 'gameplay'],
    cover: 'moonlit',
    dependencies: [],
    files: ['regulation.bin', 'chr/c0000.anibnd.dcx', 'map/m60/m60_42_36_00.msb.dcx'],
    sizeBytes: 4915 * MB,
    downloads: 1_600_000,
    updatedAt: ago(24 * 35),
    installed: true,
  },
  {
    id: 'optiscaler',
    name: 'OptiScaler',
    summary: 'Апскейлинг DLSS, FSR и XeSS, генерация кадров и настройки графики.',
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
    files: ['dxgi.dll', 'OptiScaler.ini'],
    sizeBytes: 12.7 * MB,
    downloads: 1_300_000,
    updatedAt: ago(24 * 22),
    installed: false,
  },
  {
    id: 'randomizer',
    name: 'Item and Enemy Randomizer',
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
    id: 'goblin-map',
    name: 'Map for Goblins',
    summary: 'Отмечает на карте предметы, боссов и квестовых персонажей.',
    description: 'Добавляет значки на карту мира. Заменяет файл карты в интерфейсе.',
    author: 'Автор-пример Ж',
    source: 'nexus',
    version: '1.4.3',
    gameVersion: GAME,
    compatibility: 'compatible',
    categories: ['interface', 'tools'],
    cover: 'wanderer',
    dependencies: [],
    files: ['menu/02_120_worldmap.gfx', 'map/goblin_icons.param'],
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
];

const templateCover: Record<Template, Cover> = {
  empty: 'wanderer',
  vanilla: 'citadel',
  performance: 'ashen',
  coop: 'radiance',
  overhaul: 'ember',
};

const snap = (id: string, hours: number, reason: Snapshot['reason'], modCount: number) => ({
  id,
  createdAt: ago(hours),
  reason,
  modCount,
});

function demoProfiles(): Profile[] {
  const base = { installationId: 'inst-steam', runtimeId: 'rt-proton', engineVersion: ENGINE };
  const on = (...ids: Id[]) => ids.map((modId) => ({ modId, enabled: true }));
  return [
    {
      ...base,
      id: 'seamless',
      name: 'Seamless Adventure',
      template: 'coop',
      cover: 'radiance',
      separateSave: true,
      mods: [
        ...on('seamless-coop', 'reforged', 'goblin-map', 'ui-tweaks', 'performance'),
        { modId: 'community-fixes', enabled: false },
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
      id: 'overhaul',
      name: 'Overhaul',
      template: 'overhaul',
      cover: 'ember',
      separateSave: true,
      mods: on('convergence', 'reforged', 'goblin-map', 'ui-tweaks'),
      updatedAt: ago(200),
      history: [snap('s6', 200, 'created', 4)],
    },
  ];
}

const backups: SaveBackup[] = [
  ['b1', 'seamless', 2, 27.4, false, null],
  ['b2', 'seamless', 26, 27.4, true, 'Перед Маленией'],
  ['b3', 'seamless', 74, 27.3, false, null],
  ['b4', 'vanilla', 61, 26.9, false, null],
  ['b5', 'performance', 121, 26.9, false, null],
].map(([id, profileId, hours, size, pinned, label]) => ({
  id: id as string,
  profileId: profileId as string,
  createdAt: ago(hours as number),
  sizeBytes: (size as number) * MB,
  pinned: pinned as boolean,
  label: label as string | null,
  verified: id !== 'b5',
}));

const downloads: Download[] = [
  {
    id: 'd1',
    modId: 'optiscaler',
    status: 'active',
    receivedBytes: 8.1 * MB,
    totalBytes: 12.7 * MB,
    error: null,
  },
  {
    id: 'd2',
    modId: 'randomizer',
    status: 'queued',
    receivedBytes: 0,
    totalBytes: 36.1 * MB,
    error: null,
  },
  {
    id: 'd3',
    modId: 'convergence',
    status: 'failed',
    receivedBytes: 1210 * MB,
    totalBytes: 4915 * MB,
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
function collisions(active: Mod[]): Issue[] {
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

export function createMockBackend(scenario: Scenario = 'default', delayMs = 120): Backend {
  const blank = scenario === 'first-run' || scenario === 'empty';
  let profiles = blank ? [] : demoProfiles();
  let activeId: Id | null = profiles[0]?.id ?? null;
  let known = scenario === 'first-run' ? [] : installations;
  let nextId = 1;
  let settings: Settings = {
    libraryPath: '/demo/runekeeper',
    engineVersion: ENGINE,
    backupLimit: 10,
  };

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
    });
  };
  const modsOf = (profile: Profile, enabledOnly: boolean) =>
    profile.mods
      .filter((m) => m.enabled || !enabledOnly)
      .flatMap((m) => mods.find((mod) => mod.id === m.modId) ?? []);

  return {
    getAppInfo: async () => ({
      demo: true,
      version,
      platform: /Windows/.test(navigator.userAgent) ? 'Windows' : 'Linux',
      capabilities: Object.fromEntries(features.map((f) => [f, false])) as Record<Feature, boolean>,
    }),
    getSettings: () => reply(() => settings),
    updateSettings: (patch) =>
      reply(() => {
        settings = { ...settings, ...patch };
      }),
    listInstallations: () => reply(() => known),
    discoverInstallations: () => reply(() => (known = installations)),
    listRuntimes: () => reply(() => runtimes),
    listProfiles: () => reply(() => ({ profiles, activeId })),
    createProfile: (input) =>
      reply(() => {
        const profile: Profile = {
          ...input,
          id: `profile-${nextId++}`,
          cover: templateCover[input.template],
          engineVersion: ENGINE,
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
    listMods: () => reply(() => (blank ? mods.map((mod) => ({ ...mod, installed: false })) : mods)),
    previewInstall: (modId, profileId) =>
      reply(() => {
        const mod = mods.find((m) => m.id === modId);
        if (!mod) throw new BackendError('NOT_FOUND', `mod ${modId}`);
        const others = modsOf(find(profileId), true).filter((m) => m.id !== modId);
        return {
          modId,
          profileId,
          items: [
            ...mod.files.map((file) => ({
              source: file,
              role: roleOf(file),
              target: roleOf(file) === 'proxy' ? null : `mods/${mod.id}/${mod.version}/${file}`,
            })),
            { source: 'README.txt', role: 'readme' as const, target: null },
          ],
          collisions: collisions([...others, mod]).filter((i) => i.modIds.includes(modId)),
        };
      }),
    analyzeProfile: (profileId) =>
      reply(() => {
        const profile = find(profileId);
        const active = modsOf(profile, true);
        const missing: Issue[] = active.flatMap((mod) =>
          mod.dependencies
            .filter((d) => d.relation !== 'incompatible' && !active.some((m) => m.id === d.modId))
            .map((d) => ({
              id: `dep:${mod.id}:${d.name}`,
              code: 'MISSING_DEPENDENCY' as const,
              severity: d.relation === 'required' ? ('blocker' as const) : ('warning' as const),
              modIds: [mod.id],
              subject: d.name,
            })),
        );
        const files = collisions(active);
        const saves: Issue[] =
          profile.separateSave || !active.length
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
        const worst = (issues: Issue[]) =>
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
        return [
          ok('game', installations.find((i) => i.id === profile.installationId)?.gameVersion),
          ok('engine', profile.engineVersion),
          ok('runtime', runtime ? `${runtime.name} ${runtime.version}` : null),
          { id: 'dependencies', severity: worst(missing), value: null, issues: missing },
          { id: 'conflicts', severity: worst(files), value: null, issues: files },
          { id: 'saves', severity: worst(saves), value: null, issues: saves },
          ok('folder'),
        ] satisfies Check[];
      }),
    listBackups: () => reply(() => (blank ? [] : backups)),
    listDownloads: () => reply(() => (blank ? [] : downloads)),
  };
}
