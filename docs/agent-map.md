# Карта проекта

Читать сначала: `AGENTS.md` → `docs/SPEC.md` → `docs/STATUS.md`, `NEXT.md`, `DECISIONS.md`.

| Путь | Что там |
|---|---|
| `Cargo.toml`, `rust-toolchain.toml` | workspace и версия Rust |
| `apps/desktop/src-tauri/src/main.rs` | точка входа Tauri; команд IPC пока нет |
| `apps/desktop/src-tauri/tauri.conf.json` | окно, CSP, сборка |
| `apps/desktop/src-tauri/capabilities/default.json` | разрешения (только шапка окна) |
| `apps/desktop/src-tauri/tests/config.rs` | охраняет заголовок окна и список разрешений |
| `apps/desktop/src/App.svelte` | каркас и выбор экрана; тест рядом в `App.test.ts` |
| `apps/desktop/src/screens/` | по файлу на раздел, карточка мода, первый запуск |
| `apps/desktop/src/components/` | общие компоненты, описаны в `docs/DESIGN.md` |
| `apps/desktop/src/lib/api/` | `types.ts` — контракт с ядром, `mock.ts` — демо-данные, `index.ts` — точка подмены |
| `apps/desktop/src/lib/app.svelte.ts` | общее состояние и `act()` для изменений |
| `apps/desktop/src/lib/i18n/ru.ts` | все строки интерфейса |
| `apps/desktop/src/styles/tokens.css` | цвета, кегли, отступы |
| `apps/desktop/e2e/ui.mjs` | проверка собранного UI в Chromium и снимки |
| `docs/DESIGN.md`, `docs/ui-screenshots/` | правила дизайна и снимки экранов |
| `.github/workflows/ci.yml` | UI и Rust на Linux и Windows; ещё не запускался |
| `docs/ui-reference/` | макеты; не менять |

Команды — в `README.md`. Граф SpannerCG не построен.
