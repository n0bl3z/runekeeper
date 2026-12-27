# Статус

Обновлено: 2026-12-28.

## Готово

**A01** — репозиторий, toolchain, CI-конфигурация, пустая Tauri-оболочка.

**A02** — [ME3 v0.14.0](adr/0001-me3.md). Проверены архивы Linux и Windows, аттестации и безопасные команды Linux CLI. Порядок загрузки и сохранения изучены по коду тега.

**A03, безопасная часть** — [CLI dry-run и тестовый backend](testing/A03.md) строят план для виртуальной установки Linux Steam + Proton. ME3 v0.14.0 прочитал сгенерированный профиль через `profile show --file`.

На Linux x64 прошли `cargo fmt --all --check`, `cargo clippy --workspace --all-targets --locked -- -D warnings`, `cargo test --workspace --locked` (7 тестов er-launch и 1 тест оболочки) и `cargo build --workspace --locked`.

**B01** — `er-core` (модели, правила, структурированные ошибки) и `er-storage` (рабочее пространство, SQLite с миграцией `0001_init`, репозитории для B02–B04). `er-launch` использует ошибки и `RuntimeKind` из `er-core`. В приложении хранилище пока не подключено: команд Tauri нет.

Для B01 на Linux x64 прошли `cargo fmt --all --check`, `cargo clippy --workspace --all-targets --locked -- -D warnings`, `cargo test --workspace --locked` (7 тестов er-core, 14 er-storage, 7 er-launch, 1 оболочки) и `cargo build --workspace --locked`. Код для Windows (пути UTF-16, LocalAppData) не компилировался и не запускался.

**B03** — `er-providers`: импорт локального ZIP. Осмотр архива без распаковки, предпросмотр для UI, распаковка в staging, перенос в библиотеку версий, индекс с SHA-256 и ролями, повтор архива, отмена, уборка после сбоя. Команд Tauri и экранов пока нет, `recover` при старте приложения никто не вызывает.

Для B03 на Linux x64 прошли `cargo fmt --all --check`, `cargo clippy --workspace --all-targets --locked -- -D warnings`, `cargo test --workspace --locked` (в er-providers 11 тестов) и `cargo build --workspace --locked`. Архивы созданы в тестах. Не проверялись: настоящие архивы модов, большие архивы, скорость, Deflate64, заполнение диска посреди записи, отключение питания, Windows.

## Не готово

**Блокер A03** — реальный запуск игры требует согласия владельца на прогон и первое копирование сейва, проверки установки, аккаунта и резервной копии. Работа мода, изоляция сейва и возврат в Vanilla [не проверены](testing/COMPATIBILITY.md). [Инструкция владельцу](testing/A03.md).

Дальнейшие срезы включают поиск установки, профили, экраны из макетов и подключение импорта к UI.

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
