/**
 * Проверка собранного интерфейса в настоящем браузере и снимки всех экранов.
 *   npm run build && npm run test:ui            — проверки
 *   npm run test:ui -- --shots                  — ещё и docs/ui-screenshots/
 *   npm run test:ui -- --matrix                 — все экраны в размерах окна × масштабах системы
 * Браузер: CHROMIUM или /usr/bin/chromium. CSP берётся из tauri.conf.json.
 */
import assert from 'node:assert/strict';
import { readFileSync, mkdirSync } from 'node:fs';
import { chromium } from 'playwright-core';
import { preview } from 'vite';

const root = new URL('../', import.meta.url);
const shots = process.argv.includes('--shots');
const matrix = process.argv.includes('--matrix');
const out = new URL('../../docs/ui-screenshots/', root).pathname;
const csp = JSON.parse(readFileSync(new URL('src-tauri/tauri.conf.json', root), 'utf8')).app
  .security.csp;

const sizes = [
  { width: 1280, height: 800 },
  { width: 1586, height: 992 },
];
/** Высокое окно, как у половины экрана в тайловом менеджере. */
const tall = { width: 1221, height: 1355 };
const windows = [
  { width: 1100, height: 700 },
  sizes[0],
  tall,
  { width: 1600, height: 1000 },
  { width: 2560, height: 1440 },
];
const click =
  (name, role = 'button') =>
  (page) =>
    page.getByRole(role, { name }).first().click();

/** Выбор пункта в собственном combobox (Select.svelte) по value, индексу или тексту. */
async function choose(page, target, pick) {
  const combo = typeof target === 'string' ? page.getByRole('combobox', { name: target }) : target;
  await combo.click();
  const listId = await combo.getAttribute('aria-controls');
  const options = page.locator(`#${listId} [role="option"]`);
  if (typeof pick === 'object' && 'index' in pick) {
    await options.nth(pick.index).click();
  } else if (typeof pick === 'string') {
    const byValue = options.locator(`xpath=self::*[@data-value="${pick}"]`);
    if (await byValue.count()) await byValue.first().click();
    else await options.filter({ hasText: pick }).first().click();
  }
}

/** Мастер большого мода до нужного шага: 1 — состав, 2 — требования, 3 — предпросмотр. */
const wizard = (steps) => async (page) => {
  await click('Импортировать большой мод')(page);
  await click('Выбрать архив мода', 'menuitem')(page);
  await page.getByLabel('Точная версия релиза').fill('2.0');
  await choose(page, 'Вариант автора', { index: 1 });
  const next = click('Далее');
  if (steps > 0) {
    await next(page);
    await page.getByText('glass.dll').first().waitFor();
    await page.getByText('Glasswaste').last().waitFor();
  }
  if (steps > 1) await next(page);
  if (steps > 2) {
    await next(page);
    await choose(page, 'Значение combat.damage_scale', { index: 2 });
    await page.getByRole('button', { name: 'Вернуть значение автора' }).waitFor();
  }
};

/** Окно импорта папки, где лежит несколько модов. */
const crowd = async (page) => {
  await click('Локальные', 'tab')(page);
  await click('Выбрать папку')(page);
  await page.getByText('Непонятно, чьи: 1 файл').waitFor();
};
/** Мастер первого запуска до шага: 0 — игра, 1 — среда, 2 — профиль. */
const welcome = (step) => async (page) => {
  await click('Найти игру')(page);
  await page.locator('.choice').first().click();
  for (let i = 0; i < step; i++) {
    await click('Далее')(page);
  }
};

