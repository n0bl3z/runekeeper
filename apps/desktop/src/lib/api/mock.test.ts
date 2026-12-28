import { expect, test } from 'vitest';
import { createMockBackend, scenarioFromUrl } from './mock';
import type { NewProfile } from './types';

const input: NewProfile = {
  name: 'Проверка',
  template: 'coop',
  installationId: 'inst-steam',
  runtimeId: 'rt-proton',
  separateSave: true,
};
const issues = async (backend = createMockBackend('default', 0), id = 'heavy') =>
  (await backend.analyzeProfile(id)).flatMap((c) => c.issues);

test('проверки считают конфликты по включённым модам', async () => {
  const backend = createMockBackend('default', 0);
  expect((await issues(backend)).map((i) => i.code)).toEqual([
    'MISSING_DEPENDENCY',
    'MISSING_DEPENDENCY',
    'MERGE_REQUIRED',
    'FILE_OVERWRITE',
  ]);
  await backend.setModEnabled('heavy', 'balance', false);
  expect((await issues(backend)).map((i) => i.code)).toEqual([
    'MISSING_DEPENDENCY',
    'FILE_OVERWRITE',
  ]);
});

test('моды без отдельного сохранения блокируют запуск', async () => {
  const backend = createMockBackend('default', 0);
  await backend.updateProfile('vanilla', { separateSave: false });
  expect(await issues(backend, 'vanilla')).toMatchObject([
    { code: 'SAVE_ISOLATION_UNVERIFIED', severity: 'blocker' },
  ]);
});

test('порядок загрузки сохраняется, неполный список отклоняется без изменений', async () => {
  const backend = createMockBackend('default', 0);
  await backend.setLoadOrder('vanilla', ['performance', 'ui-tweaks']);
  const order = async () =>
    (await backend.listProfiles()).profiles
      .find((p) => p.id === 'vanilla')!
      .mods.map((m) => m.modId);
  expect(await order()).toEqual(['performance', 'ui-tweaks']);
  await expect(backend.setLoadOrder('vanilla', ['performance'])).rejects.toMatchObject({
    code: 'UNKNOWN',
  });
  expect(await order()).toEqual(['performance', 'ui-tweaks']);
});

test('первый профиль становится активным, удаление активного выбирает следующий', async () => {
  const backend = createMockBackend('first-run', 0);
  const first = await backend.createProfile(input);
  const second = await backend.createProfile({ ...input, name: 'Второй' });
  expect((await backend.listProfiles()).activeId).toBe(first);
  await backend.removeProfile(first);
  expect((await backend.listProfiles()).activeId).toBe(second);
});

test('ответы — копии: их правка не меняет данные ядра', async () => {
  const backend = createMockBackend('default', 0);
  (await backend.listProfiles()).profiles[0].mods.length = 0;
  expect((await backend.listProfiles()).profiles[0].mods).toHaveLength(6);
});

test('предпросмотр не предлагает писать прокси-DLL в папку игры', async () => {
  const plan = await createMockBackend('default', 0).previewCatalogMod('upscaler', 'vanilla');
  expect(plan.items.find((i) => i.role === 'proxy')).toMatchObject({ target: null });
});

test('сценарий ошибки возвращает структурированную ошибку, неизвестный адрес — обычные данные', async () => {
  await expect(createMockBackend('error', 0).listMods()).rejects.toMatchObject({
    code: 'STORAGE_UNAVAILABLE',
  });
  expect(scenarioFromUrl('?demo=нет-такого')).toBe('default');
});

test('архив без выбранной папки не показывает план, отмена прерывает установку', async () => {
  const backend = createMockBackend('default', 1);
  const id = (await backend.pickArchive(false))!;
  const none = { package_root: null, native_root: null };
  await expect(backend.previewInstall(id, none, null, 'vanilla')).rejects.toMatchObject({
    code: 'LAYOUT_EMPTY',
  });
  const layout = { ...none, package_root: 'Обычный' };
  const plan = await backend.previewInstall(id, layout, null, 'vanilla');
  expect(plan.collisions).toMatchObject([{ code: 'FILE_OVERWRITE' }]);
  const request = { layout, modId: null, name: 'Значки', version: '1' };
  const cancelled = backend.installMod(id, request, () => void backend.cancelTask(id));
  await expect(cancelled).rejects.toMatchObject({ code: 'CANCELLED' });
  const { modId } = await backend.installMod(id, request, () => {});
  expect((await backend.listMods()).find((m) => m.id === modId)?.name).toBe('Значки');
});

test('вторая основа не попадает в профиль, старая остаётся', async () => {
  const backend = createMockBackend('default', 0);
  await expect(
    backend.setProfileMod('dusk', 'hollow-crown', 'hollow-crown@r7'),
  ).rejects.toMatchObject({ code: 'OVERHAUL_BASE_CONFLICT' });
  const { profiles } = await backend.listProfiles();
  expect(profiles.find((p) => p.id === 'dusk')?.overhaul?.modId).toBe('duskfall');
  expect(await backend.compareBases('dusk', 'hollow-crown@r7')).toMatchObject([
    { code: 'MERGE_REQUIRED' },
  ]);
  const codes = (await issues(backend, 'dusk')).map((i) => i.code);
  expect(codes).toContain('OVERHAUL_SAVE_ISOLATION_UNVERIFIED');
  // Своё дополнение подходит, обычный мод рядом с основой не проверен.
  expect(codes).toContain('OVERHAUL_ADDON_UNKNOWN');
  expect(codes).not.toContain('OVERHAUL_ADDON_INCOMPATIBLE');
});
