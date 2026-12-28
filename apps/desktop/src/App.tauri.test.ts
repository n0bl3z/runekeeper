import type { InvokeArgs } from '@tauri-apps/api/core';
import { emit } from '@tauri-apps/api/event';
import { clearMocks, mockIPC } from '@tauri-apps/api/mocks';
import { afterEach, beforeAll, beforeEach, expect, test, vi } from 'vitest';
import { t } from './lib/i18n';
import { polyfillDom } from './test-dom';

/** Интерфейс приложения поверх ответов команд Tauri: форма ответов — как в views.rs. */
type Handler = (args: Record<string, unknown>) => unknown;
const failure = (code: string, message = 'Сообщение ядра', fix = 'Совет ядра') => ({
  code,
  severity: 'BLOCKER',
  message,
  detail: `подробность ${code}`,
  fix,
});
const fail = (code: string, message?: string, fix?: string) => () => {
  throw failure(code, message, fix);
};

let commands: Record<string, Handler>;
let calls: [string, unknown][];
let App: typeof import('./App.svelte').default;
let svelte: typeof import('svelte');
let app: Record<string, unknown> | undefined;

const version = {
  id: 'v1',
  label: '1.0',
  managed: false,
  folder: false,
  addonTarget: null,
  sourceFile: 'mod.zip',
  installedAt: 1_766_880_000,
  compatibility: 'unknown',
  dependencies: [],
};
const profile = {
  id: 'p1',
  name: 'Основной',
  template: 'coop',
  cover: null,
  installationId: 'g1',
  runtimeId: 'r1',
  engineVersion: null,
  separateSave: true,
  overhaul: null,
  mods: [{ modId: 'm1', versionId: 'v1', enabled: true }],
  updatedAt: '2026-12-28T00:00:00Z',
  history: [],
};
const conflict = {
  id: 'MERGE_REQUIRED:0',
  code: 'MERGE_REQUIRED',
  severity: 'blocker',
  modIds: ['m1'],
  subject: 'regulation.bin',
  fileCount: 1,
  message: 'Сообщение',
  fix: 'Совет',
};

beforeAll(() => {
  polyfillDom();
  Object.assign(globalThis, { isTauri: true });
});
beforeEach(async () => {
  // Состояние приложения живёт в модуле, а подписка на события — в подменённом IPC.
  vi.resetModules();
  svelte = await import('svelte');
  App = (await import('./App.svelte')).default;
  calls = [];
  location.hash = '#/home';
  commands = {
    get_app_info: () => ({
      version: '0.1.0',
      platform: 'Linux',
      features: [
        'install',
        'filePicker',
        'launch',
        'saves',
        'engine',
        'logs',
        'folderImport',
        'snapshotRemoval',
      ],
      recovered: 0,
      notices: [],
      finished: [],
    }),
    get_settings: () => ({ libraryPath: '/data', engineVersion: null, backupLimit: 10 }),
    list_installations: () => [
      {
        id: 'g1',
        name: 'ELDEN RING',
        source: 'steam',
        path: '/game',
        exeVersion: '2.7.0.1',
        status: 'detected',
      },
    ],
    list_runtimes: () => [
      {
        id: 'r1',
        kind: 'steam_proton',
        name: 'Proton',
        version: null,
        prefix: null,
        status: 'detected',
      },
    ],
    list_profiles: () => ({ profiles: [profile], activeId: 'p1' }),
    list_mods: () => [
      {
        id: 'm1',
        name: 'Первый мод',
        author: null,
        source: 'local',
        kind: 'unknown',
        versions: [version],
      },
    ],
    analyze_profile: () => [
      { id: 'conflicts', severity: 'blocker', value: null, issues: [conflict] },
    ],
    discard_archive: () => null,
    get_session_log: () => null,
    list_sessions: () => [],
    list_safe_modes: () => [],
    disable_impact: () => [],
    resolve_dependencies: () => ({
      steps: [],
      missing: [],
      conflicts: [],
      cycles: [],
      unknown: [],
    }),
    list_backups: () => [],
    plan_retention: () => ({ ids: [], sizeBytes: 0 }),
    list_accounts: () => ({
      accounts: [
        { id: 'acct-1', modifiedAt: 1_766_880_000, hasOwnSave: false, hasVanillaSave: true },
      ],
      lastUsed: null,
    }),
  };
  mockIPC(
    (cmd, args?: InvokeArgs) => {
      calls.push([cmd, args]);
      const handler = commands[cmd];
      if (!handler) throw `нет команды ${cmd}`;
      return handler((args ?? {}) as Record<string, unknown>);
    },
    { shouldMockEvents: true },
  );
});
afterEach(async () => {
  if (app) void svelte.unmount(app);
  app = undefined;
  // Начатые чтения отписываются от событий: IPC им ещё нужен.
  await new Promise((done) => setTimeout(done, 20));
  clearMocks();
});

const open = () => (app = svelte.mount(App, { target: document.body }));
const text = () => document.body.textContent ?? '';
const see = (part: string) => vi.waitFor(() => expect(text()).toContain(part));
const button = (name: string) =>
  [...document.querySelectorAll('button')].find((b) => b.textContent?.includes(name))!;

test('повреждённая база показывает объяснение ядра, «Повторить» открывает приложение', async () => {
  const works = commands.get_app_info;
  commands.get_app_info = fail('DB_CORRUPT', 'База данных повреждена', 'Файл не изменён');
  open();
  await see('База данных повреждена');
  expect(text()).toContain('Файл не изменён');
  expect(text()).toContain('DB_CORRUPT: подробность DB_CORRUPT');
  expect(text()).not.toContain('Поход с друзьями');
  commands.get_app_info = works;
  button(t.common.retry).click();
  await see('Основной');
});

test('настоящие данные без плашки демо, закрытые функции остаются закрытыми', async () => {
  open();
  await see(t.home.blocked);
  expect(text()).not.toContain(t.shell.demo);
  expect(text()).toContain('EXE 2.7.0.1');
  expect(text()).toContain(`ME3 ${t.common.notSelected}`);
  location.hash = '#/saves';
  await see(t.saves.emptyTitle);
  expect(button(t.saves.create).getAttribute('aria-disabled')).toBeNull();
  location.hash = '#/settings';
  await see(t.settings.libraryPath);
  expect(button(t.settings.move).getAttribute('aria-disabled')).toBe('true');
  location.hash = '#/doctor/p1';
  await see(t.doctor.issues.MERGE_REQUIRED.title('regulation.bin'));
});

test('без профилей и установок открывается первый запуск, поиск в фоне обновляет список', async () => {
  const found = commands.list_installations;
  commands.list_installations = () => [];
  commands.list_profiles = () => ({ profiles: [], activeId: null });
  open();
  await see(t.welcome.gameTitle);
  commands.list_installations = found;
  await emit('installation/changed');
  await see('ELDEN RING (Steam)');
});

test('первый запуск открывается, даже если поиск нашёл игру раньше окна', async () => {
  commands.list_profiles = () => ({ profiles: [], activeId: null });
  open();
  await see(t.welcome.gameTitle);
  expect(text()).toContain('ELDEN RING (Steam)');
});

test('отказ ядра при изменении виден в уведомлении', async () => {
  commands.set_mod_enabled = fail(
    'VANILLA_HAS_MODS',
    'В профиле Vanilla включены моды',
    'Отключите',
  );
  location.hash = '#/profiles/p1';
  open();
  await see('Первый мод');
  document.querySelector<HTMLInputElement>('td.tick input')!.click();
  await see('В профиле Vanilla включены моды. Отключите');
  expect(calls).toContainEqual([
    'set_mod_enabled',
    { profileId: 'p1', modId: 'm1', enabled: false },
  ]);
});

