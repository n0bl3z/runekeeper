# Матрица проверок ME3

Дата | ОС и среда | ME3 | Игра и мод | Статус | Основание
---|---|---|---|---|---
2026-12-28 | Linux x64, без Steam и Proton, только CLI | 0.14.0 Linux | Виртуальная установка, два пакета и DLL | tested | [Справка и версия](../adr/0001-me3.md), [чтение TOML](A03.md). Игра не запускалась
2026-12-28 | Linux x64, Steam + Proton | 0.14.0 Linux | Elden Ring, версии игры, Proton и мода не выбраны | not tested | [Блокер A03](A03.md)
2026-12-28 | Linux без Steam | 0.14.0 Linux | Elden Ring, ручной путь | unsupported | [Стратегия запуска](../adr/0001-me3.md) требует Steam и запись игры
2026-12-28 | Linux x64, скрипт Proton 11.0-3 без регистрации игры | 0.14.0 Windows | Временный префикс, тестовый PE x64 | tested | [ME3 создал процесс](../adr/0006-proton.md), затем отказ 0x8007007E до входа в EXE
2026-12-28 | Linux x64, Proton вне Steam | 0.14.0 Windows | Elden Ring | not tested | Только с согласием владельца и копией префикса
2026-12-28 | Linux, ручной Wine | 0.14.0 Windows | Elden Ring, версии не выбраны | not tested | [Предложение upstream](../adr/0001-me3.md), эксперимент C02
2026-12-28 | Windows x64, Steam или ручной путь | 0.14.0 Windows | Elden Ring, версии не выбраны | not tested | [Проверен только архив](../adr/0001-me3.md)
2026-12-28 | Steam Deck, Desktop и Game Mode | 0.14.0 Linux | Elden Ring, версии не выбраны | not tested | Устройство не проверено
