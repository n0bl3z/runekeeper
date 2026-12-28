import { backend } from './api';
import {
  BackendError,
  type AgentRequest,
  type AppInfo,
  type Feature,
  type Id,
  type Installation,
  type Issue,
  type Mod,
  type Profile,
  type RecipePreview,
  type Runtime,
  type SafeMode,
  type Session,
  type Settings,
  type VersionChange,
} from './api/types';
import { t } from './i18n';
import { href } from './router.svelte';
import { errorText, issueText } from './text';

export interface Toast {
  id: number;
  text: string;
  tone: 'info' | 'error';
}

/** Прочитанный чужой рецепт или причина отказа. */
export interface PickedRecipe {
  found?: RecipePreview;
  error?: BackendError;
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
  /** Незавершённые сессии. */
  sessions = $state<Session[]>([]);
  /** Открытые проверки безопасного режима. */
  safeModes = $state.raw<SafeMode[]>([]);
  /** Последний неудачный запуск, пока его не сменит новый. */
  failure = $state<Session | null>(null);
  /** Окна, которые открываются с разных экранов. */
  engineOpen = $state(false);
  logOf = $state<Id | null>(null);
  /** Источник, открытый в мастере большого мода. */
  importing = $state<Id | null>(null);
  /** Рецепт, открытый из файла вне мастера. */
  recipe = $state.raw<PickedRecipe | null>(null);
  /** Основа, для которой создают профиль. */
  building = $state<Mod | null>(null);
  /** Отказ добавить основу в этот профиль. */
  baseConflict = $state<{ profileId: Id; modId: Id } | null>(null);
  /** Смена версии или откат: разница и последствия показываются до изменения. */
  changing = $state<{ profileId: Id; change: VersionChange } | null>(null);
  /** Кого затронет выключение мода: показывается до изменения. */
  impact = $state.raw<{
    profileId: Id;
    modId: Id;
    remove: boolean;
    done: string;
    issues: Issue[];
  } | null>(null);
  /** ИИ-агент ждёт согласия на эти действия. */
  agentRequests = $state.raw<AgentRequest[]>([]);
  /** Растёт после каждого изменения: по нему экраны перечитывают свои данные. */
  revision = $state(0);
  #toastId = 0;
  #refreshId = 0;
  #listening = false;
  #stale = false;
  #sessionEvents = 0;
  /** Прошлый опрос агента ещё не ответил. */
  #asking = false;
  #agentToken: string | null = null;

  active = $derived(this.profiles.find((p) => p.id === this.activeId) ?? null);

  recovering = $derived(this.sessions.filter((s) => s.needsRecovery));

  sessionOf = (profileId: Id) => this.sessions.find((s) => s.profileId === profileId);
  /** Проверка, для которой создана эта копия профиля. */
  checkOf = (profileId: Id) => this.safeModes.find((s) => s.copyProfileId === profileId);
  nameOf = (profileId: Id): string => {
    const own = this.profiles.find((p) => p.id === profileId)?.name;
    const check = this.checkOf(profileId);
    return own ?? (check ? this.checkName(check) : t.common.unknown);
  };
  checkName = ({ sourceProfileId, name }: SafeMode) => {
    const source = this.profiles.find((p) => p.id === sourceProfileId);
    return source ? t.safe.nameOf(source.name) : name;
  };
  /** Страница профиля или проверки, которой он принадлежит. */
  linkOf = (profileId: Id) => {
    const check = this.checkOf(profileId);
    return check ? href('doctor', check.id) : href('profiles', profileId);
  };
  /** Почему профиль сейчас нельзя менять. */
  lockReason = (profileId: Id) => {
    const session = this.sessionOf(profileId);
    if (!session) return null;
    const text = session.needsRecovery ? t.session.lockedRecovery : t.session.locked;
    return text(this.nameOf(profileId));
  };
  mod = (id: Id) => this.mods.find((m) => m.id === id);
  can = (feature: Feature) => this.info?.capabilities[feature] ?? false;
  nameTaken = (name: string) =>
    this.profiles.some((p) => p.name.toLocaleLowerCase() === name.trim().toLocaleLowerCase());
  /** Свободное название: «Мод», «Мод 2», «Мод 3». */
  freeName = (name: string) => {
    let next = name;
    for (let i = 2; this.nameTaken(next); i++) next = `${name} ${i}`;
    return next;
  };
  /** Первая сборка на основе или ещё один профиль из установленного. */
  buildLabel = (modId: Id) =>
    this.profiles.some((p) => p.overhaul?.modId === modId)
      ? t.overhaul.buildAgain
      : t.overhaul.build;

  /** Открывает мастер большого мода после системного диалога. */
  async pickOverhaul(folder: boolean) {
    try {
      this.importing = await backend.pickOverhaul(folder);
    } catch (e) {
      this.fail(e);
    }
  }