test('импорт: ход проверки, пересечения, отказ и повтор, затем профиль', async () => {
  let inspected: (value: unknown) => void = () => {};
  commands.pick_archive = () => 'a1';
  commands.inspect_archive = () => new Promise((done) => (inspected = done));
  commands.preview_install = () => ({
    items: [{ source: 'regulation.bin', role: 'package', target: 'package/regulation.bin' }],
    counts: { package: 700 },
    total: 700,
    sizeBytes: 10,
    warnings: [],
    collisions: [conflict],
  });
  commands.install_mod = fail('ALREADY_EXISTS', 'У мода уже есть версия', 'Укажите другую');
  commands.set_profile_mod = () => null;
  location.hash = '#/browse';
  open();
  await see(t.browse.localTitle);
  button(t.browse.pick).click();
  await see(t.import.stages.hashing);
  await vi.waitFor(async () => {
    await emit('task/progress', { id: 'чужой', stage: 'extracting', done: 1, total: 2 });
    await emit('task/progress', { id: 'a1', stage: 'hashing', done: 512, total: 1024 });
    expect(document.querySelector('progress')?.value).toBe(512);
  });
  inspected({
    id: 'a1',
    suggestedName: 'Второй мод',
    sizeBytes: 10,
    format: 'zip',
    packageRoots: [''],
    nativeRoots: [''],
    recommended: { package_root: '', native_root: null },
    installed: [],
    optional: [{ path: 'old.log', role: 'log' }],
    split: null,
  });
  await see(t.install.more(699));
  expect(text()).toContain(t.import.collisionsHint);
  expect(text()).toContain(t.import.optional(1));

  button(t.import.confirm).click();
  await see('У мода уже есть версия. Укажите другую');
  await vi.waitFor(() => expect(button(t.import.confirm)).toBeDefined());
  commands.install_mod = () => ({ modId: 'm2', versionId: 'v2', alreadyInstalled: false });
  button(t.import.confirm).click();
  await see(t.import.added('Второй мод', 'Основной'));
  expect(calls.find(([cmd]) => cmd === 'install_mod')?.[1]).toMatchObject({
    id: 'a1',
    request: {
      layout: { package_root: '', native_root: null, service_files: [] },
      modId: null,
      name: 'Второй мод',
    },
  });
  expect(calls).toContainEqual([
    'set_profile_mod',
    { profileId: 'p1', modId: 'm2', versionId: 'v2' },
  ]);
  await vi.waitFor(() => expect(calls.some(([cmd]) => cmd === 'discard_archive')).toBe(true));
  expect(location.hash).toBe('#/profiles/p1');
});

test('папка с несколькими модами: перенос, загрузчик выключен, журнал возвращён, один вызов', async () => {
  const hint = (path: string, role: string) => ({ path, role });
  commands.pick_archive = () => 'a1';
  commands.inspect_archive = () => ({
    id: 'a1',
    suggestedName: 'mods',
    sizeBytes: 10,
    format: 'folder',
    packageRoots: [''],
    nativeRoots: [''],
    recommended: { package_root: null, native_root: '' },
    installed: [],
    optional: [hint('one.log', 'log'), hint('lua.dll', 'loader')],
    split: {
      mods: [
        { name: 'one', loader: false, files: [hint('one.dll', 'native'), hint('one.log', 'log')] },
        { name: 'two', loader: false, files: [hint('two.dll', 'native')] },
        { name: 'lua', loader: true, files: [hint('lua.dll', 'loader')] },
      ],
      loose: [hint('map.ini', 'config')],
    },
  });
  commands.preview_mods = () => [conflict];
  commands.install_mods = () => ({
    mods: [
      { modId: 'm2', versionId: 'v2', alreadyInstalled: false },
      { modId: 'm3', versionId: 'v3', alreadyInstalled: false },
    ],
    profileError: { code: 'PROFILE_IN_SESSION', message: 'Профиль занят', fix: 'Подождите' },
  });
  location.hash = '#/browse';
  open();
  await see(t.browse.localTitle);
  button(t.browse.pickFolder).click();
  await see(t.import.split.loose(1));
  expect(text()).toContain(t.import.loader);

  const pickOption = (combo: HTMLElement, match: { value?: string; text?: string }) => {
    combo.click();
    svelte.flushSync();
    const list = document.getElementById(combo.getAttribute('aria-controls') ?? '');
    const items = [...(list?.querySelectorAll<HTMLElement>('[role="option"]') ?? [])];
    const target = items.find((o) =>
      match.value !== undefined
        ? o.dataset.value === match.value
        : o.textContent?.includes(match.text ?? ''),
    );
    expect(target).toBeDefined();
    target!.click();
    svelte.flushSync();
  };
  const place = document.querySelector<HTMLElement>('dialog .loose [role="combobox"]')!;
  pickOption(place, { text: 'two' });
  await vi.waitFor(() => expect(text()).not.toContain(t.import.split.loose(1)));

  const optional = [...document.querySelectorAll('dialog details')].at(-1) as HTMLDetailsElement;
  optional.open = true;
  optional.dispatchEvent(new Event('toggle'));
  await vi.waitFor(() => expect(box(t.import.take('one.log'))).not.toBeNull());
  box(t.import.take('one.log'))!.click();
  await see('one.dll, one.log');

  button(t.import.split.confirm(2)).click();
  await see('но профиль не изменился. Профиль занят. Подождите');
  expect(calls.find(([cmd]) => cmd === 'install_mods')?.[1]).toMatchObject({
    id: 'a1',
    request: {
      mods: [
        { name: 'one', files: ['one.dll', 'one.log'] },
        { name: 'two', files: ['map.ini', 'two.dll'] },
      ],
      profileId: 'p1',
    },
  });
  expect(calls.some(([cmd]) => cmd === 'set_profile_mod')).toBe(false);
});

test('отмена системного диалога ничего не открывает', async () => {
  commands.pick_archive = () => null;
  location.hash = '#/browse';
  open();
  await see(t.browse.localTitle);
  button(t.browse.pick).click();
  await vi.waitFor(() => expect(calls.some(([cmd]) => cmd === 'pick_archive')).toBe(true));
  expect(document.querySelector('dialog')).toBeNull();
});

const issue = (code: string, severity = 'blocker', actions: string[] = []) => ({
  id: code,
  code,
  severity,
  modIds: [],
  subject: '',
  fileCount: 0,
  message: `Сообщение ${code}`,
  fix: `Совет ${code}`,
  actions,
});
const session = (status: string, extra = {}) => ({
  id: 's1',
  profileId: 'p1',
  installationId: 'g1',
  status,
  startedAt: 1_766_880_000,
  errorCode: null,
  needsRecovery: false,
  ...extra,
});
const box = (label: string) =>
  document.querySelector<HTMLInputElement>(`dialog [aria-label="${label}"]`);

test('старый журнал с кодом 0 показывает исключение и отделяет текущие загрузчики от вывода игры', async () => {
  commands.analyze_profile = () => [
    {
      id: 'folder',
      severity: 'warning',
      issues: [{ ...issue('GAME_DIR_MODIFIED'), subject: 'winmm.dll', severity: 'warning' }],
    },
  ];
  commands.get_session_log = () => ({
    session: session('completed'),
    lines: [],
    total: 0,
    exit: {
      early: true,
      exception: '0xC0000409',
      launcherExit: 0,
      loaders: null,
      recent: ['Host successfully attached'],
    },
  });
  open();
  await see(t.exit.early);
  expect(text()).toContain('0xC0000409');
  expect(text()).toContain(t.exit.launcher(0));
  expect(text()).toContain('Host successfully attached');
  expect(text()).toContain(t.exit.now('winmm.dll'));
  button(t.doctor.log).click();
  await see(t.log.noLines);
  expect(document.querySelector('dialog')?.textContent).toContain('0xC0000409');
  expect(document.querySelector('dialog')?.textContent).toContain(t.exit.now('winmm.dll'));
});

test('proxy: предпросмотр отдельно от согласия, запуск с хешем проверенного плана', async () => {
  commands.analyze_profile = () => [{ id: 'game', severity: 'ok', value: null, issues: [] }];
  commands.preflight = ({ request }) => {
    const preview = (request as Record<string, unknown>).modProxies === true;
    const proxy = {
      root: '/Game',
      confirmation: 'digest',
      files: [{ name: 'dxgi.dll', source: '/mods/dxgi.dll', sha256: '123', keepExisting: false }],
    };
    return {
      checks: preview ? [] : [{ ...issue('PROXY_NOT_LOADED'), severity: 'warning' }],
      plan: {
        mode: 'modded',
        program: '/me3',
        argv: [],
        saveName: 'rk.sl2',
        proxy: preview ? proxy : null,
      },
    };
  };
  commands.start_session = () => session('starting');
  open();
  await see(t.home.ready);
  button(t.home.play).click();
  await vi.waitFor(() => expect(box(t.launch.proxy)).not.toBeNull());
  expect(text()).not.toContain('dxgi.dll');
  box(t.launch.proxy)!.click();
  await see('dxgi.dll');
  expect(button(t.launch.run).disabled).toBe(true);
  box(t.launch.accept)!.click();
  await vi.waitFor(() => expect(button(t.launch.run).disabled).toBe(false));
  button(t.launch.run).click();
  await vi.waitFor(() =>
    expect(calls).toContainEqual([
      'start_session',
      { request: expect.objectContaining({ profileId: 'p1', proxy: 'digest' }) },
    ]),
  );
});

