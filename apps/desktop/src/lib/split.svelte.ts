import { SvelteSet } from 'svelte/reactivity';
import type { Archive, FileHint, SplitMod } from './api/types';

/** Мод, который собирается из файлов общей папки. */
export interface Part {
  id: string;
  name: string;
  on: boolean;
  files: FileHint[];
}

export const NEW_PART = 'new';
export const NOBODY = '';

const runs = (file: FileHint) => ['native', 'proxy', 'loader', 'package'].includes(file.role);
const stem = (path: string) =>
  path
    .split('/')
    .pop()!
    .replace(/\.[^.]+$/, '');

/** Правки человека поверх предложения ядра. Ни один файл отсюда не исчезает. */
export class SplitDraft {
  parts = $state<Part[]>([]);
  loose = $state<FileHint[]>([]);
  /** Возвращённые журналы и копии. Загрузчики сюда не входят: у них своя строка в списке. */
  taken = new SvelteSet<string>();
  readonly optional: FileHint[];
  #next = 0;
  #hidden: SvelteSet<string>;

  constructor({ split, optional }: Archive) {
    this.optional = optional.filter((f) => f.role !== 'loader');
    this.#hidden = new SvelteSet(this.optional.map((f) => f.path));
    this.parts = (split?.mods ?? []).map((m) => this.#part(m.name, m.files, !m.loader));
    this.loose = split?.loose ?? [];
  }

  #part = (name: string, files: FileHint[], on = true): Part => ({
    id: `part-${this.#next++}`,
    name,
    on,
    files,
  });

  /** Файлы без журналов и копий, которые человек не вернул. */
  shown = (files: FileHint[]) =>
    files.filter((f) => !this.#hidden.has(f.path) || this.taken.has(f.path));
  chosen = $derived(this.parts.filter((p) => p.on));
  problem = (part: Part): 'noName' | 'noCode' | null => {
    if (!part.name.trim()) return 'noName';
    return this.shown(part.files).some(runs) ? null : 'noCode';
  };
  ready = $derived(this.chosen.length > 0 && !this.chosen.some((p) => this.problem(p)));
  request = $derived<SplitMod[]>(
    this.chosen.map((p) => ({ name: p.name, files: this.shown(p.files).map((f) => f.path) })),
  );

  /** Переносит файлы к моду, в новый мод или в «без мода». Опустевший мод исчезает. */
  move(files: FileHint[], to: string) {
    const paths = new SvelteSet(files.map((f) => f.path));
    const stay = (list: FileHint[]) => list.filter((f) => !paths.has(f.path));
    const add = (list: FileHint[]) =>
      [...list, ...files].sort((a, b) => a.path.localeCompare(b.path));
    let parts = this.parts.map((p) => ({ ...p, files: stay(p.files) }));
    this.loose = to === NOBODY ? add(stay(this.loose)) : stay(this.loose);
    if (to === NEW_PART) {
      const main = files.find(runs) ?? files[0];
      parts.push(this.#part(stem(main.path), files));
    } else parts = parts.map((p) => (p.id === to ? { ...p, files: add(p.files) } : p));
    this.parts = parts.filter((p) => p.files.length);
  }
}
