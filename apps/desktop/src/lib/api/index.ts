import { isTauri } from '@tauri-apps/api/core';
import { createMockBackend, scenarioFromUrl } from './mock';
import { createTauriBackend } from './tauri';
import type { Backend } from './types';

/** В приложении — только ядро. Демо-данные остаются для браузера и тестов. */
export const backend: Backend = isTauri()
  ? createTauriBackend()
  : createMockBackend(scenarioFromUrl(location.search));
