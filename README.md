# Runekeeper

Локальный менеджер модов Elden Ring (Rust, Tauri 2, Svelte 5, ME3). Название рабочее.

Приложение находит игру, ведёт профили, ставит моды из ZIP, показывает конфликты, скачивает закреплённую ME3 по кнопке, запускает сборку и хранит копии сохранений. Запуск проверен только на искусственной игре. В браузере интерфейс работает на демо-данных. Требования — в [docs/SPEC.md](docs/SPEC.md), состояние — в [docs/STATUS.md](docs/STATUS.md).

## Что нужно

- Rust 1.100.1 (`rust-toolchain.toml`; rustup подхватит сам).
- Node 26.15.0 (`.node-version`), npm 12.2.3.
- Системные зависимости Tauri 2: <https://v2.tauri.app/start/prerequisites/> (Linux — WebKitGTK 4.1; Windows — MSVC Build Tools и WebView2).

## Команды

Из `apps/desktop`:

```sh
npm ci                 # зависимости по package-lock.json
npm run tauri dev      # приложение в режиме разработки
npm run tauri build -- -- --locked   # release-бинарник в ../../target/release/ (без установщиков)
npm run lint           # ESLint и проверка Prettier
npm run format         # форматирование Prettier
npm run check          # svelte-check и TypeScript
npm test               # Vitest
npm run build          # только фронтенд
npm run test:ui        # проверка собранного UI в Chromium (после build); -- --shots обновит снимки
python3 e2e/gate.py --me3 <архив ME3>  # путь MVP в release-сборке, см. docs/testing/B06.md
```

Из корня (сначала нужен `npm run build`, иначе нет `dist/`):

```sh
cargo fmt --all --check
cargo clippy --workspace --all-targets --locked -- -D warnings
cargo test --workspace --locked
```