/** [имя файла, адрес, что сделать перед снимком] */
const screens = [
  ['home', '#/home'],
  ['browse', '#/browse'],
  ['browse-local', '#/browse', click('Локальные', 'tab')],
  ['mods', '#/mods'],
  ['profiles', '#/profiles'],
  ['profile-settings', '#/profiles/vanilla', click('Настройки', 'tab')],
  [
    'profile-settings-runtime',
    '#/profiles/vanilla',
    async (page) => {
      await click('Настройки', 'tab')(page);
      await choose(page, 'Установка игры', 'inst-manual');
      await page.getByRole('combobox', { name: 'Среда запуска' }).click();
    },
  ],
  [
    'profile-settings-proton',
    '#/profiles/vanilla',
    async (page) => {
      await click('Настройки', 'tab')(page);
      await choose(page, 'Установка игры', 'inst-manual');
      await page.getByRole('button', { name: 'Создать копию и выбрать' }).waitFor();
    },
  ],
  ['profile-history', '#/profiles', click('История', 'tab')],
  ['doctor', '#/doctor/heavy'],
  ['doctor-warnings', '#/doctor'],
  ['saves', '#/saves'],
  ['downloads', '#/downloads'],
  ['settings', '#/settings'],
  [
    'settings-own-proxies',
    '#/settings',
    (page) => page.getByRole('heading', { name: 'Свои proxy DLL' }).scrollIntoViewIfNeeded(),
  ],
  [
    'dialog-own-proxy',
    '#/settings',
    async (page) => {
      await click('Добавить DLL…')(page);
      await click('Выбрать DLL…')(page);
      await click('Добавить папку')(page);
      await page.getByRole('checkbox', { name: /Я доверяю этой DLL/ }).click();
    },
  ],
  [
    'dialog-own-proxy-choose',
    '#/settings',
    (page) =>
      page
        .getByRole('switch', { name: /^Включить «Контраст»/ })
        .first()
        .click(),
  ],
  [
    'settings-agent',
    '#/settings',
    async (page) => {
      await page.getByRole('switch', { name: 'Разрешить доступ' }).click();
      await page.getByRole('switch', { name: 'Агент сам даёт согласие' }).click();
      await page.getByText('Последние действия агента').click();
      await page.getByRole('heading', { name: 'Управление через ИИ' }).scrollIntoViewIfNeeded();
    },
  ],
  [
    'dialog-agent-request',
    '?demo=agent#/home',
    (page) => page.getByRole('heading', { name: 'ИИ-агент просит согласия' }).waitFor(),
  ],
  ['mod-details', '#/mods/balance'],
  [
    'mod-damaged',
    '#/mods/balance',
    async (page) => {
      await page.getByRole('button', { name: 'Проверить файлы' }).last().click();
      await page.getByRole('button', { name: 'Восстановить из архива…' }).scrollIntoViewIfNeeded();
    },
  ],
  ['dialog-version', '#/mods', click('Сменить… Большой ребаланс')],
  [
    'dialog-rollback',
    '#/profiles',
    async (page) => {
      await click('История', 'tab')(page);
      await page.getByRole('button', { name: 'Сравнить и откатить…' }).nth(1).click();
      await page.getByLabel('Что вернуть').waitFor();
    },
  ],
  [
    'dialog-remove-snapshot-current',
    '#/profiles',
    async (page) => {
      await click('История', 'tab')(page);
      await page
        .getByRole('button', { name: /Удалить текущий снимок/ })
        .first()
        .click();
      await page.getByText('Нельзя удалить снимок текущей сборки').waitFor();
    },
  ],
  [
    'dialog-remove-snapshot',
    '#/profiles',
    async (page) => {
      await click('История', 'tab')(page);
      await page
        .getByRole('button', { name: /^Удалить снимок / })
        .first()
        .click();
      await page.getByText('Большой ребаланс').waitFor();
    },
  ],
  ['dialog-remove-used', '#/mods/balance', click('Удалить версию 2.0.3…')],
  ['dialog-remove-version', '#/mods/map-marks', click('Удалить версию 1.0…')],
  [
    'mods-cleanup',
    '#/mods',
    (page) => page.getByRole('heading', { name: 'Уборка' }).scrollIntoViewIfNeeded(),
  ],
  ['dialog-report', '#/doctor/heavy', click('Отчёт')],
  ['mod-long-name', '#/mods/community-fixes'],
  ['dialog-install', '#/browse', click('Установить…')],
  ['dialog-launch', '#/home', click('Играть')],
  [
    'dialog-launch-plan',
    '#/home',
    async (page) => {
      await click('Играть')(page);
      await choose(page, 'Аккаунт с сохранениями', 'a');
      await page.getByRole('checkbox', { name: /Создать для профиля/ }).click();
      await page.getByText('Команда запуска').waitFor();
    },
  ],
  [
    'dialog-engine',
    '#/settings',
    async (page) => {
      await click('Установить ME3…')(page);
      await page.getByText('SHA-256').waitFor();
    },
  ],
  ['dialog-backup', '#/saves', click('Создать копию')],
  ['dialog-restore', '#/saves', click('Восстановить…')],
  ['session-running', '?demo=session#/home'],
  ['session-hung', '?demo=hung#/home'],
  ['dialog-close-game', '?demo=session#/home', click('Закрыть игру')],
  ['session-locked', '?demo=session#/profiles'],
  ['recovery', '?demo=recovery#/home'],
  [
    'dialog-import',
    '#/browse',
    async (page) => {
      await click('Локальные', 'tab')(page);
      await click('Выбрать архив')(page);
      await choose(page, 'Папка с файлами игры', 'Обычный');
      await page.getByText('Пересечения с профилем').waitFor();
    },
  ],
  [
    'dialog-import-folder',
    '#/browse',
    async (page) => {
      await click('Локальные', 'tab')(page);
      await click('Выбрать папку')(page);
      await click(/^Одним модом/, 'radio')(page);
      await page.getByText('Не нужно для работы').click();
      await page.getByText('Пересечения с профилем').waitFor();
    },
  ],
  ['dialog-import-split', '#/browse', crowd],
  [
    'dialog-import-split-files',
    '#/browse',
    async (page) => {
      await crowd(page);
      await page.getByLabel('Файлы мода «grace_travel»').click();
      await page.getByLabel('Объединить «grace_travel» с другим модом').scrollIntoViewIfNeeded();
    },
  ],
  [
    'dialog-import-split-loose',
    '#/browse',
    async (page) => {
      await crowd(page);
      await page.getByText('Не нужно для работы: 7 файлов').click();
      await page.getByText('Не нужно для работы: 7 файлов').scrollIntoViewIfNeeded();
    },
  ],
  ['overhaul-source', '#/mods', wizard(0)],
  ['overhaul-parts', '#/mods', wizard(1)],
  ['overhaul-needs', '#/mods', wizard(2)],
  ['overhaul-preview', '#/mods', wizard(3)],
  [
    'overhaul-settings',
    '#/mods',
    async (page) => {
      await wizard(3)(page);
      await page.getByRole('heading', { name: 'Настройки сборки' }).scrollIntoViewIfNeeded();
      await page.getByRole('checkbox', { name: /Это большой мод/ }).scrollIntoViewIfNeeded();
    },
  ],
  ['mods-overhaul', '#/mods', (page) => choose(page, 'Показать', 'overhaul')],
  ['mod-overhaul-addon', '#/mods/dusk-voices'],
  ['profile-overhaul', '#/profiles/dusk'],
  ['profile-overhaul-import-only', '#/profiles/crown'],
  ['profile-overhaul-settings', '#/profiles/dusk', click('Настройки', 'tab')],
  [
    'profile-overhaul-edit',
    '#/profiles/dusk',
    async (page) => {
      await click('Настройки', 'tab')(page);
      await choose(page, 'Значение ui.hints', { index: 1 });
      await page.getByRole('button', { name: 'Сохранить настройки' }).scrollIntoViewIfNeeded();
    },
  ],
  [
    'dialog-recipe',
    '#/mods',
    async (page) => {
      await click('Импортировать большой мод')(page);
      await click('Рецепт из файла…', 'menuitem')(page);
      await page.getByText('Не проверен').first().waitFor();
    },
  ],
  [
    'dialog-recipe-wizard',
    '#/mods',
    async (page) => {
      await wizard(0)(page);
      await click('Рецепт из файла…')(page);
      await page.getByText('написан для выбранного источника').waitFor();
      await page.getByRole('heading', { name: 'Правила настроек' }).scrollIntoViewIfNeeded();
    },
  ],
  [
    'overhaul-recipe-chosen',
    '#/mods',
    async (page) => {
      await wizard(0)(page);
      await click('Рецепт из файла…')(page);
      await click('Сохранить рецепт')(page);
      await page.getByText('Рецепт задаёт состав').waitFor();
    },
  ],
  ['doctor-overhaul', '#/doctor/crown'],
  ['dialog-launch-overhaul', '#/profiles/crown', click('Играть')],
  [
    'dialog-base-conflict',
    '#/mods',
    async (page) => {
      await choose(page, page.locator('.bar [role="combobox"]').nth(1), 'dusk');
      await page
        .locator('.outside li', { hasText: 'Полая корона' })
        .getByRole('button', { name: 'Добавить в профиль' })
        .click();
      await click('Посмотреть конфликты')(page);
      await page.getByText('regulation.bin').waitFor();
    },
  ],
  ['dialog-build', '#/mods/hollow-crown', click('Создать профиль из установленного')],
  ['dialog-create-profile', '#/profiles', click('Создать профиль')],
  [
    'dialog-delete',
    '#/profiles',
    async (page) => {
      await click('Действия: Vanilla+')(page);
      await click('Удалить профиль…', 'menuitem')(page);
    },
  ],
  ['doctor-dependencies', '#/doctor/heavy', click(/^Зависимости/)],
  [
    'profile-dependencies',
    '#/profiles/heavy',
    (page) => page.getByText('знает только указанные связи').scrollIntoViewIfNeeded(),
  ],
  [
    'dialog-impact',
    '#/profiles',
    (page) => page.getByRole('checkbox', { name: 'Включить мод «UI Tweaks»' }).click(),
  ],
  [
    'mod-dependencies',
    '#/mods/map-marks',
    async (page) => {
      await click('Указать связь')(page);
      await page.getByRole('button', { name: 'Сохранить связь' }).scrollIntoViewIfNeeded();
    },
  ],
  ['dialog-safe-mode', '#/doctor', click('Безопасный режим')],
  ['dialog-safe-mode-closed', '#/doctor/dusk', click('Безопасный режим')],
  ['doctor-safe-mode-open', '?demo=safe-mode#/doctor'],
  ['safe-mode-step', '?demo=safe-mode#/doctor/check-step'],
  [
    'safe-mode-group',
    '?demo=safe-mode#/doctor/check-step',
    async (page) => {
      await page.getByText('Отключить группу вручную').click();
      await page.getByRole('checkbox', { name: 'Выключить в проверке «UI Tweaks»' }).click();
      await page.getByRole('button', { name: 'Проверить без выбранных' }).scrollIntoViewIfNeeded();
    },
  ],
  ['safe-mode-found', '?demo=safe-mode#/doctor/check-found'],
  ['safe-mode-unsure', '?demo=safe-mode#/doctor/check-unsure'],
  ['safe-mode-closing', '?demo=safe-mode#/doctor/check-closing'],
  ['dialog-safe-launch', '?demo=safe-mode#/doctor/check-step', click(/^Запустить ещё раз/)],
  ['dialog-safe-finish', '?demo=safe-mode#/doctor/check-step', click('Отменить проверку…')],
  ['search', '#/home', (page) => page.keyboard.press('Control+k')],
  ['welcome', '?demo=first-run', click('Найти игру')],
  ['welcome-runtime', '?demo=first-run', welcome(1)],
  ['welcome-profile', '?demo=first-run', welcome(2)],
  ['empty-home', '?demo=empty#/home'],
  ['empty-mods', '?demo=empty#/mods'],
  ['empty-saves', '?demo=empty#/saves'],
  ['loading', '?demo=loading#/home'],
  ['error', '?demo=error#/home'],
];

