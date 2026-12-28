import type { Cover, Id, Template } from './types';

const covers: Cover[] = [
  'radiance',
  'pilgrims',
  'citadel',
  'moonlit',
  'ashen',
  'ember',
  'vigil',
  'wanderer',
];

export const templateCover: Record<Template, Cover> = {
  empty: 'wanderer',
  vanilla: 'citadel',
  performance: 'ashen',
  coop: 'radiance',
  overhaul: 'ember',
};

/** Своей обложки у локального мода нет: рисунок постоянен для его номера. */
export const coverOf = (id: Id) =>
  covers[[...id].reduce((sum, c) => sum + c.charCodeAt(0), 0) % covers.length];
