//! Атомарные правки профиля, зависимости, поиск конфликтов и данные для UI.
use er_core::{
    ActiveFile, ActiveMod, ContentKind, Dependency, DependencyPlan, Error, Issue, LibraryVersion,
    OverhaulBase, Profile, ProfileKind, Result, addon_issue, analyze_for_game, base_conflict,
    dependents, library_dependents, resolve,
};
use std::collections::HashMap;

use serde::Serialize;
use sqlx::{QueryBuilder, Sqlite, Transaction, sqlite::SqliteRow};
use uuid::Uuid;

use crate::{
    Storage,
    db::{
        bad_data, db_error, find_profile, get, hash, load_profile, not_found, parse, write_profile,
    },
};

/// Что из версии мода передаётся ME3.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LoadPoints {
    /// Есть файлы с ролью package, то есть папка `package`.
    pub package: bool,
    /// `managed_path` каждой DLL с ролью native.
    pub natives: Vec<String>,
}

/// Профиль в форме `Profile` из `apps/desktop/src/lib/api/types.ts`. Отличия — в docs/agent-map.md.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ProfileView {
    pub id: Uuid,
    pub name: String,
    /// `settings.template` и `settings.cover`. Ядро их не толкует.
    pub template: Option<String>,
    pub cover: Option<String>,
    pub installation_id: Uuid,
    pub runtime_id: Uuid,
    pub engine_version: Option<String>,
    pub separate_save: bool,
    pub profile_kind: ProfileKind,
    pub overhaul: Option<OverhaulBase>,
    pub mods: Vec<ProfileModView>,
    pub updated_at: String,
    /// От новых к старым.
    pub history: Vec<SnapshotView>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ProfileModView {
    pub mod_id: Uuid,
    pub version_id: Uuid,
    pub enabled: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SnapshotView {
    pub id: Uuid,
    pub created_at: String,
    pub mod_count: i64,
    pub current: bool,
}

/// Совпадает ли снимок с нынешней сборкой профиля (переименование профиля сборку не меняет).
pub(crate) fn is_current_snapshot(profile: &Profile, mut saved: Profile) -> bool {
    saved.name.clone_from(&profile.name);
    saved == *profile
}

impl Storage {
    /// Читает профиль, применяет `change` и сохраняет результат одной транзакцией.
    /// При любой ошибке профиль остаётся прежним. `change` выполняется под блокировкой записи.
    pub async fn edit_profile(
        &self,
        id: Uuid,
        change: impl FnOnce(&mut Profile) -> Result<()>,
    ) -> Result<Profile> {
        let mut tx = self.write().await?;
        let mut profile = find_profile(&mut tx, id).await?;
        change(&mut profile)?;
        if profile.id != id {
            return Err(Error::new(
                "PROFILE_ID_CHANGED",
                "Правка не может менять ID профиля",
                id,
                "Чтобы получить второй профиль, скопируйте его",
            ));
        }
        write_profile(&mut tx, &profile).await?;
        tx.commit().await.map_err(db_error)?;
        Ok(profile)
    }

    /// Копия с теми же модами, основой и настройками. Изоляцию сейва основы надо проверить заново.
    /// Снапшоты и файлы профиля не копируются.
    pub async fn clone_profile(&self, id: Uuid, name: &str) -> Result<Profile> {
        let mut tx = self.write().await?;
        let mut profile = find_profile(&mut tx, id).await?;
        profile.id = Uuid::new_v4();
        profile.name = name.into();
        write_profile(&mut tx, &profile).await?;
        tx.commit().await.map_err(db_error)?;
        Ok(profile)
    }

    /// Заменяет все зависимости версии.
    pub async fn set_dependencies(&self, version_id: Uuid, items: &[Dependency]) -> Result<()> {
        items.iter().try_for_each(Dependency::validate)?;
        let mut tx = self.write().await?;
        sqlx::query("DELETE FROM dependencies WHERE version_id = ?")
            .bind(version_id)
            .execute(&mut *tx)
            .await
            .map_err(db_error)?;
        for item in items {
            sqlx::query(
                "INSERT INTO dependencies (version_id, relation, required_mod_ref,
                    required_mod_id, version_label, evidence, version_range, conditions_json)
                 VALUES (?, ?, ?, ?, ?, ?, ?, ?)",
            )
            .bind(version_id)
            .bind(item.relation.as_str())
            .bind(&item.name)
            .bind(item.mod_id)
            .bind(&item.version_label)
            .bind(item.evidence.as_str())
            .bind(&item.version_range)
            .bind(
                (!item.conditions.is_empty())
                    .then(|| serde_json::json!(item.conditions).to_string()),
            )
            .execute(&mut *tx)
            .await
            .map_err(db_error)?;
        }
        tx.commit().await.map_err(db_error)
    }

    pub async fn dependencies(&self, version_id: Uuid) -> Result<Vec<Dependency>> {
        let mut tx = self.pool.begin().await.map_err(db_error)?;
        dependencies(&mut tx, version_id).await
    }

    /// Конфликты и зависимости включённых модов. Профиль может быть ещё не сохранён:
    /// так проверяют, что даст установка или включение мода.
    pub async fn analyze_profile(&self, profile: &Profile) -> Result<Vec<Issue>> {
        let mut tx = self.pool.begin().await.map_err(db_error)?;
        analyze_in(&mut tx, profile).await
    }

    /// План зависимостей. Ничего не меняет: шаги выполняет пользователь обычными командами.
    pub async fn resolve_dependencies(&self, profile: &Profile) -> Result<DependencyPlan> {
        let mut tx = self.pool.begin().await.map_err(db_error)?;
        let game = game_version(&mut tx, profile.installation_id).await?;
        Ok(resolve(profile, &library(&mut tx).await?, game.as_deref()))
    }

    /// Кого затронет выключение мода или удаление его из профиля. Показать до изменения.
    pub async fn disable_impact(&self, profile_id: Uuid, mod_id: Uuid) -> Result<Vec<Issue>> {
        let mut tx = self.pool.begin().await.map_err(db_error)?;
        let profile = find_profile(&mut tx, profile_id).await?;
        let game = game_version(&mut tx, profile.installation_id).await?;
        let mods = active_mods(&library(&mut tx).await?, &profile);
        // Выключенный мод уже никому не помогает.
        if mods.iter().all(|m| m.mod_id != mod_id) {
            return Ok(vec![]);
        }
        Ok(dependents(&mods, mod_id, game.as_deref()))
    }

    /// Какие моды библиотеки останутся без нужной версии. Показать до `remove_version`.
    pub async fn removal_impact(&self, version_id: Uuid) -> Result<Vec<Issue>> {
        let mut tx = self.pool.begin().await.map_err(db_error)?;
        Ok(library_dependents(&library(&mut tx).await?, version_id))
    }

    pub async fn load_points(&self, version_id: Uuid) -> Result<LoadPoints> {
        let package = sqlx::query_scalar(
            "SELECT EXISTS (SELECT 1 FROM mod_files WHERE version_id = ? AND role = 'package')",
        )
        .bind(version_id)
        .fetch_one(&self.pool)
        .await
        .map_err(db_error)?;
        let natives = sqlx::query_scalar(
            "SELECT managed_path FROM mod_files WHERE version_id = ? AND role = 'native'
             ORDER BY normalized_key",
        )
        .bind(version_id)
        .fetch_all(&self.pool)
        .await
        .map_err(db_error)?;
        Ok(LoadPoints { package, natives })
    }

    /// Профили пользователя, без диагностических копий safe mode.
    pub async fn profile_views(&self) -> Result<Vec<ProfileView>> {
        let mut tx = self.pool.begin().await.map_err(db_error)?;
        let rows = sqlx::query(
            "SELECT p.*, e.version AS engine_version,
                strftime('%Y-%m-%dT%H:%M:%SZ', p.updated_at, 'unixepoch') AS updated
             FROM profiles p LEFT JOIN engine_versions e ON e.id = p.engine_version_id
             WHERE p.id NOT IN (SELECT copy_profile_id FROM safe_mode_runs)
             ORDER BY p.name, p.id",
        )
        .fetch_all(&mut *tx)
        .await
        .map_err(db_error)?;
        let mut views = Vec::with_capacity(rows.len());
        for row in &rows {
            let profile = load_profile(&mut tx, row).await?;
            let history = sqlx::query(
                "SELECT s.id, s.profile_id, s.created_at, s.manifest_hash, s.manifest_json,
                    strftime('%Y-%m-%dT%H:%M:%SZ', s.created_at, 'unixepoch') AS created,
                    (SELECT count(*) FROM snapshot_mods m WHERE m.snapshot_id = s.id) AS mods
                 FROM profile_snapshots s WHERE s.profile_id = ?
                 ORDER BY s.created_at DESC, s.rowid DESC",
            )
            .bind(profile.id)
            .fetch_all(&mut *tx)
            .await
            .map_err(db_error)?
            .iter()
            .map(|row| {
                let snapshot = crate::db::load_snapshot(row)?;
                Ok(SnapshotView {
                    id: snapshot.id,
                    created_at: get(row, "created")?,
                    mod_count: get(row, "mods")?,
                    current: snapshot
                        .manifest()
                        .is_ok_and(|m| is_current_snapshot(&profile, m.profile)),
                })
            })
            .collect::<Result<_>>()?;
            let setting = |key: &str| profile.settings[key].as_str().map(Into::into);
            views.push(ProfileView {
                template: setting("template"),
                cover: setting("cover"),
                engine_version: get(row, "engine_version")?,
                updated_at: get(row, "updated")?,
                history,
                id: profile.id,
                installation_id: profile.installation_id,
                runtime_id: profile.runtime_id,
                profile_kind: profile.kind(),
                overhaul: profile.overhaul,
                separate_save: profile.overhaul.is_none()
                    && profile.save_policy == er_core::SavePolicy::Isolated,
                mods: profile
                    .mods
                    .iter()
                    .map(|m| ProfileModView {
                        mod_id: m.mod_id,
                        version_id: m.version_id,
                        enabled: m.enabled,
                    })
                    .collect(),
                name: profile.name,
            });
        }
        Ok(views)
    }
}