// Другой порт нужен, когда рядом проверяется вторая копия репозитория.
const port = Number(process.env.UI_PORT ?? 4317);
const server = await preview({
  root: root.pathname,
  logLevel: 'error',
  preview: { port, strictPort: true, headers: { 'Content-Security-Policy': csp } },
});
const base = `http://localhost:${port}/`;
const browser = await chromium.launch({
  executablePath: process.env.CHROMIUM ?? '/usr/bin/chromium',
});
const problems = [];

async function open(size, url) {
  const context = await browser.newContext({
    viewport: size,
    locale: 'ru-RU',
    reducedMotion: 'reduce',
  });
  context.setDefaultTimeout(5000);
  const page = await context.newPage();
  page.on('pageerror', (e) => problems.push(`${url}: ${e.message}`));
  page.on(
    'console',
    (m) =>
      m.type() === 'error' &&
      !m.location().url.endsWith('/favicon.ico') &&
      problems.push(`${url}: ${m.text()}`),
  );
  await page.goto(base + url);
  await page.evaluate(() => document.fonts.ready);
  await page.waitForTimeout(350);
  return page;
}

/** Ничего не вылезает за окно, а текст кнопок и плашек не обрезан. */
const layout = () => {
  const bad = [];
  const main = document.querySelector('main');
  if (main.scrollWidth > main.clientWidth + 1) bad.push('горизонтальная прокрутка main');
  const scope = document.querySelector('dialog[open]') ?? document.body;
  const edge = scope === document.body ? innerWidth : scope.getBoundingClientRect().right;
  for (const el of scope.querySelectorAll('button, a, .badge, h1, h2, h3, strong, input, select')) {
    const box = el.getBoundingClientRect();
    if (!box.width || el.closest('.sr-only, .skip')) continue;
    const name = `${el.tagName} «${el.textContent.trim().slice(0, 40)}»`;
    if (box.right > edge + 1) bad.push(`${name} за краем`);
    if (el.matches('button, .badge') && el.scrollWidth > el.clientWidth + 2)
      bad.push(`${name} обрезан`);
  }
  for (const cell of scope.querySelectorAll('td')) {
    const { right, width } = cell.getBoundingClientRect();
    if (cell.textContent.trim() && width < 40)
      bad.push(`колонка с «${cell.textContent.trim().slice(0, 40)}» схлопнулась`);
    for (const el of cell.querySelectorAll('a, button, .badge')) {
      const box = el.getBoundingClientRect();
      const name = `«${el.textContent.trim().slice(0, 40)}»`;
      if (box.width && box.right > right + 1) bad.push(`${name} вылезает из ячейки`);
      if (el.matches('.name a') && box.width < 60) bad.push(`${name}: названию не хватает места`);
    }
  }
  for (const el of document.querySelectorAll('main button, main a, main select')) {
    const box = el.getBoundingClientRect();
    if (box.width && box.height < 24 && !el.closest('.hit'))
      bad.push(`мелкая цель ${el.className}`);
  }
  return bad;
};

