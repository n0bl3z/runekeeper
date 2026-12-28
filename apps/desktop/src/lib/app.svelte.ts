import { backend } from './api';
import {
  BackendError,
  type AppInfo,
  type Feature,
  type Id,
  type Installation,
  type Mod,
  type Profile,
  type Runtime,
  type Settings,
} from './api/types';
import { t } from './i18n';
import { errorText, issueText } from './text';

export interface Toast {
  id: number;
  text: string;
  tone: 'info' | 'error';
}

export const toBackendError = (e: unknown) =>
  e instanceof BackendError ? e : new BackendError('UNKNOWN', String(e));

/** Общие данные приложения. Экраны читают их отсюда и меняют только через act(). */
class AppState {
  status = $state<'loading' | 'ready' | 'error'>('loading');
  error = $state<BackendError | null>(null);
  info = $state<AppInfo | null>(null);
  settings = $state<Settings | null>(null);
  installations = $state<Installation[]>([]);
  runtimes = $state<Runtime[]>([]);
  profiles = $state<Profile[]>([]);
  activeId = $state<Id | null>(null);
  mods = $state<Mod[]>([]);
  toasts = $state<Toast[]>([]);
  /** Растёт после каждого изменения: по нему экраны перечитывают свои данные. */
  revision = $state(0);
  #toastId = 0;
  #refreshId = 0;
  #listening = false;
  #stale = false;

  active = $derived(this.profiles.find((p) => p.id === this.activeId) ?? null);

  mod = (id: Id) => this.mods.find((m) => m.id === id);
  can = (feature: Feature) => this.info?.capabilities[feature] ?? false;
  /** Сообщение об изменении: в браузере напоминает, что данные ненастоящие. */
  changed = () => (this.info?.demo ? t.common.demoChanged : t.common.changed);

  async load() {
    this.status = 'loading';
    if (!this.#listening) {
      this.#listening = true;
      backend.onChanged(() => {
        if (this.status === 'ready') this.#reload();
        else this.#stale = true;
      });
    }
    try {
      this.info = await backend.getAppInfo();
      await this.#refresh();
      this.status = 'ready';
      if (this.#stale) this.#reload();
      if (this.info.recovered) this.notify(t.shell.recovered);
      for (const notice of this.info.notices) {
        const { title, fix } = issueText(notice);
        this.notify(`${title(notice.subject)}. ${fix}`, 'error');
      }
    } catch (e) {
      this.error = toBackendError(e);
      this.status = 'error';
    }
  }

  /** Обновление в фоне. Ошибку покажет экран, когда прочитает свои данные. */
  #reload() {
    this.#stale = false;
    this.#refresh().catch(() => this.revision++);
  }

  async #refresh() {
    const id = ++this.#refreshId;
    const [settings, installations, runtimes, list, mods] = await Promise.all([
      backend.getSettings(),
      backend.listInstallations(),
      backend.listRuntimes(),
      backend.listProfiles(),
      backend.listMods(),
    ]);
    // Более поздний запрос уже принёс или принесёт свежие данные.
    if (id !== this.#refreshId) return;
    Object.assign(this, {
      settings,
      installations,
      runtimes,
      profiles: list.profiles,
      activeId: list.activeId,
      mods,
    });
    this.revision++;
  }

  /** Выполняет изменение, перечитывает данные и сообщает результат. null — действие не удалось. */
  async act<T>(change: () => Promise<T>, done?: string): Promise<{ value: T } | null> {
    try {
      const value = await change();
      await this.#refresh();
      if (done) this.notify(done);
      return { value };
    } catch (e) {
      this.fail(e);
      return null;
    }
  }

  fail = (e: unknown) => {
    const { title, body } = errorText(toBackendError(e));
    this.notify(`${title}. ${body}`, 'error');
  };

  notify(text: string, tone: Toast['tone'] = 'info') {
    const id = ++this.#toastId;
    this.toasts = [...this.toasts.filter((x) => x.text !== text), { id, text, tone }].slice(-3);
    setTimeout(() => this.dismiss(id), 6000);
  }

  dismiss(id: number) {
    this.toasts = this.toasts.filter((x) => x.id !== id);
  }

  explainLock(feature: Feature) {
    const { title, stage } = t.locked[feature];
    this.notify(t.lockedReason(title, stage));
  }
}

export const app = new AppState();
