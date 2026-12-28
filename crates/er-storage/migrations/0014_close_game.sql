-- Закрытие игры из лаунчера. Просьба лежит в БД: сессию может вести другой процесс, и она
-- должна пережить перезапуск лаунчера. Пишется отдельно от остального состояния сессии.
ALTER TABLE launch_sessions ADD COLUMN close_state TEXT
    CHECK (close_state IN ('hung', 'kept', 'requested'));
-- Для hung — когда игра закроется сама, для остальных — когда человек решил.
ALTER TABLE launch_sessions ADD COLUMN close_at INTEGER;
