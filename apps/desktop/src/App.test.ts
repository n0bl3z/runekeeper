import { flushSync, mount, unmount } from 'svelte';
import { afterEach, beforeAll, beforeEach, expect, test, vi } from 'vitest';
import App from './App.svelte';
import { t } from './lib/i18n';
import { sections } from './lib/router.svelte';

// jsdom не умеет показывать <dialog> и popover: поведение в браузере проверяет e2e/ui.mjs.
beforeAll(() => {
  HTMLDialogElement.prototype.showModal ??= function () {
    this.open = true;
  };
  HTMLDialogElement.prototype.close ??= function () {
    this.open = false;
  };
  HTMLElement.prototype.showPopover ??= () => {};
  HTMLElement.prototype.hidePopover ??= () => {};
  const matches = Element.prototype.matches;
  vi.spyOn(Element.prototype, 'matches').mockImplementation(function (
    this: Element,
    selector: string,
  ) {
    return selector !== ':popover-open' && matches.call(this, selector);
  });
});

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
  await vi.waitFor(() => expect(button(t.launch.run)).toBeDefined());
  expect(document.querySelector('dialog')?.textContent).toContain(t.launch.locked);
  const run = button(t.launch.run);
  expect(run.getAttribute('aria-disabled')).toBe('true');
  run.click();
  flushSync();
  expect(document.querySelector('.toasts')?.textContent).toContain(t.locked.launch.title);
});