test('чужая DLL: запуск только после «Всё равно запустить», новый состав спрашивается снова', async () => {
  commands.analyze_profile = () => [{ id: 'game', severity: 'ok', value: null, issues: [] }];
  let confirmation = 'первый';
  commands.preflight = () => ({
    checks: [{ ...issue('GAME_DIR_MODIFIED'), severity: 'warning' }],
    plan: {
      mode: 'modded',
      program: '/me3',
      argv: [],
      saveName: 'rk.sl2',
      proxy: null,
      foreignDlls: { files: [['winmm.dll', '123']], confirmation, remembered: false },
    },
  });
  commands.start_session = () => {
    confirmation = 'второй';
    throw failure('FOREIGN_DLL_CONFIRMATION', 'Состав изменился');
  };
  open();
  await see(t.home.ready);
  button(t.home.play).click();
  await see('winmm.dll');
  expect(text()).toContain(t.launch.foreignRisk);
  expect(button(t.launch.run).disabled).toBe(true);
  box(t.launch.foreignAccept)!.click();
  box(t.launch.foreignRemember)!.click();
  await vi.waitFor(() => expect(button(t.launch.run).disabled).toBe(false));
  button(t.launch.run).click();
  await see('Состав изменился');
  expect(calls).toContainEqual([
    'start_session',
    { request: expect.objectContaining({ foreignDlls: 'первый', rememberForeignDlls: true }) },
  ]);
  await vi.waitFor(() => expect(box(t.launch.foreignAccept)!.checked).toBe(false));
  expect(button(t.launch.run).disabled).toBe(true);
});

test('своя DLL: подсказка имени, согласие с риском, выбор одной из двух на одно имя', async () => {
  const own = (id: string, title: string, profiles: string[]) => ({
    id,
    title,
    target: 'dxgi.dll',
    loadOrder: 'n,b',
    files: [],
    sizeBytes: 1,
    sha256: null,
    folder: '/data',
    peX64: false,
    profiles,
    changes: null,
    issue: null,
  });
  commands.list_own_proxies = () => [own('a', 'Первая', ['p1']), own('b', 'Вторая', [])];
  commands.pick_own_proxy = () => ({
    id: 'pick',
    name: 'DXGI (1).dll',
    folder: false,
    files: 1,
    sizeBytes: 1,
    target: 'dxgi.dll',
    peX64: false,
  });
  commands.save_own_proxy = () => 'c';
  commands.set_own_proxy = () => null;
  const info = commands.get_app_info({}) as { features: string[] };
  commands.get_app_info = () => ({ ...info, features: [...info.features, 'ownProxy'] });
  location.hash = '#/settings';
  open();
  await see('Вторая');

  document
    .querySelector<HTMLInputElement>(`[aria-label="${t.ownProxy.enable('Вторая', 'Основной')}"]`)!
    .click();
  await see(t.ownProxy.chooseTitle('dxgi.dll'));
  expect(calls.some(([name]) => name === 'set_own_proxy')).toBe(false);
  button(t.ownProxy.choose('Вторая')).click();
  await vi.waitFor(() =>
    expect(calls).toContainEqual([
      'set_own_proxy',
      { input: { id: 'b', profileId: 'p1', enabled: true, replace: true } },
    ]),
  );

  button(t.ownProxy.add).click();
  await see(t.ownProxy.dialog.none);
  button(t.ownProxy.dialog.pick).click();
  // Неожиданный формат — предупреждение, а не запрет.
  await see(t.ownProxy.notPe);
  expect(button(t.ownProxy.dialog.save).disabled).toBe(true);
  box(t.ownProxy.dialog.trust)!.click();
  await vi.waitFor(() => expect(button(t.ownProxy.dialog.save).disabled).toBe(false));
  button(t.ownProxy.dialog.save).click();
  await vi.waitFor(() =>
    expect(calls).toContainEqual([
      'save_own_proxy',
      {
        input: {
          id: null,
          title: 'DXGI (1)',
          target: 'dxgi.dll',
          loadOrder: 'n,b',
          dll: 'pick',
          add: [],
          remove: [],
          trusted: true,
        },
      },
    ]),
  );
});

test('запуск: аккаунт, согласие, отказ ядра, затем сессия закрывает профиль до выхода', async () => {
  commands.analyze_profile = () => [{ id: 'game', severity: 'ok', value: null, issues: [] }];
  commands.preflight = ({ request }) => {
    const { accountRef, confirmFirstCopy } = request as Record<string, unknown>;
    if (!accountRef) return { checks: [issue('ACCOUNT_NOT_SELECTED')], plan: null };
    if (!confirmFirstCopy) return { checks: [issue('FIRST_COPY_CONFIRMATION')], plan: null };
    const plan = {
      mode: 'modded',
      program: '/data/me3',
      argv: ['launch'],
      saveName: 'rk-1.sl2',
      backsUpSave: true,
      copiesVanillaSave: true,
    };
    return { checks: [], plan };
  };
  commands.start_session = fail('GAME_RUNNING', 'Игра уже запущена', 'Закройте');
  open();
  await see(t.home.ready);
  button(t.home.play).click();
  await vi.waitFor(() => expect(document.querySelector('dialog [role="combobox"]')).not.toBeNull());
  expect(text()).not.toContain('acct-1');
  document.querySelector<HTMLButtonElement>('dialog [role="combobox"]')!.click();
  svelte.flushSync();
  document.querySelector<HTMLElement>('dialog [role="option"][data-value="acct-1"]')!.click();
  svelte.flushSync();
  await vi.waitFor(() => expect(box(t.launch.firstCopy)).not.toBeNull());
  expect(button(t.launch.run).disabled).toBe(true);
  box(t.launch.firstCopy)!.click();
  await see(t.launch.steps.firstCopy('rk-1.sl2'));
  button(t.launch.run).click();
  await see('Игра уже запущена');

  commands.start_session = () => session('starting');
  await vi.waitFor(() => expect(button(t.launch.run).disabled).toBe(false));
  button(t.launch.run).click();
  await vi.waitFor(() => expect(document.querySelector('dialog')).toBeNull());
  expect(calls).toContainEqual([
    'start_session',
    { request: { profileId: 'p1', accountRef: 'acct-1', confirmFirstCopy: true } },
  ]);
  commands.list_sessions = () => [session('running')];
  await emit('session/state', session('running'));
  await see(t.session.live('Основной'));
  expect(button(t.home.playing).disabled).toBe(true);
  location.hash = '#/profiles/p1';
  await see(t.session.locked('Основной'));
  expect(document.querySelector('td.tick input')!.matches(':disabled')).toBe(true);

  commands.list_sessions = () => [];
  commands.plan_retention = () => ({ ids: ['b1'], sizeBytes: 1 });
  await emit('session/state', session('failed', { errorCode: 'GAME_CRASHED' }));
  await see(t.session.extra(1));
  expect(document.querySelector('td.tick input')!.matches(':disabled')).toBe(false);
  location.hash = '#/home';
  await see(t.home.lastFailed);
  commands.get_session_log = () => ({
    session: session('failed', { errorCode: 'GAME_CRASHED' }),
    lines: [{ time: null, status: null, code: null, text: 'строка ME3' }],
    total: 1,
  });
  button(t.doctor.log).click();
  await see('строка ME3');
});

test('незавершённая сессия занимает Главную, закрыть её можно только с подтверждением', async () => {
  const lost = session('recovery_required', { errorCode: 'DISK_FULL', needsRecovery: true });
  commands.list_sessions = () => [lost];
  commands.recover_session = () => ({ finished: [], issues: [issue('SESSION_BUSY')] });
  open();
  await see(t.recovery.title);
  expect(text()).toContain(t.session.codes.DISK_FULL);
  button(t.recovery.retry).click();
  await see('Сообщение SESSION_BUSY');
  location.hash = '#/saves';
  await see(t.session.recoverFirst('Основной'));
  location.hash = '#/home';
  await vi.waitFor(() => expect(button(t.recovery.dismiss)).toBeDefined());
  commands.dismiss_session = () => {
    commands.list_sessions = () => [];
    return null;
  };
  button(t.recovery.dismiss).click();
  await see(t.recovery.dismissBody);
  expect(calls.some(([cmd]) => cmd === 'dismiss_session')).toBe(false);
  button(t.recovery.dismissAction).click();
  await see(t.home.blocked);
});

