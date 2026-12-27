import { flushSync, mount, unmount } from 'svelte';
import { expect, test } from 'vitest';
import App from './App.svelte';

test('приложение монтирует пустую главную область Runekeeper', () => {
  const target = document.createElement('div');
  const app = mount(App, { target });
  flushSync();

  const main = target.querySelector('main');
  expect(main?.getAttribute('aria-label')).toBe('Runekeeper');
  expect(main?.childElementCount).toBe(0);

  unmount(app);
});
