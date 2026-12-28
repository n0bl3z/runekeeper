-- Сведения для сравнения с текущей игрой. Старые снапшоты остаются с неизвестной версией.
ALTER TABLE profile_snapshots ADD COLUMN game_version TEXT;
ALTER TABLE profile_snapshots ADD COLUMN regulation_hash BLOB CHECK (length(regulation_hash) = 32);

-- Разрешение живёт только внутри одной транзакции со снапшотом и правкой профиля.
CREATE TABLE base_transition (
    profile_id BLOB PRIMARY KEY NOT NULL CHECK (length(profile_id) = 16) REFERENCES profiles(id) ON DELETE CASCADE,
    version_id BLOB NOT NULL CHECK (length(version_id) = 16) REFERENCES mod_versions(id)
) STRICT;

DROP TRIGGER overhaul_base_pinned;
CREATE TRIGGER overhaul_base_pinned BEFORE UPDATE OF overhaul_base_version_id ON profiles
WHEN NEW.overhaul_base_version_id IS NOT OLD.overhaul_base_version_id
AND NOT EXISTS (
    SELECT 1 FROM base_transition t
    JOIN mod_versions a ON a.id = OLD.overhaul_base_version_id
    JOIN mod_versions b ON b.id = t.version_id AND b.mod_id = a.mod_id
    WHERE t.profile_id = OLD.id AND t.version_id = NEW.overhaul_base_version_id)
BEGIN SELECT RAISE(ABORT, 'OVERHAUL_BASE_CONFLICT'); END;