test('восстановление честно называет файлы в папке игры и даёт выход из любого состояния', async () => {
  const lost = (state: string, files: unknown[]) =>
    session('recovery_required', {
      errorCode: 'PROXY_CHANGED',
      needsRecovery: true,
      proxyFiles: ['dxgi.dll'],
      proxy: { folder: '/game/Game', state, files, digest: `seen-${state}` },
    });
  const changed = [{ path: 'dxgi.dll', state: 'changed' }];
  commands.recover_session = () => ({ finished: [], issues: [] });
  commands.list_sessions = () => [lost('found', changed)];
  open();
  await see(t.recovery.states.found);
  expect(text()).toContain('/game/Game');
  expect(text()).toContain(t.recovery.files.changed);
  // Прежний текст здесь был бы неправдой.
  expect(text()).not.toContain(t.recovery.body);
  expect(button(t.recovery.dismiss)).toBeUndefined();

  for (const [state, files] of [
    ['other', [{ path: 'dxgi.dll', state: 'unknown' }]],
    ['unreadable', []],
    ['journal_damaged', []],
  ] as const) {
    commands.list_sessions = () => [lost(state, [...files])];
    button(t.recovery.retry).click();
    await see(t.recovery.states[state]);
    expect(button(t.recovery.leave)).toBeDefined();
    expect(button(t.recovery.dismiss)).toBeUndefined();
  }
  commands.list_sessions = () => [lost('missing', [{ path: 'dxgi.dll', state: 'unknown' }])];
  button(t.recovery.retry).click();
  await see(t.recovery.states.missing);
  expect(button(t.recovery.leave)).toBeUndefined();
  button(t.recovery.dismiss).click();
  await see(t.recovery.dismissMissing);
  button(t.common.cancel).click();

  commands.list_sessions = () => [lost('found', changed)];
  button(t.recovery.retry).click();
  await see(t.recovery.states.found);
  commands.leave_session_files = () => {
    commands.list_sessions = () => [];
    return null;
  };
  button(t.recovery.leave).click();
  await see(t.recovery.leaveBody('/game/Game'));
  button(t.recovery.leaveAction).click();
  await see(t.home.blocked);
  expect(calls).toContainEqual([
    'leave_session_files',
    { id: lost('', []).id, digest: 'seen-found' },
  ]);
});

test('ME3 ставится только по кнопке, ошибка хеша видна, отмена доходит до ядра', async () => {
  commands.analyze_profile = () => [
    {
      id: 'engine',
      severity: 'blocker',
      value: null,
      issues: [issue('ENGINE_NOT_SELECTED', 'blocker', ['install_engine', 'edit_profile'])],
    },
  ];
  commands.get_engine = () => ({
    id: 'e1',
    version: '0.14.0',
    supported: true,
    installed: false,
    url: 'https://github.com/me3.tar.gz',
    sizeBytes: 1024,
    sha256: 'abc',
    folder: '/data/tools',
  });
  commands.install_engine = fail('ENGINE_HASH_MISMATCH', 'Файл не совпал', 'Файл удалён');
  commands.cancel_task = () => null;
  location.hash = '#/doctor/p1';
  open();
  await see(t.doctor.issues.ENGINE_NOT_SELECTED.title());
  button(t.errors.actions.install_engine).click();
  await see('https://github.com/me3.tar.gz');
  expect(calls.some(([cmd]) => cmd === 'install_engine')).toBe(false);
  button(t.engine.install).click();
  await see('Файл не совпал');

  let fails: (e: unknown) => void = () => {};
  commands.install_engine = () => new Promise((_, reject) => (fails = reject));
  button(t.engine.install).click();
  await vi.waitFor(async () => {
    await emit('task/progress', { id: 'e1', stage: 'downloading', done: 512, total: 1024 });
    expect(document.querySelector('progress')?.value).toBe(512);
  });
  button(t.engine.cancel).click();
  await vi.waitFor(() => expect(calls).toContainEqual(['cancel_task', { id: 'e1' }]));
  fails(failure('CANCELLED'));
  await see(t.errors.known.CANCELLED.title);
});

test('копии: сверка, закрепление, лишние удаляются после показа, чужая — в выбранный профиль', async () => {
  const backup = (id: string, extra = {}) => ({
    id,
    profileId: 'p1',
    profileName: 'Основной',
    orphaned: false,
    vanilla: false,
    createdAt: 1_766_880_000,
    sizeBytes: 1024,
    pinned: false,
    label: null,
    ...extra,
  });
  commands.list_backups = () => [
    backup('b1', { orphaned: true, profileId: 'p0', profileName: 'Старый' }),
    backup('b2', { pinned: true, label: 'Перед боссом' }),
  ];
  commands.plan_retention = () => ({ ids: ['b1'], sizeBytes: 1024 });
  commands.verify_backup = ({ id }) => {
    if (id === 'b2') throw failure('BACKUP_HASH_MISMATCH');
    return null;
  };
  commands.remove_backups = () => 1;
  commands.restore_backup = () => [];
  location.hash = '#/saves';
  open();
  await see(t.saves.damaged);
  expect(text()).toContain(t.saves.verified);
  expect(text()).toContain('Перед боссом');
  button(t.saves.extraOpen).click();
  await see(t.saves.extraBody);
  expect(calls.some(([cmd]) => cmd === 'remove_backups')).toBe(false);
  [...document.querySelectorAll('dialog footer button')]
    .find((b) => b.textContent?.includes(t.common.delete))!
    .dispatchEvent(new MouseEvent('click', { bubbles: true }));
  await see(t.saves.extraDone(1));
  expect(calls).toContainEqual(['remove_backups', { ids: ['b1'] }]);

  button(t.saves.restore).click();
  await vi.waitFor(() => expect(document.querySelector('dialog [role="combobox"]')).not.toBeNull());
  expect(button(t.saves.restoreAction).disabled).toBe(true);
  document.querySelector<HTMLButtonElement>('dialog [role="combobox"]')!.click();
  svelte.flushSync();
  document.querySelector<HTMLElement>('dialog [role="option"][data-value="p1"]')!.click();
  svelte.flushSync();
  await vi.waitFor(() => expect(button(t.saves.restoreAction).disabled).toBe(false));
  button(t.saves.restoreAction).click();
  await see(t.saves.restored);
  expect(calls).toContainEqual(['restore_backup', { id: 'b1', profileId: 'p1' }]);
});

const big = {
  id: 'm2',
  name: 'Полая корона',
  author: null,
  source: 'local',
  kind: 'overhaul',
  versions: [{ ...version, id: 'v2', label: 'r7', managed: true }],
};
const type = (label: string, value: string) => {
  const found = [...document.querySelectorAll('dialog label')].find((l) =>
    l.textContent?.includes(label),
  )!;
  const input = found.querySelector<HTMLInputElement>('input')!;
  input.value = value;
  input.dispatchEvent(new Event('input', { bubbles: true }));
};
const check = (label: string) =>
  document.querySelector<HTMLInputElement>(`dialog [aria-label="${label}"]`)!;

test('вторая основа открывает окно с новым профилем, прежний профиль не меняется', async () => {
  const list = commands.list_mods({}) as unknown[];
  commands.list_mods = () => [...list, big];
  commands.set_profile_mod = fail('OVERHAUL_BASE_CONFLICT');
  commands.create_overhaul_profile = () => 'p1';
  location.hash = '#/mods';
  open();
  await see('Полая корона');
  button(t.mods.addToProfile).click();
  await see(t.overhaul.conflictPlain('Основной', 'Полая корона'));
  expect(calls.map(([cmd]) => cmd)).not.toContain('remove_profile_mod');
  button(t.overhaul.conflictCreate).click();
  await see(t.overhaul.buildBody);
  const dialog = document.querySelector('dialog')!;
  [...dialog.querySelectorAll('button')].at(-1)!.click();
  await vi.waitFor(() =>
    expect(calls).toContainEqual([
      'create_overhaul_profile',
      {
        input: {
          name: 'Полая корона',
          installationId: 'g1',
          runtimeId: 'r1',
          modId: 'm2',
          versionId: 'v2',
        },
      },
    ]),
  );
});