  /** Отказ ядра показывает то же окно, что и предпросмотр. null — файл не выбрали. */
  async pickRecipe(): Promise<PickedRecipe | null> {
    try {
      const found = await backend.pickRecipe();
      return found && { found };
    } catch (e) {
      return { error: toBackendError(e) };
    }
  }

  /** Добавляет мод в профиль. Вторая основа открывает окно с выбором, а не заменяет первую. */
  async addMod(profileId: Id, modId: Id, versionId: Id, done: string) {
    const entry = this.profiles
      .find((p) => p.id === profileId)
      ?.mods.find((m) => m.modId === modId);
    if (entry && entry.versionId !== versionId) {
      this.changing = { profileId, change: { kind: 'set', modId, versionId } };
      return true;
    }
    let conflict = false;
    const added = await this.act(
      () =>
        backend.setProfileMod(profileId, modId, versionId).catch((e: unknown) => {
          conflict = toBackendError(e).code === 'OVERHAUL_BASE_CONFLICT';
          if (!conflict) throw e;
        }),
      undefined,
    );
    if (conflict) this.baseConflict = { profileId, modId };
    else if (added) this.notify(done);
    return !!added && !conflict;
  }

  /** Выключает мод или убирает его из профиля. Если от него зависят другие, сначала покажет их. */
  async switchOff(profileId: Id, modId: Id, done: string, remove = false) {
    try {
      const issues = await backend.disableImpact(profileId, modId);
      if (issues.length) this.impact = { profileId, modId, remove, done, issues };
      else await this.applySwitchOff({ profileId, modId, remove, done });
    } catch (e) {
      this.fail(e);
    }
  }

  applySwitchOff = (x: { profileId: Id; modId: Id; remove: boolean; done: string }) =>
    this.act(
      () =>
        x.remove
          ? backend.removeProfileMod(x.profileId, x.modId)
          : backend.setModEnabled(x.profileId, x.modId, false),
      x.done,
    );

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
      backend.onSession((session) => this.#onSession(session));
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
      this.showFinished(this.info.finished);
    } catch (e) {
      this.error = toBackendError(e);
      this.status = 'error';
    }
  }

  #onSession(session: Session) {
    this.#sessionEvents++;
    const rest = this.sessions.filter((s) => s.id !== session.id);
    const finished = session.status === 'completed' || session.status === 'failed';
    this.sessions = finished ? rest : [...rest, session];
    // До готовности окна итог придёт в getAppInfo.
    if (this.status !== 'ready') return;
    if (finished) {
      this.showFinished([session]);
      void this.#offerRotation();
    }
    this.reload();
  }

  /** Итог сессии. Причину отказа до старта показывает окно запуска. */
  showFinished(list: Session[]) {
    for (const session of list) {
      // Сбой проверочного запуска ожидаем: его оценивает человек.
      if (this.checkOf(session.profileId)) this.notify(t.safe.sessionDone);
      else if (session.status === 'completed') {
        this.failure = null;
        this.notify(t.session.codes[session.errorCode ?? ''] ?? t.session.done);
      } else if (session.errorCode && t.session.outcomes.includes(session.errorCode)) {
        this.failure = session;
        this.notify(`${t.session.status.failed}. ${t.session.codes[session.errorCode]}`, 'error');
      }
    }
  }

  async #offerRotation() {
    // Подсказка необязательна: лишние копии видны и в разделе «Сохранения».
    const extra = await backend.planRetention().catch(() => null);
    if (extra?.ids.length) this.notify(t.session.extra(extra.ids.length));
  }

  /** Агент работает в другом процессе, событий от него нет. Сбой опроса окну не мешает. */
  async watchAgent() {
    if (this.status !== 'ready' || this.#asking) return;
    this.#asking = true;
    const state = await backend.agentState().catch(() => null);
    this.#asking = false;
    if (!state) return;
    if (state.requests.map((r) => r.id).join() !== this.agentRequests.map((r) => r.id).join())
      this.agentRequests = state.requests;
    if (this.#agentToken !== null && this.#agentToken !== state.token) this.#reload();
    this.#agentToken = state.token;
  }

  async answerAgent(id: Id, approved: boolean) {
    this.agentRequests = this.agentRequests.filter((r) => r.id !== id);
    await backend.answerAgent(id, approved).catch(this.fail);
  }

  reload() {
    if (this.status === 'ready') this.#reload();
  }

  /** Обновление в фоне. Ошибку покажет экран, когда прочитает свои данные. */
  #reload() {
    this.#stale = false;
    this.#refresh().catch(() => this.revision++);
  }

  async #refresh() {
    const id = ++this.#refreshId;
    const events = this.#sessionEvents;
    const [settings, installations, runtimes, list, mods, sessions, safeModes] = await Promise.all([
      backend.getSettings(),
      backend.listInstallations(),
      backend.listRuntimes(),
      backend.listProfiles(),
      backend.listMods(),
      backend.listSessions(),
      backend.listSafeModes(),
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
      safeModes,
    });
    // Событие новее ответа, который собирали одновременно с ним.
    if (events === this.#sessionEvents) this.sessions = sessions;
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