fn push_ids(query: &mut QueryBuilder<Sqlite>, ids: &[Uuid]) {
    let mut list = query.separated(", ");
    for id in ids {
        list.push_bind(*id);
    }
}

async fn dependencies(
    tx: &mut Transaction<'_, Sqlite>,
    version_id: Uuid,
) -> Result<Vec<Dependency>> {
    sqlx::query("SELECT * FROM dependencies WHERE version_id = ?")
        .bind(version_id)
        .fetch_all(&mut **tx)
        .await
        .map_err(db_error)?
        .iter()
        .map(dependency)
        .collect()
}

fn dependency(row: &SqliteRow) -> Result<Dependency> {
    let conditions = get::<Option<&str>>(row, "conditions_json")?;
    Ok(Dependency {
        name: get(row, "required_mod_ref")?,
        mod_id: get(row, "required_mod_id")?,
        version_label: get(row, "version_label")?,
        version_range: get(row, "version_range")?,
        conditions: serde_json::from_str(conditions.unwrap_or("[]"))
            .map_err(|e| bad_data("conditions_json", e))?,
        relation: parse(row, "relation")?,
        evidence: parse(row, "evidence")?,
    })
}

pub(crate) async fn game_version(
    tx: &mut Transaction<'_, Sqlite>,
    installation_id: Uuid,
) -> Result<Option<String>> {
    sqlx::query_scalar("SELECT version FROM installations WHERE id = ?")
        .bind(installation_id)
        .fetch_optional(&mut **tx)
        .await
        .map(Option::flatten)
        .map_err(db_error)
}