/** Мастер заполняет окно, шаги и кнопки видны, прокручивается только содержимое шага. */
const wizardFills = () => {
  const bad = [];
  const main = document.querySelector('main');
  const card = document.querySelector('.welcome').getBoundingClientRect();
  if (main.scrollHeight > main.clientHeight + 1) bad.push('страница мастера прокручивается');
  if (main.getBoundingClientRect().bottom - card.bottom > 40) bad.push('под карточкой пусто');
  if (innerWidth - card.right > 40) bad.push('справа от карточки пусто');
  for (const el of document.querySelectorAll('.welcome li, .foot button, .welcome h2')) {
    const { top, bottom } = el.getBoundingClientRect();
    if (top < card.top || bottom > card.bottom + 1) bad.push(`не видно «${el.textContent.trim()}»`);
  }
  const foot = document.querySelector('.foot').getBoundingClientRect();
  if (card.bottom - foot.bottom > 40) bad.push('кнопки не внизу');
  return bad;
};

async function wizardSteps(size) {
  const label = `мастер ${size.width}×${size.height}`;
  for (let step = 0; step < 3; step++) {
    const page = await open(size, '?demo=first-run');
    await welcome(step)(page);
    await page.waitForTimeout(400);
    // Список установок у человека бывает длиннее окна.
    if (step === 0)
      await page.evaluate(() => {
        const last = [...document.querySelectorAll('.choice')].at(-1);
        for (let i = 0; i < 14; i++) last.after(last.cloneNode(true));
      });
    for (const bad of [...(await page.evaluate(wizardFills)), ...(await page.evaluate(layout))])
      problems.push(`${label}, шаг ${step + 1}: ${bad}`);
    if (step === 0) {
      const reached = await page.evaluate(() => {
        const list = document.querySelector('.content');
        list.scrollTop = list.scrollHeight;
        const last = [...list.querySelectorAll('.choice')].at(-1).getBoundingClientRect();
        return list.scrollTop > 0 && last.top < list.getBoundingClientRect().bottom;
      });
      if (!reached) problems.push(`${label}, шаг ${step + 1}: до конца списка не долистать`);
    }
    await page.context().close();
  }
}

