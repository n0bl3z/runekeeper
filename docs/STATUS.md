# Статус

Обновлено: 2026-12-28.

## Готово

**A01** — репозиторий, toolchain, CI-конфигурация, пустая Tauri-оболочка.

**A02** — [ME3 v0.14.0](adr/0001-me3.md). Проверены архивы Linux и Windows, аттестации и безопасные команды Linux CLI. Порядок загрузки и сохранения изучены по коду тега.

**A03, безопасная часть** — [CLI dry-run и тестовый backend](testing/A03.md) строят план для виртуальной установки Linux Steam + Proton. ME3 v0.14.0 прочитал сгенерированный профиль через `profile show --file`.

На Linux x64 прошли `cargo fmt --all --check`, `cargo clippy --workspace --all-targets --locked -- -D warnings`, `cargo test --workspace --locked` (7 тестов er-launch и 1 тест оболочки) и `cargo build --workspace --locked`.

**B01** — `er-core` (модели, правила, структурированные ошибки) и `er-storage` (рабочее пространство, SQLite с миграцией `0001_init`, репозитории для B02–B04). `er-launch` использует ошибки и `RuntimeKind` из `er-core`. В приложении хранилище пока не подключено: команд Tauri нет.

Для B01 на Linux x64 прошли `cargo fmt --all --check`, `cargo clippy --workspace --all-targets --locked -- -D warnings`, `cargo test --workspace --locked` (7 тестов er-core, 14 er-storage, 7 er-launch, 1 оболочки) и `cargo build --workspace --locked`. Код для Windows (пути UTF-16, LocalAppData) не компилировался и не запускался.

**B02** — `er-platform`: поиск Steam (обычный, Flatpak, дополнительные библиотеки; в Windows — реестр), проверка папки игры и EXE, кандидаты Proton, Wine и prefix, оценка пары «установка + среда» с причинами, сохранение через `er-storage` без дублей. В приложении не подключено: команд Tauri нет.

Для B02 на Linux x64 прошли те же четыре команды; в `er-platform` 18 тестов. Пример `discover` запущен на реальной машине только на чтение: установка вне Steam, обычный Steam с одной библиотекой, три Proton и Wine найдены верно. Игра в библиотеке Steam и Flatpak проверены только на фикстурах. Для Windows `er-platform` с зависимостями прошёл `cargo clippy --target x86_64-pc-windows-msvc`; тесты и чтение реестра в Windows не запускались.

## Не готово

**Блокер A03** — реальный запуск игры требует согласия владельца на прогон и первое копирование сейва, проверки установки, аккаунта и резервной копии. Работа мода, изоляция сейва и возврат в Vanilla [не проверены](testing/COMPATIBILITY.md). [Инструкция владельцу](testing/A03.md).

Дальнейшие срезы включают экраны из макетов и установку модов.

## Проверенные платформы

| Платформа | Состояние |
|---|---|
| Linux x64 (CachyOS, niri/Wayland, WebKitGTK 2.54.6) | lint, check, тесты, clippy, сборка проверены; окно открывалось в release и `tauri dev` |
| Windows | не проверено |
| SteamOS / Steam Deck | не проверено |

**CI ни разу не запускался:** репозитория на GitHub нет. `.github/workflows/ci.yml` проверен только `actionlint`.

## Известные ограничения

- Установщики не собираются (`bundle.active: false`); упаковка — E03.
- Локализации через словари пока нет: в UI нет ни одной видимой строки. Она нужна с первого UI-среза (раздел 10).
