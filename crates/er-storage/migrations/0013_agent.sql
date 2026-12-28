-- Управление через ИИ: журнал действий агента и запросы согласия, на которые отвечает человек в окне.
CREATE TABLE agent_log (
    -- AUTOINCREMENT: номер не повторяется после удаления старых строк, по нему окно узнаёт об изменениях.
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    at INTEGER NOT NULL,
    tool TEXT NOT NULL,
    subject TEXT NOT NULL,
    -- NULL, если действие удалось.
    code TEXT,
    changed INTEGER NOT NULL
);
CREATE TABLE agent_requests (
    -- Номер плана, для которого нужно согласие.
    id BLOB PRIMARY KEY NOT NULL,
    created_at INTEGER NOT NULL,
    title TEXT NOT NULL,
    details_json TEXT NOT NULL,
    -- NULL, пока человек не ответил.
    approved INTEGER
);