/**
 * Масштаб системы уменьшает окно в точках CSS, но не меньше, чем разрешает само окно.
 * Экран открывается один раз и меняет размер: так проверяется и растягивание живого окна.
 */
async function everyWindow() {
  const [minWidth, minHeight] = [1100, 700];
  const all = windows.flatMap((w) =>
    [1, 1.25, 1.5].map((scale) => ({
      width: Math.max(minWidth, Math.round(w.width / scale)),
      height: Math.max(minHeight, Math.round(w.height / scale)),
    })),
  );
  const unique = [...new Map(all.map((s) => [`${s.width}×${s.height}`, s])).entries()];
  const queue = [...screens];
  const next = async () => {
    for (let screen = queue.shift(); screen; screen = queue.shift()) {
      const [name, url, act] = screen;
      const page = await open(sizes[0], url);
      if (act) await act(page);
      for (const [label, size] of unique) {
        await page.setViewportSize(size);
        await page.waitForTimeout(80);
        const bad = await page.evaluate(layout);
        if (name.startsWith('welcome')) bad.push(...(await page.evaluate(wizardFills)));
        problems.push(...bad.map((b) => `${label} ${name}: ${b}`));
      }
      await page.context().close();
    }
  };
  await Promise.all([next(), next(), next(), next()]);
  for (const [, size] of unique) await wizardSteps(size);
}

