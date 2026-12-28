-- Настройки к прежней версии файла не затираются настройками к новой: `base` входит в ключ.
DROP TRIGGER proxy_settings_mod;
DROP TRIGGER proxy_settings_own;
CREATE TABLE proxy_settings_new (
    profile_id BLOB NOT NULL REFERENCES profiles(id) ON DELETE CASCADE,
    owner BLOB NOT NULL,
    name TEXT NOT NULL,
    base TEXT NOT NULL,
    sha256 TEXT NOT NULL,
    contents BLOB NOT NULL,
    PRIMARY KEY (profile_id, owner, name, base)
);
INSERT INTO proxy_settings_new SELECT * FROM proxy_settings;
DROP TABLE proxy_settings;
ALTER TABLE proxy_settings_new RENAME TO proxy_settings;
CREATE TRIGGER proxy_settings_mod AFTER DELETE ON mods
BEGIN DELETE FROM proxy_settings WHERE owner = OLD.id; END;
CREATE TRIGGER proxy_settings_own AFTER DELETE ON own_proxies
BEGIN DELETE FROM proxy_settings WHERE owner = OLD.id; END;

-- Пока игра не завершена, свои DLL профиля не переключаются, в том числе удалением DLL.
CREATE TRIGGER profile_proxies_in_session_insert BEFORE INSERT ON profile_proxies
WHEN EXISTS (SELECT 1 FROM launch_sessions
             WHERE profile_id = NEW.profile_id AND status NOT IN ('completed', 'failed'))
BEGIN SELECT RAISE(ABORT, 'PROFILE_IN_SESSION'); END;
CREATE TRIGGER profile_proxies_in_session_delete BEFORE DELETE ON profile_proxies
WHEN EXISTS (SELECT 1 FROM launch_sessions
             WHERE profile_id = OLD.profile_id AND status NOT IN ('completed', 'failed'))
BEGIN SELECT RAISE(ABORT, 'PROFILE_IN_SESSION'); END;