test('мастер ведёт незнакомый мод до сборки и отправляет только разметку', async () => {
  const needs = {
    gameVersions: [],
    gamePatches: [],
    dlc: [],
    me3Versions: [],
    runtimes: [],
    unsupportedStep: null,
    savePolicy: 'unknown',
    sourceUrl: null,
  };
  const row = { file: 'a.ini', key: 'ui.scale', author: 1, effective: 1, layer: 'author' };
  const lock = { file: 'a.ini', key: 'ui.net', author: 1, effective: 0, layer: 'mandatory' };
  Object.assign(commands, {
    pick_overhaul: () => 's1',
    inspect_overhaul: () => ({
      id: 's1',
      suggestedName: 'Пустошь',
      hash: 'ab',
      sizeBytes: 10,
      freeBytes: 10,
      fileCount: 2,
      excluded: ['run.bat'],
      variants: [],
      recipes: [],
      installed: [],
    }),
    list_overhaul_folder: () => ({
      folders: [
        { path: 'core', sizeBytes: 5, files: 1, role: 'package', excluded: false },
        { path: 'docs', sizeBytes: 5, files: 1, role: 'package', excluded: false },
      ],
      files: [{ path: 'run.bat', sizeBytes: 1, files: 1, role: null, excluded: true }],
      total: 3,
    }),
    review_overhaul: () => ({
      classification: 'unknown',
      confidence: 0,
      evidence: [],
      method: 'heuristic',
      source: '',
      lookup: 'missing',
      differences: [],
      components: [],
      needs,
      saveHint: null,
    }),
    plan_overhaul: () => ({
      version: '1',
      hash: 'ab',
      recipeVersion: 1,
      launch: 'import_only',
      support: [],
      issues: [
        {
          ...conflict,
          id: 'i',
          code: 'OVERHAUL_SAVE_ISOLATION_UNVERIFIED',
          modIds: [],
          subject: '',
        },
      ],
      components: [],
      collisions: [],
      collisionCount: 0,
      excluded: ['run.bat'],
      excludedCount: 1,
      settings: [
        { ...row, allowed: null },
        { ...lock, allowed: null },
      ],
      drift: [],
      needs,
      saveHint: null,
    }),
    confirm_overhaul: () => ({
      profileId: 'p1',
      modId: 'm2',
      versionId: 'v2',
      reused: false,
      recipeSaved: true,
      notices: [],
    }),
    discard_overhaul: () => null,
    get_overhaul: () => null,
  });
  location.hash = '#/browse';
  open();
  await see(t.overhaul.cardTitle);
  button(t.overhaul.pickFolder).click();
  await see(t.overhaul.required);
  expect(button(t.common.next).disabled).toBe(true);
  type(t.overhaul.version, '1');
  await vi.waitFor(() => expect(button(t.common.next).disabled).toBe(false));
  button(t.common.next).click();
  await see(t.overhaul.partsEmpty);
  const add = () => document.querySelector<HTMLElement>('[aria-label="Добавить в сборку: core"]');
  await vi.waitFor(() => expect(add()).not.toBeNull());
  expect(document.querySelector('[aria-label="Добавить в сборку: run.bat"]')).toBeNull();
  add()!.click();
  await vi.waitFor(() => expect(button(t.common.next).disabled).toBe(false));
  button(t.common.next).click();
  await see(t.overhaul.needsIntro);
  button(t.common.next).click();
  await see(t.doctor.issues.OVERHAUL_SAVE_ISOLATION_UNVERIFIED.title());
  // Обязательное значение показано, но поля для него нет.
  expect(text()).toContain(t.overhaul.layers.mandatory);
  expect(check(t.overhaul.valueOf('ui.net'))).toBeNull();
  expect(button(t.overhaul.create).disabled).toBe(true);
  const scale = check(t.overhaul.valueOf('ui.scale'));
  scale.value = '2.5';
  scale.dispatchEvent(new Event('change', { bubbles: true }));
  const plans = () => calls.filter(([cmd]) => cmd === 'plan_overhaul').map(([, args]) => args);
  await vi.waitFor(() => expect(plans()).toHaveLength(2));
  expect(plans()[1]).toMatchObject({
    id: 's1',
    request: {
      components: [{ path: 'core', role: 'package', required: true }],
      overrides: { 'a.ini': { 'ui.scale': 2.5 } },
    },
  });
  check(t.overhaul.accept).click();
  await vi.waitFor(() => expect(button(t.overhaul.create).disabled).toBe(false));
  button(t.overhaul.create).click();
  await see(t.overhaul.created('Пустошь'));
  expect(calls).toContainEqual([
    'confirm_overhaul',
    { id: 's1', request: { modName: 'Пустошь', profileName: 'Пустошь', saveRecipe: true } },
  ]);
  await vi.waitFor(() => expect(calls).toContainEqual(['discard_overhaul', { id: 's1' }]));
});

test('RAR не принят: окно предлагает папку, и она проходит тот же путь', async () => {
  const picks: unknown[] = [];
  commands.pick_archive = ({ folder }) => {
    picks.push(folder);
    return folder ? 'папка' : 'rar';
  };
  commands.inspect_archive = ({ id }) => {
    if (id === 'rar') throw failure('RAR_UNSUPPORTED');
    return {
      id: 'папка',
      suggestedName: 'Распакованный',
      sizeBytes: 2048,
      format: 'folder',
      packageRoots: [''],
      nativeRoots: [''],
      recommended: null,
      installed: [],
      optional: [],
      split: null,
    };
  };
  location.hash = '#/browse';
  open();
  await see(t.browse.localTitle);
  button(t.browse.pick).click();
  await see(t.errors.known.RAR_UNSUPPORTED.body);
  button(t.errors.pickUnpacked).click();
  await see(t.import.formats.folder);
  expect(picks).toEqual([false, true]);
  const pkgCombo = [
    ...document.querySelectorAll<HTMLButtonElement>('dialog [role="combobox"]'),
  ].find(
    (b) =>
      document.getElementById(b.getAttribute('aria-labelledby') ?? '')?.textContent?.trim() ===
      t.import.packageRoot,
  )!;
  pkgCombo.click();
  svelte.flushSync();
  expect(text()).toContain(t.import.rootFolder);
  pkgCombo.click();
  svelte.flushSync();
  expect(calls).toContainEqual(['discard_archive', { id: 'rar' }]);
  button(t.common.cancel).click();
  await vi.waitFor(() => expect(document.querySelector('dialog')).toBeNull());
  button(t.browse.pickFolder).click();
  await see(t.import.formats.folder);
  expect(picks).toEqual([false, true, true]);
});

const noNeeds = {
  gameVersions: [],
  gamePatches: [],
  dlc: [],
  me3Versions: [],
  runtimes: [],
  unsupportedStep: null,
  savePolicy: 'unknown',
  sourceUrl: null,
};

test('готовая сборка: правки уходят вместе, обязательное закрыто, ручные файлы названы', async () => {
  const base = { file: 'a.ini', allowed: null };
  const rows: Record<string, unknown>[] = [
    { ...base, key: 'ui.scale', author: 1.5, effective: 2, layer: 'user' },
    { ...base, key: 'ui.hints', author: true, effective: true, layer: 'author' },
    { ...base, key: 'ui.net', author: 1, effective: 0, layer: 'mandatory' },
  ];
  const manifest = {
    version: '1',
    hash: 'ab',
    recipeVersion: 1,
    launch: 'import_only',
    support: [],
    issues: [],
    components: [],
    collisions: [],
    collisionCount: 0,
    excluded: [],
    excludedCount: 0,
    settings: rows,
    drift: [] as string[],
    needs: noNeeds,
    saveHint: null,
  };
  const overhaul = { modId: 'm1', versionId: 'v1', launchStrategy: 'import_only' };
  commands.list_profiles = () => ({
    profiles: [{ ...profile, overhaul, mods: [] }],
    activeId: 'p1',
  });
  commands.get_overhaul = () => manifest;
  location.hash = '#/profiles/p1';
  open();
  await see(t.profiles.addons);
  button(t.profiles.tabs.settings).click();
  await see(t.overhaul.settingsHint);
  expect(check(t.overhaul.valueOf('ui.net'))).toBeNull();
  expect(button(t.overhaul.settingsSave)).toBeUndefined();

  const pickHints = (val: string) => {
    document.querySelector<HTMLButtonElement>('td [role="combobox"]')!.click();
    svelte.flushSync();
    document.querySelector<HTMLElement>(`[role="option"][data-value="${val}"]`)!.click();
    svelte.flushSync();
  };
  pickHints('1');
  await see(t.overhaul.settingsUnsaved);
  button(t.overhaul.settingsUndo).click();
  await vi.waitFor(() => expect(text()).not.toContain(t.overhaul.settingsUnsaved));
  pickHints('1');
  await see(t.overhaul.settingsUnsaved);

  // Отказ ядра правку не теряет.
  commands.configure_overhaul = fail('OVERHAUL_SETTING_CONFLICT', 'Противоречит релизу', 'Снимите');
  button(t.overhaul.settingsSave).click();
  await see('Противоречит релизу. Снимите');
  expect(text()).toContain(t.overhaul.settingsUnsaved);

  commands.configure_overhaul = () => {
    manifest.settings = rows.map((r) =>
      r.key === 'ui.hints' ? { ...r, effective: false, layer: 'user' } : r,
    );
    manifest.drift = ['a.ini'];
    return { changed: true, kept: false };
  };
  button(t.overhaul.settingsSave).click();
  await see(t.overhaul.settingsSaved);
  expect(calls.filter(([cmd]) => cmd === 'configure_overhaul').at(-1)?.[1]).toEqual({
    profileId: 'p1',
    overrides: { 'a.ini': { 'ui.scale': 2, 'ui.hints': false } },
  });
  await see(t.overhaul.driftBody);
  expect(text()).not.toContain(t.overhaul.settingsUnsaved);

  commands.configure_overhaul = () => {
    manifest.drift = [];
    return { changed: true, kept: true };
  };
  button(t.overhaul.driftFix).click();
  await see(t.overhaul.settingsSavedKept);
  await vi.waitFor(() => expect(text()).not.toContain(t.overhaul.driftBody));
});

