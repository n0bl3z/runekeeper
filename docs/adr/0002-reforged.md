# ADR 0002. Исследование Elden Ring Reforged (ERR) для среза O03

Подготовлено 28 декабря 2026 года. Только исследование по открытым страницам и текстовым файлам репозиториев; архивы мода, лаунчеры и EXE не скачивались и не запускались, обход защиты от автоматического доступа не выполнялся.

**Итог:** для конкретного текущего релиза Elden Ring Reforged основные первоисточники автора на Nexus Mods недоступны для автоматического чтения (Cloudflare `HTTP 403`). По открытым репозиториям команды подтверждён только вспомогательный проект (`ERR-Debug-Tool-Resources`) и собственный форк ME3 (`ividyon/me3`, ветка `me3-reforged`) с нестандартными расширениями (`ME3_ATTACH_CONFIG`, `--log-dir`). Честный статус на данном этапе — **`import_only`** (локальную копию пользователя можно осмотреть и сохранить в библиотеке через O02 как `importable`, но встроенного рецепта нет, `configured` не присваивается, кнопка `Play` заблокирована).

## 1. Проверенные источники и доступность

| Источник | Результат открытия | Примечание |
|---|---|---|
| [Nexus Mods 541](https://www.nexusmods.com/eldenring/mods/541) | `HTTP 403` (`cf-mitigated: challenge`, Cloudflare) | Недоступно, обход не выполнялся |
| [Nexus Mods 541 — docs](https://www.nexusmods.com/eldenring/mods/541?tab=docs) | `HTTP 403` (`cf-mitigated: challenge`, Cloudflare) | Раздел 11 дополнения; недоступно |
| [Nexus Mods 541 — установка аддонов](https://www.nexusmods.com/eldenring/mods/541?tab=docs&topic_id=12206578) | `HTTP 403` (`cf-mitigated: challenge`, Cloudflare) | Раздел 11 дополнения; недоступно |
| [Nexus Mods 541 — docs (BH=1)](https://www.nexusmods.com/eldenring/mods/541?BH=1&tab=docs) | `HTTP 403` (`cf-mitigated: challenge`, Cloudflare) | Раздел 11 дополнения; недоступно |
| [Fandom Wiki (eldenringreforged)](https://eldenringreforged.fandom.com/wiki/ELDEN_RING_Reforged_Wiki) | `HTTP 403` (`cf-mitigated: challenge`, Cloudflare) | Недоступно; сторонний wiki-хостинг |
| [Fandom Wiki (eldenthrall)](https://eldenthrall.fandom.com/wiki/Elden_Ring_Reforged_Wiki) | `HTTP 403` (`cf-mitigated: challenge`, Cloudflare) | Недоступно; сторонний wiki-хостинг |
| [GitHub-организация reforged-team](https://github.com/reforged-team) | `HTTP 200` | Единственный публичный репозиторий: `ERR-Debug-Tool-Resources`; в профиле указан сайт `nexusmods.com/eldenring/mods/541` |
| [ERR-Debug-Tool-Resources — README](https://github.com/reforged-team/ERR-Debug-Tool-Resources/blob/main/README.md) и [релизы](https://github.com/reforged-team/ERR-Debug-Tool-Resources/releases) | `HTTP 200` | Ресурсы для Erd-Tools, контрибьюторы `ividyon` и `facufierro` |
| [Ko-fi Kirnifr](https://ko-fi.com/kirnifr) | `HTTP 200` | Страница поддержки автора (`Kirnifr`); ссылка на `nexusmods.com/eldenring/mods/541`, технической документации релизов нет |
| [ividyon/me3 (ветка `me3-reforged`)](https://github.com/ividyon/me3/tree/me3-reforged) и [сравнение с `main`](https://github.com/ividyon/me3/compare/main...me3-reforged) | `HTTP 200` | Форк ME3 от разработчика ERR `ividyon` |
| [garyttierney/me3 PR #878](https://github.com/garyttierney/me3/pull/878) | `HTTP 200` | Открытый PR `ividyon`: «(ignore) PR to use me3 pipelines for Reforged build» |
| [garyttierney/me3 #683](https://github.com/garyttierney/me3/issues/683), [#653](https://github.com/garyttierney/me3/issues/653), [#763](https://github.com/garyttierney/me3/issues/763), [#823](https://github.com/garyttierney/me3/issues/823), [#601](https://github.com/garyttierney/me3/issues/601), [PR #916](https://github.com/garyttierney/me3/pull/916) | `HTTP 200` | Обсуждения и технические детали ME3 |
| [vswarte/alt-saves](https://github.com/vswarte/alt-saves) ([README](https://raw.githubusercontent.com/vswarte/alt-saves/master/README.md)) | `HTTP 200` | Предыдущий механизм альтернативных сохранений (архивирован в пользу ME3) |

## 2. Таблица фактов для текущего релиза

| Параметр | Подтверждённый факт | Статус источника | Ссылки |
|---|---|---|---|
| 1. Версия и дата текущего релиза | Точная версия и дата текущего основного релиза ERR не подтверждены из-за `HTTP 403` на Nexus Mods 541. Последний тег вспомогательного репозитория `ERR-Debug-Tool-Resources` — `v2.2.1.1` от `2026-03-09`, что не доказывает актуальную версию самого мода. | **неизвестно** (для основного мода); **прочитано в файле репозитория** (для `ERR-Debug-Tool-Resources`) | [Nexus Mods 541](https://www.nexusmods.com/eldenring/mods/541), [релизы ERR-Debug-Tool-Resources](https://github.com/reforged-team/ERR-Debug-Tool-Resources/releases) |
| 2. Версия игры и DLC | Точная требуемая версия Elden Ring (1.16.x / 1.17.x) и обязательность DLC (`Shadow of the Erdtree`, `Tarnished Edition`) для текущего релиза не подтверждены. В `ERR-Debug-Tool-Resources` присутствуют списки предметов DLC (`Resources/Items/DLC/*`, `SpiritAshesDLC.txt`), что указывает на наличие DLC-контента в экосистеме мода, но не доказывает, является ли DLC обязательным для запуска. | **неизвестно** (требования релиза); **прочитано в файле репозитория** (наличие DLC-списков в ресурсах Erd-Tools) | [ERR-Debug-Tool-Resources](https://github.com/reforged-team/ERR-Debug-Tool-Resources), [ItemCategories.txt](https://raw.githubusercontent.com/reforged-team/ERR-Debug-Tool-Resources/main/Resources/ItemCategories.txt), [Nexus Mods 541 — docs](https://www.nexusmods.com/eldenring/mods/541?tab=docs) |
| 3. Состав компонентов и пути | Точное дерево файлов, список пакетов, native DLL и конфигов текущего релиза не открывались (архив не скачивался, открытого репозитория файлов сборки нет, Nexus Mods 541 вернул `HTTP 403`). | **неизвестно** | [Nexus Mods 541](https://www.nexusmods.com/eldenring/mods/541), [reforged-team](https://github.com/reforged-team) |
| 4. Движок и его версия | Точный движок, поставляемый в текущем публичном релизе (штатный ME3, форк `ividyon/me3` или legacy ME2), не подтверждён из README релиза. Однако разработчик ERR `ividyon` ведёт ветку `me3-reforged` в форке `ividyon/me3` (коммиты по `2026-09-26`) и открыл PR `garyttierney/me3#878` («PR to use me3 pipelines for Reforged build»). Форк добавляет крейт `crates/mod-host-api` (переменная окружения `ME3_ATTACH_CONFIG` с сериализованным `AttachConfig`), флаг CLI `--log-dir`, откат `mem_patch_heap_size` / правок `mimalloc.rs` и `dearxan 0.5.6`. | **прочитано в файле репозитория** (форк `ividyon/me3` и PR #878); **неизвестно** (что именно включено в текущий релиз на Nexus Mods) | [PR #878](https://github.com/garyttierney/me3/pull/878), [сравнение `main...me3-reforged`](https://github.com/ividyon/me3/compare/main...me3-reforged), [mod-host-api/src/lib.rs](https://github.com/ividyon/me3/blob/me3-reforged/crates/mod-host-api/src/lib.rs), [cli/src/config.rs](https://github.com/ividyon/me3/blob/me3-reforged/crates/cli/src/config.rs) |
| 5. Действия авторского лаунчера и обязательные шаги | В `docs/OVERHAUL_SUPPORT_ADDENDUM.md` §4.3 со ссылкой на документацию Nexus Mods отмечено, что встроенный launcher EXE перезаписывает конфиг ModEngine2, а автор также описывает самостоятельную настройку ModEngine2/Metis. Перепроверить актуальный список действий лаунчера (включая возможную генерацию профиля ME3, копирование конфигов, проверку DLC/версии или резервное копирование сейвов) по первоисточнику текущего релиза не удалось (`HTTP 403`). | **неизвестно** (для текущего релиза; первоисточник закрыт Cloudflare `HTTP 403`) | [Nexus Mods 541 — docs](https://www.nexusmods.com/eldenring/mods/541?BH=1&tab=docs) |
| 6. Порядок загрузки | Точный порядок пакетов и native DLL текущего релиза не подтверждён. | **неизвестно** | [Nexus Mods 541 — docs](https://www.nexusmods.com/eldenring/mods/541?tab=docs) |
| 7. Механизм и имя отдельного сейва | В `docs/OVERHAUL_SUPPORT_ADDENDUM.md` §6 упомянуто документированное имя `ER0000.err`, а в [garyttierney/me3 #653](https://github.com/garyttierney/me3/issues/653) сторонний пользователь упоминал использование `vswarte/alt-saves` (автор `alt-saves` прекратил поддержку мода в пользу встроенного `savefile` в ME3). Фактический механизм изоляции в **текущем** релизе ERR (встроенный `savefile` ME3, собственная DLL или `alt-saves`, точное имя/расширение и поведение при нескольких профилях) напрямую из документации автора не подтверждён. | **неизвестно** (для текущего релиза); **прочитано в файле репозитория** (прекращение поддержки `vswarte/alt-saves`) | [Nexus Mods 541 — docs](https://www.nexusmods.com/eldenring/mods/541?tab=docs), [me3 #653](https://github.com/garyttierney/me3/issues/653), [alt-saves README](https://raw.githubusercontent.com/vswarte/alt-saves/master/README.md) |
| 8. Совместимые дополнения | Официальная страница установки дополнительных модов (`topic_id=12206578`) вернула `HTTP 403`. В [garyttierney/me3 #823](https://github.com/garyttierney/me3/issues/823) обращение «Reforged with Convergence» оказалось проверочным тикетом автора ME3 (не реальной совместимостью). Официально подтверждён только вспомогательный набор ресурсов [ERR-Debug-Tool-Resources](https://github.com/reforged-team/ERR-Debug-Tool-Resources) для Elden Ring Debug Tool (внешняя утилита, не пакет ME3). | **неизвестно** (для дополнений и Seamless Co-op); **прочитано в файле репозитория** (для `ERR-Debug-Tool-Resources` и `#823`) | [Nexus Mods 541 — аддоны](https://www.nexusmods.com/eldenring/mods/541?tab=docs&topic_id=12206578), [ERR-Debug-Tool-Resources README](https://github.com/reforged-team/ERR-Debug-Tool-Resources/blob/main/README.md), [me3 #823](https://github.com/garyttierney/me3/issues/823) |
| 9. Условия использования файлов | Раздел Permissions / лицензия основного мода на Nexus Mods 541 недоступны (`HTTP 403`). По правилам `docs/SPEC.md` и `docs/OVERHAUL_SUPPORT_ADDENDUM.md` Runekeeper не перепаковывает и не распространяет файлы мода; пользователь импортирует собственную легитимную копию. | **неизвестно** | [Nexus Mods 541](https://www.nexusmods.com/eldenring/mods/541) |
| 10. Особенности Linux | Официальной инструкции автора по Linux прочитать не удалось (`HTTP 403`). В трекере ME3 зафиксированы два релевантных кейса: 1) сам `ividyon` заводил [me3 #683](https://github.com/garyttierney/me3/issues/683) о молчании при замене `cs_smain.bnk` на Linux в ME3 v0.10.1 (issue закрыт); 2) пользователь при тесте с Reforged заводил [me3 #763](https://github.com/garyttierney/me3/issues/763) на Linux (в логе ME3 v0.11.0 видны опции `start_online: Some(true)` и `disable_arxan: Some(true)` и ошибка обнаружения `proton_11`, исправлено в [#764](https://raw.githubusercontent.com/garyttierney/me3/v0.14.0/CHANGELOG.md) до v0.14.0). Требует ли текущий релиз ERR на Linux `disable_arxan`, `mem_patch`, кастомный форк ME3 или особые переменные Proton — не подтверждено. | **прочитано у автора** (`ividyon` в `#683`); **прочитано в файле репозитория** (`CHANGELOG.md` ME3 v0.14.0); **неизвестно** (актуальная инструкция ERR для Linux) | [me3 #683](https://github.com/garyttierney/me3/issues/683), [me3 #763](https://github.com/garyttierney/me3/issues/763), [ME3 v0.14.0 CHANGELOG](https://raw.githubusercontent.com/garyttierney/me3/v0.14.0/CHANGELOG.md), [Nexus Mods 541 — docs](https://www.nexusmods.com/eldenring/mods/541?tab=docs) |

## 3. Сверка с возможностями ME3 v0.14.0 (`docs/adr/0001-me3.md`)

По [схеме профиля v0.14.0](https://github.com/garyttierney/me3/blob/v0.14.0/schemas/mod-profile.md), [mod-protocol/src/lib.rs](https://github.com/garyttierney/me3/blob/v0.14.0/crates/mod-protocol/src/lib.rs) и [mod-host/src/savefile.rs](https://github.com/garyttierney/me3/blob/v0.14.0/crates/mod-host/src/savefile.rs):

1. **Критическое расхождение с форком `ividyon/me3`:** в официальном `garyttierney/me3` v0.14.0 **отсутствуют** переменная окружения `ME3_ATTACH_CONFIG` (из `ividyon/me3` `crates/mod-host-api`) и CLI-флаг `--log-dir` (из `ividyon/me3` `crates/cli/src/config.rs`). Если нативные DLL актуального релиза ERR читают `ME3_ATTACH_CONFIG`, запуск через штатный ME3 v0.14.0 не сработает без апстрима этой функции или явной поддержки/блокировки.
2. **Расширенные опции профиля ME3 v0.14.0:** `ModProfileV1` поддерживает `disable_arxan`, `mem_patch` (алиас `patch_mem`), `mem_patch_heap_size`, `savefile_exts` (добавлено в [PR #916](https://github.com/garyttierney/me3/pull/916) в v0.14.0), `debug_properties`, а для `[[natives]]` — `optional`, `initializer` (`delay`/`function`), `finalizer`, `load_early`. В `crates/er-launch/src/lib.rs` (Runekeeper) сейчас генерируются только `profileVersion`, `savefile`, `start_online = false`, `supports`, `packages`, `natives` (`path`, `load_after`) без этих полей.
3. **`start_online`:** по правилам `docs/SPEC.md` §6.1 и `docs/adr/0001-me3.md` Runekeeper принудительно передаёт `start_online = false` и `--online=false`. Если в авторском профиле ERR (как видно в стороннем логе `#763`) указано `start_online = true`, это прямое противоречие, которое должно быть разобрано до допуска запуска (например, для приватного сервера или ошибочной настройки — в Runekeeper официальный онлайн с модами запрещён).
4. **Linux / Steam / Proton:** по `docs/adr/0001-me3.md` нативный ME3 v0.14.0 на Linux требует зарегистрированную игру в Steam; поддержка `proton_11` и фиксы звука на Linux вошли в ветку до v0.14.0, но совместимость самого ERR на Linux с v0.14.0 не проверялась.
5. **Откат `mem_patch` в `ividyon/me3`:** 8 сентября 2026 года в `ividyon/me3` откатывались изменения `mem_patch_heap_size` / `mimalloc.rs` (в upstream v0.14.0 они присутствуют, а `dearxan` обновлён до `0.5.7`). Поведение `mem_patch` с ERR в v0.14.0 требует отдельной проверки.

## 4. Сверка со схемой рецепта O02 (`docs/agent-map.md`)

Проверка по `crates/er-core/src/managed.rs`, `crates/er-providers/src/managed/{discover,plan,registry,settings}.rs` и `crates/er-launch/src/input.rs`:

### Чего не хватает текущей схеме O02 и `er-launch` для Reforged

1. **Пробелы парсеров ME3/ME2 (`discover.rs`):**
   - `parse_me3` объявлен с `#[serde(deny_unknown_fields)]` и не принимает: алиасы `[[package]]` / `[[native]]` и `source`, поля ME3 v0.14.0 `disable_arxan`, `mem_patch` / `patch_mem`, `mem_patch_heap_size`, `savefile_exts`, `debug_properties`, `supports.since`, а также поля `[[natives]]` (`optional`, `initializer`, `finalizer`, `load_early`). Кроме того, `relative()` отклоняет пути с `..` (например `./../mod`), даже когда они не выходят за корень архива.
   - `parse_me2` также объявлен с `#[serde(deny_unknown_fields)]` только для минимального шаблона `config_eldenring.toml` ([ModEngine2](https://raw.githubusercontent.com/soulsmods/ModEngine2/main/installer/dist/config_eldenring.toml)); любые дополнительные секции/ключи в legacy-конфиге (если релиз ещё использует ME2) вызовут отказ.
2. **Недостаточность `SaveMethod` и связки с `er-launch`:**
   - `SaveMethod` содержит только enum (`Unknown`, `DocumentedNative`, `Me3Isolated`) без описания фактического имени/расширения сейва (например `ER0000.err`), списка `savefile_exts` и ответа на вопрос, допускает ли механизм независимые сейвы у двух профилей одной основы (`docs/OVERHAUL_SUPPORT_ADDENDUM.md` §6).
   - `er_launch::prepare_launch` (`crates/er-launch/src/input.rs`) пока не читает `ManagedOverhaulManifest` из `profile.settings`, ожидает только раскладку B03 (`dir/package` и `load_points`) и всегда подставляет `rk-<uuid>.sl2`.
3. **Требования к движку и игре (`Requirements`):**
   - Нет поля для требования расширений/особенностей движка (например, зависимости от `ME3_ATTACH_CONFIG` форка `ividyon/me3` или флагов профиля `disable_arxan` / `mem_patch`).
   - `Requirements.game_versions` сверяется с PE `FILEVERSION` (`2.x.x.x`), тогда как авторы указывают номер патча игры (`1.16.x`/`1.17.x`). Проверка `dlc` в `plan.rs` всегда выдаёт `DLC_UNCONFIRMED`, поскольку `er-platform` ещё не определяет установленные DLC.
   - `registry::validate` запрещает `?` и `#` в `source_url`, из-за чего нельзя записать прямую ссылку вида `https://www.nexusmods.com/eldenring/mods/541?tab=docs`.
4. **Ограничения `settings.rs` и `registry.rs`:**
   - `Role::Config` принимает только `.ini` и `.toml`, а `settings.rs` редактирует только существующие `bool` и `i64` (без `f64`, строк и учёта UTF-8 BOM в начале `.ini`).

### Честный статус поддержки

- **Текущий статус для Elden Ring Reforged:** **`import_only`** (`LaunchStrategy::ImportOnly`, кнопка `Play` заблокирована).
- В мастере O02 локально полученный пользователем архив или каталог можно принять в библиотеку со статусом **`importable`**, но готовый встроенный рецепт (`configured`) **нельзя** публиковать до получения и разбора документации/состава конкретного релиза.

## 5. Неизвестно и неподтверждённые сведения

### Неизвестно (не удалось проверить по открытым официальным источникам)

- Точная версия, дата и `file_id` актуального релиза ERR на Nexus Mods 541.
- Требуемая версия Elden Ring (номер патча и PE `FILEVERSION`) и обязательность DLC (`Shadow of the Erdtree`, `Tarnished Edition`).
- Полное дерево файлов, список пакетов, native DLL, опциональных аддонов и конфигов.
- Использует ли текущий публичный релиз штатный ME3, форк `ividyon/me3` (с `ME3_ATTACH_CONFIG`) или legacy ME2, и требуются ли `disable_arxan` / `mem_patch`.
- Что именно выполняет авторский launcher EXE/скрипт и есть ли шаги, которые нельзя выразить декларативным рецептом (например, генерация ресурсов, пересборка конфигов или обязательная подготовка файлов).
- Точный порядок загрузки пакетов и DLL.
- Актуальный механизм и имя отдельного сейва (и совместимость с несколькими профилями ERR).
- Официальный список совместимых дополнений и условия совместимости с Seamless Co-op.
- Условия лицензии / Permissions для файлов мода.
- Официальные требования и известные проблемы для Linux / Steam Deck.

### Отделённые неподтверждённые сведения (не считаются доказанными фактами)

Из обрывков вторичных страниц/поисковых сниппетов и обсуждений, которые **не удалось** перепроверить по первоисточнику из-за Cloudflare `HTTP 403` на Nexus Mods и Fandom:
- Упоминания серий версий `v2.3.x` (например `v2.3.9.1` / `v2.3.11.x`), наличия `ReforgedLauncher.exe`, каталогов `dll` / `addons` и автоматического бэкапа сейвов — **не подтверждены** открытием первоисточника.
- Упоминание `ER0000.err` и перезаписи конфига ModEngine2 в `docs/OVERHAUL_SUPPORT_ADDENDUM.md` §4.3 и §6 — относится к более ранней редакции документации и требует перепроверки на текущем релизе.

## 6. Что нужно проверить на настоящей установке (после получения локального релиза владельцем)

1. Прочитать `README` / `CHANGELOG` и все `.me3` / `.toml` / `.bat` / `.sh` (как текст, без запуска!) внутри легитимно скачанной владельцем копии текущего релиза ERR; зафиксировать точную версию, дату, SHA-256 и структуру.
2. Проверить, какие native DLL входят в комплект и обращается ли какая-либо из них к `ME3_ATTACH_CONFIG` (или другим отличиям `ividyon/me3` от `garyttierney/me3` v0.14.0).
3. Проверить, есть ли в авторском лаунчере обязательные операции препроцессинга (если да — оставить статус `import_only`).
4. Собрать декларативный профиль ME3 без запуска авторского лаунчера и проверить его командой `me3 profile show --file ...` (dry-run).
5. Только с согласия владельца и после проверенного бэкапа `ER0000.sl2`:
   - проверить запуск через закреплённый ME3 v0.14.0 на Linux Steam + Proton (и отдельно на Windows, когда появится стенд);
   - проверить звук (`cs_smain.bnk` и др.), стабильность с `disable_arxan` / `mem_patch`, и работу всех DLL;
   - проверить создание и изоляцию отдельного сейва (`ER0000.err` или иной подтверждённый файл), неизменность SHA-256 исходного `ER0000.sl2` и чистый возврат в Vanilla;
   - проверить поведение двух отдельных профилей ERR (делят ли они один сейв).

## 7. Предложение следующего шага

1. Не добавлять встроенный рецепт Reforged в `recipes.json` вслепую и сохранить блокировку запуска (`import_only`).
2. Запросить у владельца (или получить при следующем интерактивном сеансе с его локальной копией ERR) только текстовые метаданные текущего релиза: версию, `README`/`CHANGELOG`, список путей, авторский `.me3`/`.toml` и текст скриптов запуска (без исполнения EXE/скриптов).
3. Параллельно в рамках доработки O02/O03 закрыть общие пробелы парсера ME3 (`discover.rs` — алиасы `[[package]]`/`[[native]]`, поля ME3 v0.14.0, безопасное разрешение `../` внутри корня), `SaveMethod` и `er_launch::prepare_launch`, которые блокируют и Reforged, и The Convergence (см. `docs/adr/0003-convergence.md`).
