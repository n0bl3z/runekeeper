-- Диапазон версий и условия зависимости (раздел 9). version_label по-прежнему точная метка.
ALTER TABLE dependencies ADD COLUMN version_range TEXT;
ALTER TABLE dependencies ADD COLUMN conditions_json TEXT CHECK (json_valid(conditions_json));

-- Safe mode (раздел 10). Копия — обычная строка profiles, поэтому её запускает тот же Launcher.
CREATE TABLE safe_mode_runs (
    id                BLOB PRIMARY KEY NOT NULL CHECK (length(id) = 16),
    -- NULL, если основной профиль удалили посреди проверки: копию всё равно нужно убрать.
    source_profile_id BLOB UNIQUE REFERENCES profiles (id) ON DELETE SET NULL,
    -- Без CASCADE: удалить копию в обход уборки сейва и файлов нельзя.
    copy_profile_id   BLOB NOT NULL UNIQUE REFERENCES profiles (id),
    -- 1 записывается до первого удаления. После сбоя уборка повторяется с начала.
    closing           INTEGER NOT NULL DEFAULT 0 CHECK (closing IN (0, 1)),
    state_json        TEXT NOT NULL CHECK (json_valid(state_json)),
    created_at        INTEGER NOT NULL
) STRICT;