test('чужой рецепт: опасный отклонён с причиной, проверенный сохраняется по номеру', async () => {
  commands.list_leftovers = () => [];
  commands.pick_recipe = fail('RECIPE_REJECTED', 'Рецепт отклонён', 'Ничего не сохранено');
  location.hash = '#/mods';
  open();
  await see('Первый мод');
  const pick = async () => {
    button(t.overhaul.open).click();
    await see(t.overhaul.recipe.open);
    button(t.overhaul.recipe.open).click();
  };
  await pick();
  await see('Ничего не сохранено');
  expect(text()).toContain('подробность RECIPE_REJECTED');
  expect(button(t.overhaul.recipe.save)).toBeUndefined();
  button(t.common.close).click();
  await vi.waitFor(() => expect(document.querySelector('dialog')).toBeNull());

  const recipe = {
    id: 'r1',
    hash: 'cd',
    provider: 'local',
    modId: 'x',
    name: null,
    version: '2.1',
    recipeVersion: 3,
    components: [{ path: 'core', role: 'package', required: true, evidence: '', locked: true }],
    needs: noNeeds,
    rules: [{ file: 'a.ini', key: 'ui.net', values: [0], mandatory: true }],
    claims: 2,
    current: 4,
    saved: false,
  };
  commands.pick_recipe = () => recipe;
  commands.save_recipe = () => ({
    id: 'k',
    name: null,
    version: '2.1',
    recipeVersion: 3,
    origin: 'user',
  });
  await pick();
  await see(t.overhaul.recipe.claims(2));
  for (const part of [t.overhaul.recipe.untested, t.overhaul.recipe.older(4), 'ui.net', 'core'])
    expect(text()).toContain(part);
  button(t.overhaul.recipe.save).click();
  await see(t.overhaul.recipe.done);
  expect(calls).toContainEqual(['save_recipe', { id: 'r1' }]);
});

const none = { total: 0, paths: [] };
const older = { ...version, id: 'v0', label: '0.9' };
const withTwo = () => {
  commands.list_mods = () => [
    {
      id: 'm1',
      name: 'Первый мод',
      author: null,
      source: 'local',
      kind: 'unknown',
      versions: [version, older],
    },
  ];
  commands.list_leftovers = () => [];
};

test('смена версии: разница, ход сверки, блокировка и одноразовый план', async () => {
  withTwo();
  let number = 0;
  let blocked = true;
  let answer: () => void = () => {};
  commands.plan_version_change = async () => {
    await new Promise<void>((done) => (answer = done));
    return {
      id: `plan-${++number}`,
      mods: [
        {
          modId: 'm1',
          base: false,
          before: { label: '1.0', enabled: true, dependencies: [] },
          after: { label: '0.9', enabled: true, dependencies: ['Библиотека'] },
          files: { added: none, removed: none, changed: { total: 1, paths: ['package/x'] } },
        },
      ],
      other: [],
      orderChanged: false,
      settingsChanged: false,
      gameChanged: false,
      checks: blocked ? [{ ...conflict, actions: ['retry'] }] : [],
      blocked,
    };
  };
  commands.apply_version_change = fail('PROFILE_CHANGED', 'План изменения устарел');
  location.hash = '#/mods/m1';
  open();
  await see(t.versions.installed);
  button(t.versions.open).click();
  await see(t.versions.changeTitle('Первый мод'));
  await emit('task/progress', { id: 'p1', stage: 'verifying', done: 1024, total: 4096 });
  await see(t.import.stages.verifying);
  answer();
  await see('package/x');
  expect(text()).toContain('Библиотека');
  expect(text()).toContain(t.versions.changeSaves);
  const apply = () =>
    [...document.querySelectorAll<HTMLButtonElement>('dialog footer button')].at(-1)!;
  expect(apply().disabled).toBe(true);
  expect(calls).toContainEqual([
    'plan_version_change',
    { profileId: 'p1', change: { kind: 'set', modId: 'm1', versionId: 'v0' } },
  ]);

  blocked = false;
  button(t.errors.actions.retry).click();
  await vi.waitFor(() =>
    expect(calls.filter(([c]) => c === 'plan_version_change')).toHaveLength(2),
  );
  answer();
  await vi.waitFor(() => expect(apply().disabled).toBe(false));
  // Отказ ничего не меняет: окно объясняет причину и строит новый план.
  apply().click();
  await see('План изменения устарел');
  expect(calls).toContainEqual(['apply_version_change', { profileId: 'p1', planId: 'plan-2' }]);
  await vi.waitFor(() =>
    expect(calls.filter(([c]) => c === 'plan_version_change')).toHaveLength(3),
  );
  answer();
  commands.apply_version_change = () => [conflict];
  await vi.waitFor(() => expect(apply().disabled).toBe(false));
  apply().click();
  await see(t.versions.updated);
  await see(t.versions.afterwards(1));
  expect(document.querySelector('dialog')).toBeNull();
});

test('удаление версии: ссылки закрывают кнопку, посторонние файлы видны до подтверждения', async () => {
  withTwo();
  const removal = {
    id: 'r1',
    removable: false,
    profiles: ['p1'],
    snapshots: [{ id: 's1', profileId: 'p1', createdAt: '2026-12-28T00:00:00Z' }],
    sessions: [],
    sizeBytes: 2048,
    fileCount: 2,
    files: null as unknown,
  };
  commands.plan_version_removal = () => removal;
  commands.remove_mod_version = () => ({
    ...conflict,
    code: 'CLEANUP_STUCK',
    message: 'Папку не стереть',
    fix: 'Верните права',
  });
  location.hash = '#/mods/m1';
  open();
  await see(t.versions.installed);
  const ask = () =>
    document
      .querySelector<HTMLButtonElement>(`button[aria-label="${t.removal.open('0.9')}"]`)!
      .click();
  const last = () =>
    [...document.querySelectorAll<HTMLButtonElement>('dialog footer button')].at(-1)!;
  ask();
  await see(t.removal.used);
  expect(text()).toContain(t.removal.snapshots);
  expect(last().disabled).toBe(true);
  button(t.common.cancel).click();

  Object.assign(removal, {
    removable: true,
    profiles: [],
    snapshots: [],
    files: { intact: false, missing: none, changed: none, extra: { total: 1, paths: ['моё.txt'] } },
  });
  ask();
  await see('моё.txt');
  expect(calls.some(([c]) => c === 'remove_mod_version')).toBe(false);
  last().click();
  await see(t.removal.done('Первый мод', '0.9'));
  await see('Папку не стереть. Верните права');
  expect(calls).toContainEqual(['remove_mod_version', { planId: 'r1' }]);
});

const notice = (code: string, modIds: string[], subject = '') => ({
  id: code,
  code,
  severity: 'warning',
  modIds,
  subject,
  message: 'Сообщение ядра',
  fix: 'Совет ядра',
});
const mods =
  (...names: string[]) =>
  () =>
    names.map((name, i) => ({
      id: `m${i + 1}`,
      name,
      author: null,
      source: 'local',
      kind: 'unknown',
      versions: [{ ...version, id: `v${i + 1}` }],
    }));
const called = (command: string) =>
  calls.filter(([cmd]) => cmd === command).map(([, args]) => args);

test('перед выключением мода показаны зависящие от него, отмена ничего не меняет', async () => {
  commands.list_mods = mods('Первый мод', 'Зависимый мод');
  commands.disable_impact = () => [notice('DEPENDENTS_AFFECTED', ['m2'], 'm1')];
  commands.set_mod_enabled = () => null;
  location.hash = '#/profiles/p1';
  open();
  await see('Первый мод');
  const toggle = () => document.querySelector<HTMLInputElement>('td.tick input')!;
  toggle().click();
  await see(t.doctor.issues.DEPENDENTS_AFFECTED.title());
  expect(document.querySelector('dialog')!.textContent).toContain('Зависимый мод');
  button(t.common.cancel).click();
  await vi.waitFor(() => expect(document.querySelector('dialog')).toBeNull());
  expect(called('set_mod_enabled')).toEqual([]);
  expect(toggle().checked).toBe(true);

  toggle().click();
  await see(t.deps.off);
  button(t.deps.off).click();
  await vi.waitFor(() =>
    expect(called('set_mod_enabled')).toEqual([{ profileId: 'p1', modId: 'm1', enabled: false }]),
  );
});

test('план зависимостей: шаги по кнопкам, неизвестное не названо совместимым', async () => {
  commands.list_mods = mods('Первый мод', 'Нужный мод');
  commands.resolve_dependencies = () => ({
    steps: [
      { kind: 'add', modId: 'm2', versionId: 'v2' },
      { kind: 'install', name: 'Чужой', modId: null, versionLabel: null, versionRange: '>=2' },
      { kind: 'reorder', modIds: ['m2', 'm1'] },
    ],
    missing: [notice('MISSING_DEPENDENCY', ['m1'], 'Чужой')],
    conflicts: [],
    cycles: [notice('DEPENDENCY_CYCLE', ['m1', 'm2'], 'Первый мод, Нужный мод')],
    unknown: [notice('DEPENDENCY_UNKNOWN', ['m1'], 'Нужный мод')],
  });
  commands.set_profile_mod = () => null;
  location.hash = '#/profiles/p1';
  open();
  await see(t.deps.steps.add('Нужный мод', '1.0'));
  await see(t.deps.steps.install('Чужой', '>=2'));
  await see(t.doctor.issues.DEPENDENCY_CYCLE.title('Первый мод, Нужный мод'));
  await see(t.doctor.issues.DEPENDENCY_UNKNOWN.title('Нужный мод'));
  expect(text()).not.toContain(t.deps.quiet);
  // Порядок называет мод, которого в профиле ещё нет.
  expect(button(t.deps.actions.reorder).disabled).toBe(true);
  expect(called('set_profile_mod')).toEqual([]);
  [...document.querySelectorAll('button')]
    .find((b) => b.textContent?.trim() === t.deps.actions.add)!
    .click();
  await vi.waitFor(() =>
    expect(called('set_profile_mod')).toEqual([{ profileId: 'p1', modId: 'm2', versionId: 'v2' }]),
  );
});

