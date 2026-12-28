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
      features: ['install', 'filePicker', 'launch', 'saves', 'engine', 'logs'],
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
      { id: 'm1', name: 'Первый мод', author: null, source: 'local', versions: [version] },
    ],
    analyze_profile: () => [
      { id: 'conflicts', severity: 'blocker', value: null, issues: [conflict] },
    ],
    discard_archive: () => null,
    list_sessions: () => [],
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
afterEach(() => {
  if (app) void svelte.unmount(app);
  app = undefined;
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
  expect(text()).not.toContain('Seamless Adventure');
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
    packageRoots: [''],
    nativeRoots: [''],
    recommended: { package_root: '', native_root: null },
    installed: [],
  });
  await see(t.install.more(699));
  expect(text()).toContain(t.import.collisionsHint);

  button(t.import.confirm).click();
  await see('У мода уже есть версия. Укажите другую');
  await vi.waitFor(() => expect(button(t.import.confirm)).toBeDefined());
  commands.install_mod = () => ({ modId: 'm2', versionId: 'v2', alreadyInstalled: false });
  button(t.import.confirm).click();
  await see(t.import.added('Второй мод', 'Основной'));
  expect(calls.find(([cmd]) => cmd === 'install_mod')?.[1]).toMatchObject({
    id: 'a1',
    request: { layout: { package_root: '', native_root: null }, modId: null, name: 'Второй мод' },
  });
  expect(calls).toContainEqual([
    'set_profile_mod',
    { profileId: 'p1', modId: 'm2', versionId: 'v2' },
  ]);
  await vi.waitFor(() => expect(calls.some(([cmd]) => cmd === 'discard_archive')).toBe(true));
  expect(location.hash).toBe('#/profiles/p1');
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
  await vi.waitFor(() => expect(document.querySelector('dialog select')).not.toBeNull());
  expect(text()).not.toContain('acct-1');
  const select = document.querySelector<HTMLSelectElement>('dialog select')!;
  select.value = 'acct-1';
  select.dispatchEvent(new Event('change', { bubbles: true }));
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
  await vi.waitFor(() => expect(document.querySelector('dialog select')).not.toBeNull());
  expect(button(t.saves.restoreAction).disabled).toBe(true);
  const select = document.querySelector<HTMLSelectElement>('dialog select')!;
  select.value = 'p1';
  select.dispatchEvent(new Event('change', { bubbles: true }));
  await vi.waitFor(() => expect(button(t.saves.restoreAction).disabled).toBe(false));
  button(t.saves.restoreAction).click();
  await see(t.saves.restored);
  expect(calls).toContainEqual(['restore_backup', { id: 'b1', profileId: 'p1' }]);
});
