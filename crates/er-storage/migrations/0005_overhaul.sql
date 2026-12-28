-- Содержимое определяется явно. Старым модам не приписываем назначение по составу файлов.
ALTER TABLE mods ADD COLUMN content_kind TEXT NOT NULL DEFAULT 'unknown'
    CHECK (content_kind IN ('ordinary','graphics','utility','overhaul','overhaul_addon',
                             'compatibility_patch','unknown'));
ALTER TABLE mods ADD COLUMN classification_json TEXT
    CHECK ((content_kind = 'unknown' AND classification_json IS NULL) OR
           (classification_json IS NOT NULL AND json_valid(classification_json)
            AND json_extract(classification_json, '$.source') IN ('author','user','recipe')
            AND length(trim(json_extract(classification_json, '$.basis'))) > 0
            AND json_type(classification_json, '$.source') IS 'text'
            AND json_type(classification_json, '$.basis') IS 'text'));
ALTER TABLE mod_versions ADD COLUMN addon_target_json TEXT
    CHECK (addon_target_json IS NULL OR json_valid(addon_target_json));

-- Не трогаем существующие строки, в том числе занятые сессиями 0004.
ALTER TABLE profiles ADD COLUMN overhaul_base_version_id BLOB REFERENCES mod_versions(id);
ALTER TABLE profiles ADD COLUMN launch_strategy_kind TEXT
    CHECK ((overhaul_base_version_id IS NULL AND launch_strategy_kind IS NULL) OR
           (overhaul_base_version_id IS NOT NULL AND mode = 'modded' AND save_policy = 'isolated'
            AND launch_strategy_kind IS NOT NULL
            AND launch_strategy_kind IN ('me3_managed','me2_managed_legacy','import_only')));
ALTER TABLE profiles ADD COLUMN profile_kind TEXT GENERATED ALWAYS AS
    (CASE WHEN overhaul_base_version_id IS NOT NULL THEN 'overhaul'
          WHEN mode = 'vanilla' THEN 'vanilla' ELSE 'modded_vanilla' END) VIRTUAL;
CREATE INDEX profiles_base ON profiles(overhaul_base_version_id);

CREATE TRIGGER overhaul_base_insert BEFORE INSERT ON profiles
WHEN NEW.overhaul_base_version_id IS NOT NULL AND NOT EXISTS (
    SELECT 1 FROM mod_versions v JOIN mods m ON m.id = v.mod_id
    WHERE v.id = NEW.overhaul_base_version_id AND m.content_kind = 'overhaul')
BEGIN SELECT RAISE(ABORT, 'OVERHAUL_BASE_CONFLICT'); END;

CREATE TRIGGER overhaul_base_pinned BEFORE UPDATE OF overhaul_base_version_id ON profiles
WHEN NEW.overhaul_base_version_id IS NOT OLD.overhaul_base_version_id
BEGIN SELECT RAISE(ABORT, 'OVERHAUL_BASE_CONFLICT'); END;

-- Основа никогда не попадает в переставляемый список, даже выключенной.
CREATE TRIGGER overhaul_mod_insert BEFORE INSERT ON profile_mods
WHEN (SELECT content_kind FROM mods WHERE id = NEW.mod_id) = 'overhaul'
BEGIN SELECT RAISE(ABORT, 'OVERHAUL_BASE_CONFLICT'); END;

CREATE TRIGGER overhaul_mod_update BEFORE UPDATE OF mod_id ON profile_mods
WHEN (SELECT content_kind FROM mods WHERE id = NEW.mod_id) = 'overhaul'
BEGIN SELECT RAISE(ABORT, 'OVERHAUL_BASE_CONFLICT'); END;

-- Запрет понижения действует и до первого профиля. Иначе можно было бы
-- переименовать вторую основу в обычный мод, добавить её и обойти проверку.
CREATE TRIGGER overhaul_reclassify BEFORE UPDATE OF content_kind ON mods
WHEN NEW.content_kind <> OLD.content_kind AND (
    (NEW.content_kind = 'overhaul' AND EXISTS (SELECT 1 FROM profile_mods WHERE mod_id = OLD.id))
    OR OLD.content_kind = 'overhaul')
BEGIN SELECT RAISE(ABORT, 'OVERHAUL_BASE_CONFLICT'); END;

CREATE TRIGGER classification_in_session BEFORE UPDATE OF content_kind, classification_json ON mods
WHEN EXISTS (SELECT 1 FROM profile_mods pm JOIN launch_sessions s ON s.profile_id = pm.profile_id
             WHERE pm.mod_id = OLD.id AND s.status NOT IN ('completed','failed'))
BEGIN SELECT RAISE(ABORT, 'PROFILE_IN_SESSION'); END;

CREATE TRIGGER addon_target_in_session BEFORE UPDATE OF addon_target_json ON mod_versions
WHEN EXISTS (SELECT 1 FROM profile_mods pm JOIN launch_sessions s ON s.profile_id = pm.profile_id
             WHERE pm.version_id = OLD.id AND s.status NOT IN ('completed','failed'))
BEGIN SELECT RAISE(ABORT, 'PROFILE_IN_SESSION'); END;
