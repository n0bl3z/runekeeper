import { flushSync, mount, unmount } from 'svelte';
import { afterEach, beforeAll, beforeEach, expect, test, vi } from 'vitest';
import App from './App.svelte';
import { t } from './lib/i18n';
import { sections } from './lib/router.svelte';
import { polyfillDom } from './test-dom';

beforeAll(polyfillDom);

let app: ReturnType<typeof mount>;
const settle = () => vi.waitFor(() => expect(document.querySelector('main h1')).not.toBeNull());

beforeEach(async () => {
  location.hash = '#/home';
  app = mount(App, { target: document.body });
  await settle();
});
afterEach(() => unmount(app));

const button = (name: string) =>
  [...document.querySelectorAll('button')].find((b) => b.textContent?.includes(name))!;

test('каждый раздел меню открывается и отмечен текущим', async () => {
  for (const section of sections) {
    const link = [...document.querySelectorAll<HTMLAnchorElement>('aside nav a')].find((a) =>
      a.textContent?.includes(t.nav[section]),
    )!;
    link.click();
    const title = section === 'doctor' ? t.doctor.title : t.nav[section];
    await vi.waitFor(() =>
      expect(document.querySelector('main h1')?.textContent?.trim()).toBe(title),
    );
    expect(link.getAttribute('aria-current')).toBe('page');
  }
});

test('демо-режим виден всегда, а «Играть» не запускает игру', async () => {
  expect(button(t.shell.demo)).toBeDefined();
  await vi.waitFor(() => expect(button(t.home.play)).toBeDefined());
  button(t.home.play).click();
  flushSync();
  await vi.waitFor(() => expect(document.querySelector('dialog [role="combobox"]')).not.toBeNull());
  // Аккаунт, согласие на копию и предупреждения: без каждого ответа кнопка закрыта.
  const run = () => button(t.launch.run);
  expect(run().disabled).toBe(true);
  document.querySelector<HTMLButtonElement>('dialog [role="combobox"]')!.click();
  flushSync();
  document.querySelector<HTMLLIElement>('dialog [role="option"][data-value="a"]')!.click();
  flushSync();
  for (const label of [t.launch.firstCopy, t.launch.accept]) {
    const box = () => document.querySelector<HTMLInputElement>(`dialog [aria-label="${label}"]`);
    await vi.waitFor(() => expect(box()).not.toBeNull());
    expect(run().disabled).toBe(true);
    box()!.click();
  }
  await vi.waitFor(() => expect(run().disabled).toBe(false));
  run().click();
  await vi.waitFor(() =>
    expect(document.querySelector('dialog')?.textContent).toContain(t.launch.demo.title),
  );
});
