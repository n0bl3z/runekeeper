import { isTauri } from '@tauri-apps/api/core';
import { getCurrentWindow } from '@tauri-apps/api/window';

/** Кнопки окна. В обычном браузере (разработка, скриншоты) окна нет, поэтому они ничего не делают. */
export const windowAction = (action: 'minimize' | 'toggleMaximize' | 'close') =>
  isTauri() ? getCurrentWindow()[action]() : undefined;
