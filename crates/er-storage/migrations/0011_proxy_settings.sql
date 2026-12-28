-- Настройки, которые плагин изменил во время игры. Ставятся вместо файла мода, пока тот прежний.
CREATE TABLE proxy_settings (
    profile_id BLOB NOT NULL REFERENCES profiles(id) ON DELETE CASCADE,
    -- Мод или своя DLL.
    owner BLOB NOT NULL,
    name TEXT NOT NULL,
    -- Файл мода, вместо которого они ставятся.
    base TEXT NOT NULL,
    sha256 TEXT NOT NULL,
    contents BLOB NOT NULL,
    PRIMARY KEY (profile_id, owner, name)
);
CREATE TRIGGER proxy_settings_mod AFTER DELETE ON mods
BEGIN DELETE FROM proxy_settings WHERE owner = OLD.id; END;
CREATE TRIGGER proxy_settings_own AFTER DELETE ON own_proxies
BEGIN DELETE FROM proxy_settings WHERE owner = OLD.id; END;

-- База, где 0009 появилась раньше 0008, потеряла триггер вместе с прежней launch_sessions.
DROP TRIGGER IF EXISTS proxy_pending;
CREATE TRIGGER proxy_pending BEFORE UPDATE OF status ON launch_sessions
WHEN NEW.status IN ('completed', 'failed')
 AND EXISTS (SELECT 1 FROM proxy_journal WHERE session_id = NEW.id)
BEGIN SELECT RAISE(ABORT, 'proxy recovery required'); END;