/// Все установленные версии с их зависимостями, от старых к новым.
pub(crate) async fn library(tx: &mut Transaction<'_, Sqlite>) -> Result<Vec<LibraryVersion>> {
    let mut rules = HashMap::<Uuid, Vec<Dependency>>::new();
    for row in &sqlx::query("SELECT * FROM dependencies")
        .fetch_all(&mut **tx)
        .await
        .map_err(db_error)?
    {
        rules
            .entry(get(row, "version_id")?)
            .or_default()
            .push(dependency(row)?);
    }
    sqlx::query(
        "SELECT v.id, v.mod_id, v.version_label, v.compatibility, v.addon_target_json,
            m.name, m.content_kind
         FROM mod_versions v JOIN mods m ON m.id = v.mod_id ORDER BY v.installed_at, v.rowid",
    )
    .fetch_all(&mut **tx)
    .await
    .map_err(db_error)?
    .iter()
    .map(|row| {
        let version_id = get(row, "id")?;
        Ok(LibraryVersion {
            item: ActiveMod {
                mod_id: get(row, "mod_id")?,
                name: get(row, "name")?,
                version_label: get(row, "version_label")?,
                dependencies: rules.remove(&version_id).unwrap_or_default(),
            },
            version_id,
            kind: parse(row, "content_kind")?,
            compatibility: parse(row, "compatibility")?,
            target: crate::overhaul::target(row)?,
        })
    })
    .collect()
}

