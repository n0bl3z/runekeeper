import { expect, test } from 'vitest';
import type { Runtime } from './api/types';
import { protonGroups, ready } from './runtimes';

function candidate(prefix: string, version: string, problem: string | null = null): Runtime {
  return {
    id: prefix + version,
    name: 'Proton',
    kind: 'steam_proton',
    status: 'detected',
    prefix,
    version,
    unavailable: { manual: 'Windows ME3' },
    proton: { label: 'Пример', hasSaves: prefix === 'b', preferred: version === '11', problem },
  };
}

test('Сначала префикс с сейвом, в нём последняя использованная версия, без сломанных пар', () => {
  const options = [
    candidate('a', '9'),
    candidate('b', '9'),
    candidate('b', '11'),
    candidate('c', '10', 'pfx'),
  ];
  expect(protonGroups(options).map((group) => group.map((r) => r.id))).toEqual([
    ['b11', 'b9'],
    ['a9'],
  ]);
  expect(ready(options, 'manual')).toEqual([]);
  expect(ready(options, 'steam').map((r) => r.id)).toEqual(['a9', 'b9', 'c10']);
});
