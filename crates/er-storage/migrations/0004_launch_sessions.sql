-- Сессии запуска (B05, разделы 5.2 и 6.2). Строка служит долговечным журналом запуска без proxy:
-- состояние записывается до действия, поэтому после падения видно, что могло успеть произойти.

CREATE TABLE launch_sessions (
    id              BLOB PRIMARY KEY NOT NULL CHECK (length(id) = 16),
    profile_id      BLOB NOT NULL REFERENCES profiles (id) ON DELETE CASCADE,
    installation_id BLOB NOT NULL REFERENCES installations (id),
    snapshot_id     BLOB REFERENCES profile_snapshots (id) ON DELETE CASCADE,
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
    backup_after    BLOB
) STRICT;
CREATE INDEX launch_sessions_profile ON launch_sessions (profile_id, started_at);
CREATE INDEX launch_sessions_snapshot ON launch_sessions (snapshot_id);
-- Вторая незавершённая сессия на установке невозможна даже в обход файловой блокировки.
CREATE UNIQUE INDEX launch_sessions_active ON launch_sessions (installation_id)
    WHERE status NOT IN ('completed', 'failed');

-- Раздел 6.2, п. 6: профиль незавершённой сессии нельзя менять и удалять.
CREATE TRIGGER profile_in_session_update BEFORE UPDATE ON profiles
WHEN EXISTS (SELECT 1 FROM launch_sessions
             WHERE profile_id = OLD.id AND status NOT IN ('completed', 'failed'))
BEGIN SELECT RAISE(ABORT, 'PROFILE_IN_SESSION'); END;
CREATE TRIGGER profile_in_session_delete BEFORE DELETE ON profiles
WHEN EXISTS (SELECT 1 FROM launch_sessions
             WHERE profile_id = OLD.id AND status NOT IN ('completed', 'failed'))
BEGIN SELECT RAISE(ABORT, 'PROFILE_IN_SESSION'); END;