/// Включённые моды профиля вместе с основой, в порядке загрузки.
pub(crate) fn active_mods(library: &[LibraryVersion], profile: &Profile) -> Vec<ActiveMod> {
    let find = |id| library.iter().find(|v| v.version_id == id);
    let active = profile.active_versions();
    active
        .filter_map(|(_, id)| find(id))
        .map(|v| v.item.clone())
        .collect()
}

pub(crate) async fn analyze_in(
    tx: &mut Transaction<'_, Sqlite>,
    profile: &Profile,
) -> Result<Vec<Issue>> {
    let mut mods = Vec::new();
    let mut versions = Vec::new();
    let mut issues = Vec::new();
    for (mod_id, version_id) in profile.active_versions() {
        let row = sqlx::query(
            "SELECT m.name, m.content_kind, v.version_label, v.addon_target_json
                 FROM mod_versions v JOIN mods m ON m.id = v.mod_id
                 WHERE v.id = ? AND v.mod_id = ?",
        )
        .bind(version_id)
        .bind(mod_id)
        .fetch_optional(&mut **tx)
        .await
        .map_err(db_error)?
        .ok_or_else(|| not_found(version_id))?;
        let kind = parse(&row, "content_kind")?;
        let is_base = mods.is_empty() && profile.overhaul.is_some();
        if is_base != (kind == ContentKind::Overhaul) {
            issues.push(Issue {
                error: base_conflict(version_id),
                mod_ids: profile
                    .overhaul
                    .iter()
                    .map(|b| b.mod_id)
                    .chain([mod_id])
                    .collect(),
                files: vec![],
            });
        } else if !is_base {
            issues.extend(addon_issue(
                profile.overhaul,
                mod_id,
                kind,
                crate::overhaul::target(&row)?.as_ref(),
            ));
        }
        mods.push(ActiveMod {
            mod_id,
            name: get(&row, "name")?,
            version_label: get(&row, "version_label")?,
            dependencies: dependencies(tx, version_id).await?,
        });
        versions.push(version_id);
    }
    if versions.is_empty() {
        return Ok(vec![]);
    }

    // В O02 у одной версии бывают разные наборы пакетов в разных профилях.
    // Пока не сняты корни выбранных пакетов, сравнивать ключи в SQL нельзя.
    let managed = profile.overhaul.is_some() && profile.settings.get("managed").is_some();
    let mut query = QueryBuilder::<Sqlite>::new(
        "SELECT version_id, managed_path, normalized_key, content_hash, role FROM mod_files
             WHERE version_id IN (",
    );
    push_ids(&mut query, &versions);
    if managed {
        query.push(")");
    } else {
        query.push(
            ") AND (role IN ('native', 'proxy') OR role = 'package' AND normalized_key IN (
                SELECT normalized_key FROM mod_files WHERE role = 'package' AND version_id IN (",
        );
        push_ids(&mut query, &versions);
        query.push(") GROUP BY normalized_key HAVING count(*) > 1))");
    }
    let mut files = query
        .build()
        .fetch_all(&mut **tx)
        .await
        .map_err(db_error)?
        .iter()
        .map(|row| {
            let id: Uuid = get(row, "version_id")?;
            Ok(ActiveFile {
                order: versions
                    .iter()
                    .position(|v| *v == id)
                    .ok_or_else(|| not_found(id))?,
                managed_path: get(row, "managed_path")?,
                normalized_key: get(row, "normalized_key")?,
                content_hash: hash(row, "content_hash")?,
                role: parse(row, "role")?,
            })
        })
        .collect::<Result<Vec<_>>>()?;
    if managed {
        files = er_core::managed::active_files(&profile.settings["managed"], files)?;
    }
    let game = game_version(tx, profile.installation_id).await?;
    issues.extend(analyze_for_game(&mods, files, game.as_deref()));
    Ok(issues)
}
