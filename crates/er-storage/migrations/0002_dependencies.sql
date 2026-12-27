-- Объявленные зависимости (раздел 9) и дата правки профиля для UI.
CREATE TABLE dependencies (
    version_id       BLOB NOT NULL REFERENCES mod_versions (id) ON DELETE CASCADE,
    relation         TEXT NOT NULL,
    -- Имя из источника. Мода с ним в библиотеке может не быть, тогда required_mod_id равен NULL.
    required_mod_ref TEXT NOT NULL,
    required_mod_id  BLOB REFERENCES mods (id) ON DELETE SET NULL,
    version_label    TEXT,
    evidence         TEXT NOT NULL,
    PRIMARY KEY (version_id, relation, required_mod_ref)
) STRICT, WITHOUT ROWID;
CREATE INDEX dependencies_mod ON dependencies (required_mod_id);

ALTER TABLE profiles ADD COLUMN updated_at INTEGER NOT NULL DEFAULT 0;
UPDATE profiles SET updated_at = unixepoch();