const safe = {
  id: 's1',
  sourceProfileId: 'p1',
  copyProfileId: 'c1',
  closing: false,
  step: { stage: 'narrow', enabled: ['m1'], disabled: ['m2'] },
  outcome: null,
  trials: [{ enabled: ['m1', 'm2'], verdict: 'broken', sessionId: 'x1' }],
  createdAt: 1,
  name: 'Диагностика 1: Основной',
  installationId: 'g1',
  overhaul: null,
  mods: ['m1', 'm2'],
  launched: true,
};

test('безопасный режим продолжается после запуска приложения и доходит до неопределённого итога', async () => {
  let run: unknown = safe;
  commands.list_mods = mods('Первый мод', 'Второй мод');
  commands.list_safe_modes = () => [run];
  commands.rate_safe_mode = () =>
    (run = {
      ...safe,
      launched: false,
      step: null,
      outcome: { kind: 'undetermined', reason: 'combination', suspects: ['m1', 'm2'] },
    });
  open();
  await see(t.safe.open(t.safe.nameOf('Основной')));
  location.hash = '#/doctor/s1';
  await see(t.safe.stages.narrow.title);
  expect(text()).toContain(t.safe.untouched('Основной'));
  button(t.safe.verdicts.broken).click();
  await see(t.safe.outcomes.undetermined.reasons.combination);
  expect(called('rate_safe_mode')).toEqual([{ id: 's1', verdict: 'broken' }]);
  expect(text()).not.toContain(t.safe.outcomes.suspect.body);

  // Папка тестового сейва недоступна: оставить файл можно только явным решением.
  commands.finish_safe_mode = ({ leaveSave }) => {
    if (leaveSave) return null;
    run = { ...safe, step: null, launched: false, closing: true };
    throw failure('SAFE_MODE_SAVE_UNAVAILABLE', 'Папка недоступна', 'Подключите диск');
  };
  button(t.safe.finish).click();
  await see(t.safe.finishBody);
  [...document.querySelectorAll<HTMLButtonElement>('dialog button')].at(-1)!.click();
  await see('Папка недоступна');
  await see(t.safe.closingTitle);
  button(t.safe.leave).click();
  await see(t.safe.leaveBody);
  expect(called('finish_safe_mode')).toEqual([{ id: 's1', leaveSave: false }]);
  button(t.safe.leaveAction).click();
  await vi.waitFor(() =>
    expect(called('finish_safe_mode')).toContainEqual({ id: 's1', leaveSave: true }),
  );
});

test('во время проверочного запуска оценка, состав и завершение закрыты с причиной', async () => {
  commands.list_mods = mods('Первый мод', 'Второй мод');
  commands.list_safe_modes = () => [{ ...safe, launched: false }];
  commands.list_sessions = () => [
    {
      id: 'x2',
      profileId: 'c1',
      installationId: 'g1',
      status: 'running',
      startedAt: 1,
      errorCode: null,
      needsRecovery: false,
    },
  ];
  location.hash = '#/doctor/s1';
  open();
  await see(t.safe.running);
  await see(t.safe.live(t.safe.nameOf('Основной')));
  for (const name of [t.safe.launch, t.safe.verdicts.works, t.safe.cancel, t.safe.groupApply])
    expect(button(name).disabled, name).toBe(true);
  // Связи мода из открытой проверки менять нельзя, причина видна.
  location.hash = '#/mods/m1';
  await see(t.deps.lockedByCheck);
  expect(button(t.deps.add).disabled).toBe(true);
});

test('история профиля: текущий снимок закрыт, удаление старого показывает освободившиеся версии и размер', async () => {
  const history = [
    { id: 's-cur', createdAt: '2026-12-28T10:00:00Z', modCount: 1, current: true },
    { id: 's-old', createdAt: '2026-12-27T10:00:00Z', modCount: 1, current: false },
  ];
  commands.list_profiles = () => ({
    profiles: [{ ...profile, history }],
    activeId: 'p1',
  });
  commands.plan_snapshot_removal = ({ snapshotId }) =>
    snapshotId === 's-cur'
      ? {
          id: 'sp-cur',
          removable: false,
          blocker: issue('SNAPSHOT_IS_CURRENT', 'blocker'),
          freedVersions: [],
          freedBytes: 0,
        }
      : {
          id: 'sp-old',
          removable: true,
          blocker: null,
          freedVersions: [
            { modId: 'm1', versionId: 'v0', name: 'Первый мод', label: '0.9', sizeBytes: 4096 },
          ],
          freedBytes: 4096,
        };
  commands.remove_snapshot = () => {
    history.splice(1, 1);
    return {
      freedVersions: [
        { modId: 'm1', versionId: 'v0', name: 'Первый мод', label: '0.9', sizeBytes: 4096 },
      ],
      freedBytes: 4096,
      stuck: null,
    };
  };

  location.hash = '#/profiles/p1';
  open();
  await see('Первый мод');
  button(t.profiles.tabs.history).click();
  await see(t.profiles.currentSnapshot);

  const buttons = () => [...document.querySelectorAll<HTMLButtonElement>('.history button.danger')];
  const confirmBtn = () =>
    [...document.querySelectorAll<HTMLButtonElement>('dialog footer button')].at(-1)!;

  // 1. Попытка удалить текущий снимок: объяснение и заблокированная кнопка.
  buttons()[0].click();
  await see(t.doctor.issues.SNAPSHOT_IS_CURRENT.title());
  expect(confirmBtn().disabled).toBe(true);
  button(t.common.cancel).click();
  expect(calls.some(([c]) => c === 'remove_snapshot')).toBe(false);

  // 2. Удаление старого снимка: до подтверждения видны версия, размер и сохранность файлов и сессий.
  buttons()[1].click();
  await see(t.profiles.removeSnapshotBody);
  await see('0.9');
  expect(text()).toContain(t.profiles.removeSnapshotKeepFiles);
  expect(calls.some(([c]) => c === 'remove_snapshot')).toBe(false);
  confirmBtn().click();
  await see(t.profiles.snapshotFreedHint);
  expect(calls).toContainEqual(['remove_snapshot', { planId: 'sp-old' }]);
  expect(document.querySelector('.freed a')?.getAttribute('href')).toBe('#/mods/m1');
});

test('агент меняет данные в другом процессе: окно перечитывает их и спрашивает согласие', async () => {
  let token = '1';
  let requests: unknown[] = [];
  commands.agent_state = () => ({ token, requests });
  commands.answer_agent = () => null;
  open();
  await see('Основной');
  await vi.waitFor(() => expect(calls.some(([c]) => c === 'agent_state')).toBe(true), 3000);
  const reads = () => calls.filter(([c]) => c === 'list_profiles').length;
  const before = reads();
  commands.list_profiles = () => ({
    profiles: [{ ...profile, name: 'Имя от агента' }],
    activeId: 'p1',
  });
  token = '2';
  await vi.waitFor(() => expect(text()).toContain('Имя от агента'), 3000);
  expect(reads()).toBe(before + 1);

  requests = [{ id: 'plan-1', title: 'Запустить игру', details: ['dxgi.dll'] }];
  await vi.waitFor(() => expect(text()).toContain(t.agent.requestTitle), 3000);
  expect(text()).toContain('dxgi.dll');
  requests = [];
  button(t.agent.allow).click();
  await vi.waitFor(() =>
    expect(calls).toContainEqual(['answer_agent', { id: 'plan-1', approved: true }]),
  );
  expect(text()).not.toContain(t.agent.requestTitle);
});

