import { createMockBackend, scenarioFromUrl } from './mock';
import type { Backend } from './types';

/** Единственная точка подмены: здесь mock сменится реализацией на invoke(). */
export const backend: Backend = createMockBackend(scenarioFromUrl(location.search));
