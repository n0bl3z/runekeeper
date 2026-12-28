import { expect, test } from 'vitest';
import type { Archive, FileHint } from './api/types';
import { NEW_PART, NOBODY, SplitDraft } from './split.svelte';

const hint = (path: string, role: FileHint['role']): FileHint => ({ path, role });
const archive = {
  optional: [hint('a.log', 'log')],
  split: {
    mods: [
      {
        name: 'a',
        loader: false,
        files: [hint('a.dll', 'native'), hint('a.log', 'log'), hint('b.dll', 'native')],
      },
      { name: 'c', loader: false, files: [hint('c.dll', 'native')] },
    ],
    loose: [hint('d.ini', 'config')],
  },
} as Partial<Archive> as Archive;
const all = (draft: SplitDraft) =>
  [...draft.parts.flatMap((p) => p.files), ...draft.loose].map((f) => f.path).sort();

test('разделить, объединить и убрать к «без мода»: ни один файл не исчезает', () => {
  const draft = new SplitDraft(archive);
  const before = all(draft);
  const [a, c] = draft.parts;
  expect(draft.request[0].files).toEqual(['a.dll', 'b.dll']);

  draft.move([hint('b.dll', 'native')], NEW_PART);
  expect(draft.parts.map((p) => p.name)).toEqual(['a', 'c', 'b']);
  draft.move(draft.parts[2].files, c.id);
  expect(draft.parts.map((p) => p.files.length)).toEqual([2, 2]);
  expect(all(draft)).toEqual(before);

  // Мод без DLL нельзя поставить, пока его не объединят или не выключат.
  draft.move([hint('a.dll', 'native')], NOBODY);
  expect(draft.problem(draft.parts[0])).toBe('noCode');
  expect(draft.ready).toBe(false);
  draft.move(draft.loose, a.id);
  expect(draft.ready).toBe(true);
  draft.taken.add('a.log');
  expect(draft.request[0].files).toEqual(['a.dll', 'a.log', 'd.ini']);
  expect(all(draft)).toEqual(before);
});
