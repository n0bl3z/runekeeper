import { expect, test } from 'vitest';
import { formatDateTime, formatSize } from './format';
import { t } from './i18n';
import { href, parseRoute } from './router.svelte';

test('адреса разбираются, неизвестные и битые ведут в безопасное место', () => {
  expect(parseRoute('#/profiles/a%2Fb')).toEqual({ section: 'profiles', id: 'a/b' });
  expect(parseRoute(href('mods', 'мод 1'))).toEqual({ section: 'mods', id: 'мод 1' });
  expect(parseRoute('#/nope')).toEqual({ section: 'home', id: null });
  expect(parseRoute('#/mods/%E0%A4%A')).toEqual({ section: 'mods', id: null });
});

test('склонения, размеры и даты', () => {
  expect([1, 2, 5, 11, 21].map(t.common.nMods)).toEqual([
    '1 мод',
    '2 мода',
    '5 модов',
    '11 модов',
    '21 мод',
  ]);
  expect(formatSize(1536)).toMatch(/^1,5\sкБ$/i);
  expect(formatDateTime(new Date().toISOString())).toMatch(/^сегодня, \d\d:\d\d$/);
});
