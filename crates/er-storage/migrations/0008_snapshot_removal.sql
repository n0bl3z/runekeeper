-- Удаление старого снимка из истории профиля не стирает историю сессий
-- и выбранный аккаунт сохранений (account_ref).

-- Во время ALTER TABLE SQLite проверяет триггеры профилей из 0004/0005.
-- Сохраняем строки во временной таблице и сразу создаём таблицу с прежним именем.
CREATE TEMP TABLE saved_sessions AS SELECT rowid AS old_rowid, * FROM launch_sessions;
DROP TABLE launch_sessions;

CREATE TABLE launch_sessions (
    id              BLOB PRIMARY KEY NOT NULL CHECK (length(id) = 16),
    profile_id      BLOB NOT NULL REFERENCES profiles (id) ON DELETE CASCADE,
    installation_id BLOB NOT NULL REFERENCES installations (id),
    snapshot_id     BLOB REFERENCES profile_snapshots (id) ON DELETE SET NULL,
    account_ref     TEXT,
    status          TEXT NOT NULL,
    started_at      INTEGER NOT NULL,
    launched_at     INTEGER,
    ended_at        INTEGER,
    error_code      TEXT,
    exit_code       INTEGER,
    launcher_json   TEXT CHECK (json_valid(launcher_json)),
    game_json       TEXT CHECK (json_valid(game_json)),
    -- Без внешних ключей: ротация может удалить копию раньше записи о сессии.
    backup_before   BLOB,
    backup_after    BLOB,
    -- Среда запуска: снимок могут удалить, а выбор аккаунта действует только для неё.
    runtime_id      BLOB
) STRICT;

INSERT INTO launch_sessions (
    rowid, id, profile_id, installation_id, snapshot_id, account_ref, status,
    started_at, launched_at, ended_at, error_code, exit_code, launcher_json,
    game_json, backup_before, backup_after
)
SELECT
    old_rowid, id, profile_id, installation_id, snapshot_id, account_ref, status,
    started_at, launched_at, ended_at, error_code, exit_code, launcher_json,
    game_json, backup_before, backup_after
FROM saved_sessions
ORDER BY old_rowid;
DROP TABLE saved_sessions;

UPDATE launch_sessions SET runtime_id = (
    SELECT unhex(replace(json_extract(p.manifest_json, '$.profile.runtime_id'), '-', ''))
    FROM profile_snapshots p WHERE p.id = launch_sessions.snapshot_id
);

CREATE INDEX launch_sessions_profile ON launch_sessions (profile_id, started_at);
CREATE INDEX launch_sessions_snapshot ON launch_sessions (snapshot_id);
CREATE UNIQUE INDEX launch_sessions_active ON launch_sessions (installation_id)
    WHERE status NOT IN ('completed', 'failed');

-- Нельзя удалить снимок незавершённой сессии или профиля, занятого сессией / восстановлением.
CREATE TRIGGER snapshot_in_session_delete BEFORE DELETE ON profile_snapshots
WHEN EXISTS (
    SELECT 1 FROM launch_sessions
    WHERE (snapshot_id = OLD.id OR profile_id = OLD.profile_id)
      AND status NOT IN ('completed', 'failed')
)
BEGIN SELECT RAISE(ABORT, 'PROFILE_IN_SESSION'); END;

-- Снимки диагностической копии нужны открытому поиску и его уборке после сбоя.
CREATE TRIGGER snapshot_in_safe_mode_delete BEFORE DELETE ON profile_snapshots
-- При каскаде от удаления профиля действует внешний ключ safe_mode_runs (0007).
WHEN EXISTS (
    SELECT 1 FROM safe_mode_runs r JOIN profiles p ON p.id = r.copy_profile_id
    WHERE r.copy_profile_id = OLD.profile_id
)
BEGIN SELECT RAISE(ABORT, 'SAFE_MODE_ACTIVE'); END;
