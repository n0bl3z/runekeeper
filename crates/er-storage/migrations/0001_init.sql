-- Применённую миграцию не менять: sqlx сверяет её контрольную сумму. Изменения схемы — новым файлом.
-- UUID и SHA-256 — BLOB. Пути ОС — BLOB: байты на Unix, UTF-16LE на Windows. Даты — секунды Unix.

CREATE TABLE installations (
    id              BLOB PRIMARY KEY NOT NULL CHECK (length(id) = 16),
    game_id         TEXT NOT NULL,
    source_kind     TEXT NOT NULL,
    exe_path        BLOB NOT NULL UNIQUE,
    game_root       BLOB NOT NULL,
    display_name    TEXT NOT NULL,
    version         TEXT,
    exe_hash        BLOB CHECK (length(exe_hash) = 32),
    regulation_hash BLOB CHECK (length(regulation_hash) = 32),
    steam_library   BLOB,
    steam_app_id    INTEGER,
    status          TEXT NOT NULL
) STRICT;

CREATE TABLE runtimes (
    id                BLOB PRIMARY KEY NOT NULL CHECK (length(id) = 16),
    kind              TEXT NOT NULL,
    runner_path       BLOB,
    runner_version    TEXT,
    prefix_path       BLOB,
    work_dir          BLOB,
    steam_dir         BLOB,
    steam_runtime     TEXT,
    capabilities_json TEXT NOT NULL CHECK (json_valid(capabilities_json))
) STRICT;
-- NULL в UNIQUE не равны друг другу, поэтому заменяем их пустым значением.
CREATE UNIQUE INDEX runtimes_identity ON runtimes (
    kind, ifnull(runner_path, x''), ifnull(prefix_path, x''), ifnull(steam_dir, x'')
);

CREATE TABLE engine_versions (
    id            BLOB PRIMARY KEY NOT NULL CHECK (length(id) = 16),
    engine        TEXT NOT NULL,
    version       TEXT NOT NULL,
    target        TEXT NOT NULL,
    artifact_hash BLOB NOT NULL CHECK (length(artifact_hash) = 32),
    path          BLOB NOT NULL,
    status        TEXT NOT NULL,
    UNIQUE (engine, version, target)
) STRICT;

CREATE TABLE mods (
    id              BLOB PRIMARY KEY NOT NULL CHECK (length(id) = 16),
    name            TEXT NOT NULL,
    author          TEXT,
    provider        TEXT NOT NULL,
    provider_game   TEXT,
    provider_mod_id TEXT,
    source_url      TEXT,
    created_at      INTEGER NOT NULL
) STRICT;
CREATE UNIQUE INDEX mods_provider_identity
    ON mods (provider, ifnull(provider_game, ''), provider_mod_id)
    WHERE provider_mod_id IS NOT NULL;

CREATE TABLE mod_versions (
    id               BLOB PRIMARY KEY NOT NULL CHECK (length(id) = 16),
    mod_id           BLOB NOT NULL REFERENCES mods (id),
    version_label    TEXT NOT NULL,
    provider_file_id TEXT,
    archive_hash     BLOB CHECK (length(archive_hash) = 32),
    manifest         TEXT NOT NULL CHECK (json_valid(manifest)),
    installed_at     INTEGER NOT NULL,
    compatibility    TEXT NOT NULL,
    UNIQUE (mod_id, version_label),
    -- Цель составных внешних ключей: версия обязана принадлежать указанному моду.
    UNIQUE (id, mod_id)
) STRICT;
CREATE INDEX mod_versions_archive ON mod_versions (archive_hash);

CREATE TABLE mod_files (
    version_id     BLOB NOT NULL REFERENCES mod_versions (id) ON DELETE CASCADE,
    original_path  TEXT NOT NULL,
    managed_path   TEXT NOT NULL,
    normalized_key TEXT NOT NULL,
    content_hash   BLOB NOT NULL CHECK (length(content_hash) = 32),
    size           INTEGER NOT NULL CHECK (size >= 0),
    role           TEXT NOT NULL,
    PRIMARY KEY (version_id, normalized_key)
) STRICT, WITHOUT ROWID;
CREATE INDEX mod_files_key ON mod_files (normalized_key);

CREATE TABLE profiles (
    id                BLOB PRIMARY KEY NOT NULL CHECK (length(id) = 16),
    name              TEXT NOT NULL,
    installation_id   BLOB NOT NULL REFERENCES installations (id),
    runtime_id        BLOB NOT NULL REFERENCES runtimes (id),
    engine_version_id BLOB REFERENCES engine_versions (id),
    mode              TEXT NOT NULL,
    save_policy       TEXT NOT NULL,
    settings_json     TEXT NOT NULL CHECK (json_valid(settings_json))
) STRICT;
CREATE INDEX profiles_installation ON profiles (installation_id);
CREATE INDEX profiles_runtime ON profiles (runtime_id);
CREATE INDEX profiles_engine ON profiles (engine_version_id);

CREATE TABLE profile_mods (
    profile_id   BLOB NOT NULL REFERENCES profiles (id) ON DELETE CASCADE,
    mod_id       BLOB NOT NULL,
    version_id   BLOB NOT NULL,
    enabled      INTEGER NOT NULL CHECK (enabled IN (0, 1)),
    priority     INTEGER NOT NULL CHECK (priority >= 0),
    options_json TEXT NOT NULL CHECK (json_valid(options_json)),
    PRIMARY KEY (profile_id, mod_id),
    UNIQUE (profile_id, priority),
    FOREIGN KEY (version_id, mod_id) REFERENCES mod_versions (id, mod_id)
) STRICT, WITHOUT ROWID;
CREATE INDEX profile_mods_version ON profile_mods (version_id, mod_id);

CREATE TABLE profile_snapshots (
    id                BLOB PRIMARY KEY NOT NULL CHECK (length(id) = 16),
    profile_id        BLOB NOT NULL REFERENCES profiles (id) ON DELETE CASCADE,
    engine_version_id BLOB REFERENCES engine_versions (id),
    manifest_hash     BLOB NOT NULL CHECK (length(manifest_hash) = 32),
    manifest_json     TEXT NOT NULL CHECK (json_valid(manifest_json)),
    created_at        INTEGER NOT NULL
) STRICT;
CREATE INDEX profile_snapshots_profile ON profile_snapshots (profile_id, created_at);
CREATE INDEX profile_snapshots_engine ON profile_snapshots (engine_version_id);

-- Не даёт удалить версию, на которую ссылается снапшот: ссылки внутри JSON SQLite не видит.
CREATE TABLE snapshot_mods (
    snapshot_id BLOB NOT NULL REFERENCES profile_snapshots (id) ON DELETE CASCADE,
    mod_id      BLOB NOT NULL,
    version_id  BLOB NOT NULL,
    PRIMARY KEY (snapshot_id, mod_id),
    FOREIGN KEY (version_id, mod_id) REFERENCES mod_versions (id, mod_id)
) STRICT, WITHOUT ROWID;
CREATE INDEX snapshot_mods_version ON snapshot_mods (version_id, mod_id);
