# Следующий шаг: A03

Безопасная часть готова. Повторить `cargo run --locked -p er-launch -- dry-run crates/er-launch/fixtures/steam.toml`.

Только с согласия владельца и после проверки резервной копии пройти [ручную проверку A03](testing/A03.md) с одним простым модом. Зафиксировать версии, отдельный сейв, хеш исходного сейва до и после и результат возврата в Vanilla в [матрице](testing/COMPATIBILITY.md). Пока согласия нет, реальный запуск заблокирован.

# Следующий срез: B06

B01–B05 готовы в ядре. Интерфейсы описаны в [карте проекта](agent-map.md).

- **B06, запуск** — команды `preflight`, `start_session`, `get_session`, `recover_session` поверх `er_launch::Launcher` (раздел «Запуск: команды Tauri» в [карте](agent-map.md)). `recover` вызвать при старте приложения.
- **B06, сохранения** — список копий, восстановление, предложение ротации, копии удалённых профилей (`orphaned_backups`).
- **B06, остаток после B05** — подключить запуск, сохранения и установку ME3:
  1. операции добавить в `apps/desktop/src-tauri/src/core.rs`, команды — в `commands.rs` и список `handler()`;
  2. методы — в `types.ts` (`Backend`), `tauri.ts` и `mock.ts`;
  3. имя функции (`launch`, `saves`, `engine`) добавить в `features` в `get_app_info`: замок исчезнет, кнопке нужен `onclick` (`LaunchDialog.svelte`, `Saves.svelte`, `Settings.svelte`);
  4. новый профиль привязать к установленной ME3 (`Core::create_profile`), замечание `SAVES_NOT_CHECKED` в `Core::analyze_profile` заменить настоящей проверкой сейва;
  5. `backupLimit` сохранять в `settings.rs`: сейчас поле в Настройках закрыто.

Новые миграции — отдельными файлами. `0002` занята B04, `0003` и `0004` — B05.

Новые экраны — по `docs/DESIGN.md`.

Профиль берёт установку из `er_platform::refresh` или `add_manual`, а среду — из `Runner::runtime` и `save_runtime` после выбора пользователя.