test('ручная установка: 3 версии Proton × 2 префикса и системный Wine в одном списке с подготовкой', async () => {
  const manualInstall = {
    id: 'g-manual',
    name: 'ELDEN RING (вручную)',
    source: 'manual',
    path: '/games/EldenRing/Game',
    exeVersion: '2.7.0.1',
    status: 'experimental',
  };
  const proton = (
    id: string,
    name: string,
    version: string,
    prefix: string,
    label: string,
    hasSaves: boolean,
    preferred: boolean,
  ) => ({
    id,
    kind: 'steam_proton',
    name,
    version,
    prefix,
    status: 'supported',
    proton: { label, hasSaves, preferred, problem: null },
    unavailable: { 'g-manual': 'Для игры вне Steam выберите Proton с Windows ME3' },
  });
  const list = [
    proton(
      'p9-empty',
      'Proton 9.0',
      '9.0-4',
      '/steam/compatdata/3000000001/pfx',
      'Префикс Elden Ring',
      false,
      false,
    ),
    proton(
      'p10-empty',
      'Proton 10.0',
      '10.0-2',
      '/steam/compatdata/3000000001/pfx',
      'Префикс Elden Ring',
      false,
      false,
    ),
    proton(
      'p11-empty',
      'Proton 11.0',
      '11.0-3',
      '/steam/compatdata/3000000001/pfx',
      'Префикс Elden Ring',
      false,
      false,
    ),
    proton(
      'p9-save',
      'Proton 9.0',
      '9.0-4',
      '/steam/compatdata/1245620/pfx',
      'Elden Ring · Steam',
      true,
      false,
    ),
    proton(
      'p10-save',
      'Proton 10.0',
      '10.0-2',
      '/steam/compatdata/1245620/pfx',
      'Elden Ring · Steam',
      true,
      false,
    ),
    proton(
      'p11-save',
      'Proton 11.0',
      '11.0-3',
      '/steam/compatdata/1245620/pfx',
      'Elden Ring · Steam',
      true,
      true,
    ),
    {
      id: 'wine-sys',
      kind: 'wine_custom',
      name: 'Wine · usr · .wine',
      version: '11.23',
      runner: '/usr/bin/wine',
      prefix: '/home/u/.wine',
      plainWine: true,
      status: 'experimental',
      unavailable: {},
    },
  ];
  commands.list_installations = () => [manualInstall];
  commands.list_runtimes = () => list;
  commands.list_profiles = () => ({
    profiles: [{ ...profile, installationId: 'g-manual', runtimeId: 'wine-sys' }],
    activeId: 'p1',
  });
  commands.proton_space = () => ({ bytes: 420 * 1024 * 1024, free: 40 * 1024 * 1024 * 1024 });
  commands.configure_proton = ({ runtimeId, copy }) => {
    const id = 'p11-ready';
    list.push({
      id,
      kind: 'wine_custom',
      name: `Proton 11.0 · Windows ME3 · ${copy ? 'копия' : 'исходный префикс'}`,
      version: '11.0-3',
      runner: '/steam/proton',
      prefix: '/data/proton-1/pfx',
      plainWine: false,
      status: 'experimental',
      unavailable: {},
    });
    expect(runtimeId).toBe('p11-save');
    return id;
  };
  commands.update_profile = () => null;

  location.hash = '#/profiles/p1';
  open();
  await see('Первый мод');
  button(t.profiles.tabs.settings).click();
  await see(t.welcome.wineWarning);

  // В профиле выбран системный Wine — имя понятное, без «usr · .wine».
  const runtimeCombo = () =>
    [...document.querySelectorAll<HTMLButtonElement>('[role="combobox"]')].find(
      (b) =>
        document.getElementById(b.getAttribute('aria-labelledby') ?? '')?.textContent?.trim() ===
        t.profiles.runtime,
    )!;
  expect(runtimeCombo().textContent).toContain(t.welcome.systemWine);
  expect(runtimeCombo().textContent).toContain(t.welcome.plainWineTag);
  expect(runtimeCombo().textContent).not.toContain('usr · .wine');

  // Открываем список: все 6 пар Proton сверху (рекомендуемая первая), Wine внизу.
  runtimeCombo().click();
  svelte.flushSync();
  const options = [...document.querySelectorAll<HTMLElement>('[role="option"]')];
  expect(options).toHaveLength(7);
  expect(options[0].dataset.value).toBe('p11-save');
  expect(options[0].textContent).toContain('Proton 11.0');
  expect(options[0].textContent).toContain(t.welcome.prefixWithSaves);
  expect(options[0].textContent).toContain(t.welcome.recommended);
  expect(options[0].textContent).not.toContain('1245620');
  expect(options[6].dataset.value).toBe('wine-sys');
  expect(options[6].textContent).toContain(t.welcome.plainWineTag);

  // Выбираем неподготовленный Proton: подготовка открывается тут же, «Сохранить» закрыто с причиной.
  options[0].click();
  svelte.flushSync();
  await see(t.welcome.useCopy);
  expect(text()).toContain(t.welcome.prepareToSave);
  expect(button(t.profiles.save).disabled).toBe(true);

  // Подготавливаем копию префикса: среда готова, «Сохранить» открывается.
  button(t.welcome.useCopy).click();
  await see('Proton 11.0 · Windows ME3 · копия');
  await vi.waitFor(() => expect(button(t.profiles.save).disabled).toBe(false));
  expect(text()).not.toContain(t.welcome.prepareToSave);
  button(t.profiles.save).click();
  await vi.waitFor(() =>
    expect(calls).toContainEqual([
      'update_profile',
      { id: 'p1', patch: { name: 'Основной', installationId: 'g-manual', runtimeId: 'p11-ready' } },
    ]),
  );
});

test('игру закрывают с подтверждением, отсчёт у зависшей можно остановить', async () => {
  commands.list_sessions = () => [session('running')];
  commands.close_session = () => null;
  commands.keep_session = () => null;
  open();
  await see(t.session.live('Основной'));
  const sent = (cmd: string) => calls.filter(([name]) => name === cmd);
  button(t.session.close).click();
  await see(t.session.closeBody);
  expect(sent('close_session')).toEqual([]);
  // Кнопка в диалоге, а не в уведомлении.
  const confirm = [...document.querySelectorAll<HTMLButtonElement>('dialog button')];
  confirm.find((b) => b.textContent?.trim() === t.session.close)!.click();
  await vi.waitFor(() => expect(sent('close_session')).toEqual([['close_session', { id: 's1' }]]));

  const at = Math.floor(Date.now() / 1000);
  const show = async (state: string, when: number) => {
    const next = session('running', { closing: { state, at: when } });
    commands.list_sessions = () => [next];
    await emit('session/state', next);
  };
  await show('requested', at);
  await see(t.session.closing);
  expect(text()).not.toContain(t.session.close + ' ');

  await show('hung', at + 600);
  await see(t.session.hung);
  expect(document.querySelector('[role="timer"]')!.textContent).toMatch(/через (600|599) с/);
  // Кнопки ждут, пока не закончится прошлое действие.
  await vi.waitFor(() => expect(button(t.session.keep).disabled).toBe(false));
  button(t.session.keep).click();
  await vi.waitFor(() => expect(sent('keep_session')).toEqual([['keep_session', { id: 's1' }]]));

  commands.list_sessions = () => [];
  await emit('session/state', session('completed', { errorCode: 'CLOSED_BY_LAUNCHER' }));
  await see(t.session.codes.CLOSED_BY_LAUNCHER!);
  expect(text()).not.toContain(t.home.lastFailed);
});

test('диалог закрытия исчезает, когда игра уже закрывается сама', async () => {
  commands.list_sessions = () => [session('running')];
  open();
  await see(t.session.live('Основной'));
  button(t.session.close).click();
  await see(t.session.closeBody);
  commands.list_sessions = () => [session('cleaning')];
  await emit('session/state', session('cleaning'));
  await vi.waitFor(() => expect(text()).not.toContain(t.session.closeBody));
});

test('игру, которую запустил Steam, окно закрыть не предлагает и объясняет почему', async () => {
  const list = commands.list_profiles!;
  commands.list_profiles = (args) => {
    const all = list(args) as { profiles: object[] };
    return { ...all, profiles: all.profiles.map((p) => ({ ...p, separateSave: false })) };
  };
  commands.list_sessions = () => [session('running')];
  open();
  await see(t.session.bySteam);
  expect(button(t.session.close)).toBeUndefined();
});

test('из восстановления можно закрыть ME3, который мешает завершить сессию', async () => {
  const stuck = session('recovery_required', {
    errorCode: 'LAUNCHER_STILL_RUNNING',
    needsRecovery: true,
  });
  commands.list_sessions = () => [stuck];
  commands.close_session = () => null;
  commands.recover_session = () => ({ finished: [], issues: [] });
  open();
  await see(t.session.codes.LAUNCHER_STILL_RUNNING!);
  button(t.recovery.closeMe3).click();
  await see(t.recovery.closeMe3Body);
  const names = () => calls.map(([cmd]) => cmd);
  expect(names()).not.toContain('close_session');
  const confirm = [...document.querySelectorAll<HTMLButtonElement>('dialog button')];
  confirm.find((b) => b.textContent?.trim() === t.recovery.closeMe3)!.click();
  await vi.waitFor(() => expect(names()).toContain('recover_session'));
  expect(names().indexOf('close_session')).toBeLessThan(names().indexOf('recover_session'));
});
