-- Резервные копии сохранений (B05, разделы 5.2 и 7).
-- profile_id без внешнего ключа: копия и сведения о ней переживают удаление профиля,
-- иначе файлы остались бы на диске, а приложение о них забыло. profile_name — имя на момент копии.
-- account_ref хранит обезличенную ссылку на аккаунт, а не сырой идентификатор папки.

CREATE TABLE save_backups (
    id              BLOB PRIMARY KEY NOT NULL CHECK (length(id) = 16),
    profile_id      BLOB NOT NULL CHECK (length(profile_id) = 16),
    profile_name    TEXT NOT NULL,
    installation_id BLOB NOT NULL REFERENCES installations (id),
    account_ref     TEXT NOT NULL,
    save_name       TEXT NOT NULL,
    source_kind     TEXT NOT NULL,
    save_hash       BLOB NOT NULL CHECK (length(save_hash) = 32),
    bak_hash        BLOB CHECK (length(bak_hash) = 32),
    path            BLOB NOT NULL,
    size            INTEGER NOT NULL CHECK (size >= 0),
    created_at      INTEGER NOT NULL,
    pinned          INTEGER NOT NULL CHECK (pinned IN (0, 1)),
    label           TEXT
) STRICT;
CREATE INDEX save_backups_profile ON save_backups (profile_id, created_at);
CREATE INDEX save_backups_installation ON save_backups (installation_id);
