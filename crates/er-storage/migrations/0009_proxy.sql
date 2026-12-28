-- Последнее зафиксированное намерение содержит весь оставшийся план восстановления.
CREATE TABLE proxy_journal (
    session_id BLOB PRIMARY KEY NOT NULL REFERENCES launch_sessions(id) ON DELETE CASCADE,
    state TEXT NOT NULL CHECK (json_valid(state))
);

-- Только распознанные настройки с явно закреплённым хешем, не DLL.
CREATE TABLE proxy_backups (
    session_id BLOB NOT NULL REFERENCES launch_sessions(id) ON DELETE CASCADE,
    name TEXT NOT NULL,
    sha256 TEXT NOT NULL,
    contents BLOB NOT NULL,
    PRIMARY KEY (session_id, name)
);

CREATE TRIGGER proxy_pending BEFORE UPDATE OF status ON launch_sessions
WHEN NEW.status IN ('completed', 'failed')
 AND EXISTS (SELECT 1 FROM proxy_journal WHERE session_id = NEW.id)
BEGIN SELECT RAISE(ABORT, 'proxy recovery required'); END;
