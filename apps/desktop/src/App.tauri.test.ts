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
      features: ['install', 'filePicker'],
      recovered: 0,
      notices: [],
    }),
    get_settings: () => ({ libraryPath: '/data', engineVersion: null }),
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
  expect(button(t.saves.create).getAttribute('aria-disabled')).toBe('true');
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