async function shoot(size) {
  const dir = `${out}${size.width}x${size.height}/`;
  if (shots) mkdirSync(dir, { recursive: true });
  for (const [name, url, act] of screens) {
    const page = await open(size, url);
    if (act) {
      await act(page);
      await page.waitForTimeout(400);
    }
    for (const bad of await page.evaluate(layout))
      problems.push(`${size.width}×${size.height} ${name}: ${bad}`);
    // В высоком окне снимаем то, ради чего оно проверяется.
    if (shots && (size !== tall || /^(welcome|dialog-import)/.test(name)))
      await page.screenshot({ path: `${dir}${name}.jpg`, quality: 88 });
    await page.context().close();
  }
}

async function keyboard() {
  const page = await open(sizes[0], '#/profiles');
  const names = () => page.locator('tbody .name a').allTextContents();
  const focused = () =>
    page.evaluate(() => {
      const el = document.activeElement;
      return {
        label: el.getAttribute('aria-label') ?? el.textContent.trim(),
        outline: getComputedStyle(el).outlineStyle,
      };
    });

  // Каждый шаг Tab показывает рамку фокуса.
  for (let i = 0; i < 25; i++) {
    await page.keyboard.press('Tab');
    const at = await page.evaluate(() => {
      const el = document.activeElement;
      return { tag: el.tagName, outline: getComputedStyle(el).outlineStyle };
    });
    assert.notEqual(at.outline, 'none', `нет рамки фокуса на ${at.tag}, шаг ${i}`);
  }

  // Порядок загрузки: стрелки, фокус остаётся на ручке.
  const before = await names();
  await page.getByRole('button', { name: `Порядок загрузки «${before[0]}»` }).focus();
  await page.keyboard.press('ArrowDown');
  await page.keyboard.press('ArrowDown');
  await page.waitForTimeout(500);
  const after = await names();
  assert.deepEqual(after.slice(0, 3), [before[1], before[2], before[0]]);
  assert.match((await focused()).label, new RegExp(`${before[0]}»: 3`));

  // Порядок загрузки: мышь.
  const handle = page.getByRole('button', { name: `Порядок загрузки «${after[0]}»` });
  const from = await handle.boundingBox();
  const to = await page
    .getByRole('button', { name: `Порядок загрузки «${after[3]}»` })
    .boundingBox();
  await page.mouse.move(from.x + 10, from.y + 20);
  await page.mouse.down();
  await page.mouse.move(from.x + 10, to.y + 30, { steps: 8 });
  await page.mouse.up();
  await page.waitForTimeout(400);
  assert.equal((await names())[3], after[0]);

  // Поиск: Ctrl+K, ввод, Enter; Escape закрывает и возвращает фокус.
  await page.keyboard.press('Control+k');
  await page.keyboard.type('загруз');
  await page.keyboard.press('Enter');
  await page.waitForTimeout(200);
  assert.match(page.url(), /#\/downloads$/);
  const opener = page.getByRole('button', { name: /Поиск модов/ });
  await opener.focus();
  await page.keyboard.press('Enter');
  await page.keyboard.press('Escape');
  assert.equal(await page.locator('dialog').count(), 0);
  assert.match((await focused()).label, /Поиск модов/);

  // Меню: стрелки и Escape.
  await page.goto(`${base}#/profiles`);
  await page.waitForTimeout(400);
  await page.getByRole('button', { name: 'Действия: Vanilla+' }).focus();
  await page.keyboard.press('Enter');
  await page.keyboard.press('ArrowDown');
  assert.equal((await focused()).label, 'Создать копию');
  await page.keyboard.press('Escape');
  assert.equal((await focused()).label, 'Действия: Vanilla+');

  // Список Select: Enter открывает, стрелки меняют активный пункт, Escape закрывает.
  await page.goto(`${base}#/profiles/vanilla`);
  await page.waitForTimeout(400);
  await click('Настройки', 'tab')(page);
  await choose(page, 'Установка игры', 'inst-manual');
  const runtimeCombo = page.getByRole('combobox', { name: 'Среда запуска' });
  await runtimeCombo.focus();
  await page.keyboard.press('Enter');
  assert.equal(await runtimeCombo.getAttribute('aria-expanded'), 'true');
  await page.keyboard.press('End');
  await page.keyboard.press('Enter');
  assert.equal(await runtimeCombo.getAttribute('aria-expanded'), 'false');
  assert.match(await runtimeCombo.textContent(), /Системный Wine/);
  await page.keyboard.press('Enter');
  await page.keyboard.press('Escape');
  assert.equal(await runtimeCombo.getAttribute('aria-expanded'), 'false');
  await page.context().close();
}

try {
  if (matrix) await everyWindow();
  else await Promise.all([...[...sizes, tall].map((s) => shoot(s)), wizardSteps(tall), keyboard()]);
} finally {
  await browser.close();
  await server.close();
}
if (problems.length) {
  console.error([...new Set(problems)].join('\n'));
  process.exit(1);
}
console.log(
  `UI: ${screens.length} состояний × ${matrix ? 'все окна и масштабы' : '3 размера, клавиатура'} — без замечаний`,
);
