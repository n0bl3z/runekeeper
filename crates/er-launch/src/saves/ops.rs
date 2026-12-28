//! Операции `SaveManager`: бэкап, проверка, ротация, атомарное восстановление и изоляция.
use std::{
    collections::HashMap,
    fs::{self, File, OpenOptions, TryLockError},
    io::{self, Read, Write},
    path::{Path, PathBuf},
    time::SystemTime,
};

use er_core::{Error, GameInstallation, Profile, ProfileMode, Result, Severity, Sha256, now};
use er_storage::{SaveBackupRecord, SaveOrigin, Storage, Workspace, ensure_space};
use sha2::Digest;
use uuid::Uuid;

use crate::saves::{
    discover::{STAGE_PREFIX, discover_accounts},
    types::{
        AccountRef, BackupSummary, BackupVerification, CopyToProfileReport, DiscoveryReport,
        ExternalSyncChecker, GameProcessChecker, GameProcessState, IsolationReport, IsolationState,
        RestoreReport, RetentionOutcome, RetentionPlan, SaveAccountCandidate, SaveLocation,
        VANILLA_SAVE_NAME, companion_bak_name, profile_save_name,
    },
};

const COPY_BUF_SIZE: usize = 64 * 1024;
/// Запас свободного места сверх размера копируемых файлов (8 МиБ).
const SPACE_RESERVE: u64 = 8 * 1024 * 1024;
const PRE_RESTORE_LABEL: &str = "Автокопия перед восстановлением";
const LONE_BAK_LABEL: &str = "Копия .bak: основного файла не было";

/// Шаги восстановления для внутренней проверки отказов на каждом этапе.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum RestoreStep {
    PreRestoreBackup,
    StageReplacement,
    PreReplaceCheck,
    AtomicReplace,
    SyncAfterReplace,
    ReplaceCompanionBak,
    PostReplaceVerify,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct FileStamp {
    len: u64,
    modified: Option<SystemTime>,
    #[cfg(unix)]
    dev: u64,
    #[cfg(unix)]
    ino: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct FileSnapshot {
    stamp: FileStamp,
    size: u64,
    hash: Sha256,
}

struct TargetSnapshot {
    primary: Option<FileSnapshot>,
    bak: Option<FileSnapshot>,
}

/// Менеджер сохранений Elden Ring (SPEC, разделы 4.2 и 7).
pub struct SaveManager<'a, G, S> {
    workspace: &'a Workspace,
    db: &'a Storage,
    game_checker: G,
    sync_checker: S,
}

impl<'a, G, S> SaveManager<'a, G, S>
where
    G: GameProcessChecker,
    S: ExternalSyncChecker,
{
    pub fn with_sync_checker(
        workspace: &'a Workspace,
        db: &'a Storage,
        game_checker: G,
        sync_checker: S,
    ) -> Self {
        Self {
            workspace,
            db,
            game_checker,
            sync_checker,
        }
    }

    /// Ищет кандидатов аккаунтов в выбранном prefix (Linux) или `%APPDATA%` (Windows).
    /// Выбор аккаунта всегда остаётся явным.
    pub fn discover(&self, location: &SaveLocation) -> Result<DiscoveryReport> {
        discover_accounts(location, &self.sync_checker)
    }

    /// Проверяет изоляцию сохранения профиля в явно выбранном аккаунте.
    pub fn profile_isolation(
        &self,
        profile: &Profile,
        account: &SaveAccountCandidate,
    ) -> Result<IsolationReport> {
        let target_save_name = profile_save_name(profile)?;
        let bak_name = companion_bak_name(&target_save_name);
        ensure_account_dir(account)?;

        let target_path = account.save_dir().join(&target_save_name);
        let bak_path = account.save_dir().join(&bak_name);
        let vanilla_path = account.save_dir().join(VANILLA_SAVE_NAME);

        let target_exists = check_optional_regular_file(&target_path, account)?;
        let target_bak_exists = check_optional_regular_file(&bak_path, account)?;
        let vanilla_exists = check_optional_regular_file(&vanilla_path, account)?;

        let mut warnings = Vec::new();
        if let Err(mut err) = self.sync_checker.check_sync(
            account.save_dir(),
            target_exists.then_some(target_path.as_path()),
            &account.account_ref,
        ) {
            err.severity = Severity::Warning;
            warnings.push(err);
        }

        let state = match profile.mode {
            ProfileMode::Vanilla => IsolationState::Vanilla,
            ProfileMode::Modded | ProfileMode::SeamlessCoop => {
                if target_exists {
                    IsolationState::IsolatedReady
                } else if vanilla_exists {
                    warnings.push(warning(
                        "FIRST_COPY_FROM_VANILLA",
                        "При первом запуске может потребоваться копирование ванильного сохранения",
                        format!("{}: {} -> {target_save_name}", account.account_ref, VANILLA_SAVE_NAME),
                        "Сделайте резервную копию ER0000.sl2 и подтвердите создание отдельного сохранения",
                    ));
                    IsolationState::NeedsFirstCopy
                } else {
                    IsolationState::IsolatedFresh
                }
            }
        };

        tracing::debug!(
            profile_id = %profile.id,
            account_ref = %account.account_ref,
            target_save_name = %target_save_name,
            state = ?state,
            "проверена изоляция сохранения профиля"
        );

        Ok(IsolationReport {
            profile_id: profile.id,
            mode: profile.mode,
            save_policy: profile.save_policy,
            account_ref: account.account_ref.clone(),
            target_save_name,
            companion_bak_name: bak_name,
            state,
            target_exists,
            target_bak_exists,
            vanilla_exists,
            warnings,
        })
    }

    /// Создаёт резервную копию сохранения профиля с SHA-256, размером и проверкой после записи.
    pub async fn backup(
        &self,
        installation: &GameInstallation,
        profile: &Profile,
        account: &SaveAccountCandidate,
        pinned: bool,
        label: Option<&str>,
    ) -> Result<BackupSummary> {
        installation.validate()?;
        let save_name = profile_save_name(profile)?;
        if let Some(label) = label {
            validate_label(label)?;
        }
        ensure_own_installation(installation, profile)?;
        ensure_game_not_running(&self.game_checker, installation)?;
        ensure_no_unfinished_session(self.db, installation.id).await?;
        ensure_account_dir(account)?;

        let _lock = lock_profile_saves(self.workspace, profile.id)?;
        let _account_lock = lock_account(self.workspace, account)?;
        let record = self
            .create_backup_locked(
                installation,
                profile,
                account,
                &save_name,
                SaveOrigin::from(profile.mode),
                pinned,
                label,
            )
            .await?;
        Ok(BackupSummary::from(record))
    }

    /// Копия до и после игры. Если последняя копия совпадает с текущим сейвом и цела, возвращает её,
    /// чтобы каждый запуск не вытеснял старые копии одинаковыми. `None`, если сейва ещё нет.
    /// `vanilla` — копировать `ER0000.sl2` перед первым переносом в отдельный сейв профиля.
    pub(crate) async fn backup_if_changed(
        &self,
        installation: &GameInstallation,
        profile: &Profile,
        account: &SaveAccountCandidate,
        vanilla: bool,
    ) -> Result<Option<BackupSummary>> {
        let (save_name, origin) = if vanilla {
            (VANILLA_SAVE_NAME.to_owned(), SaveOrigin::Vanilla)
        } else {
            (profile_save_name(profile)?, SaveOrigin::from(profile.mode))
        };
        ensure_own_installation(installation, profile)?;
        ensure_game_not_running(&self.game_checker, installation)?;
        ensure_account_dir(account)?;
        let _lock = lock_profile_saves(self.workspace, profile.id)?;
        let _account_lock = lock_account(self.workspace, account)?;

        let dir = account.save_dir();
        let primary_path = dir.join(&save_name);
        let bak_path = dir.join(companion_bak_name(&save_name));
        let now = snapshot_target(&primary_path, &bak_path, account)?;
        // Одинокий `.bak` копируется как основной файл.
        let (save, bak) = match (now.primary, now.bak) {
            (Some(save), bak) => (save.hash, bak.map(|b| b.hash)),
            (None, Some(bak)) => (bak.hash, None),
            (None, None) => return Ok(None),
        };
        let target_for_sync = if now.primary.is_some() {
            Some(primary_path.as_path())
        } else {
            Some(bak_path.as_path())
        };
        self.sync_checker
            .check_sync(dir, target_for_sync, &account.account_ref)?;
        check_profile_steam_cloud(self.db, profile, account).await?;
        let last = self
            .db
            .save_backups(profile.id)
            .await?
            .into_iter()
            .find(|b| b.account_ref == account.account_ref.as_str() && b.save_name == save_name);
        if let Some(last) = last.filter(|b| b.save_hash == save && b.bak_hash == bak) {
            let copy = last.clone();
            if blocking(move || verify_backup_record_sync(&copy))
                .await
                .is_ok()
            {
                return Ok(Some(last.into()));
            }
        }
        self.create_backup_locked(
            installation,
            profile,
            account,
            &save_name,
            origin,
            false,
            None,
        )
        .await
        .map(|record| Some(record.into()))
    }

    /// Список резервных копий профиля от новых к старым.
    pub async fn list_backups(&self, profile_id: Uuid) -> Result<Vec<BackupSummary>> {
        Ok(self
            .db
            .save_backups(profile_id)
            .await?
            .into_iter()
            .map(BackupSummary::from)
            .collect())
    }

    /// Копии удалённых профилей. Их можно восстановить в другой профиль того же аккаунта.
    pub async fn orphaned_backups(&self) -> Result<Vec<BackupSummary>> {
        Ok(self
            .db
            .orphaned_save_backups()
            .await?
            .into_iter()
            .map(BackupSummary::from)
            .collect())
    }

    /// Закрепляет или открепляет резервную копию и обновляет её метку.
    pub async fn set_pin(
        &self,
        backup_id: Uuid,
        pinned: bool,
        label: Option<&str>,
    ) -> Result<BackupSummary> {
        let updated = self
            .db
            .set_save_backup_pin(backup_id, pinned, label)
            .await?;
        tracing::info!(
            backup_id = %updated.id,
            profile_id = %updated.profile_id,
            account_ref = %updated.account_ref,
            pinned = updated.pinned,
            "обновлён статус закрепления резервной копии"
        );
        Ok(BackupSummary::from(updated))
    }

    /// Строит план удаления лишних незакреплённых копий без изменения диска и БД.
    /// Закреплённые копии никогда не включаются в `to_delete`. Лимит действует отдельно для каждого
    /// файла каждого аккаунта, чтобы один аккаунт не вытеснял копии другого.
    pub async fn plan_retention(
        &self,
        profile_id: Uuid,
        keep_unpinned_limit: usize,
    ) -> Result<RetentionPlan> {
        let records = self.db.save_backups(profile_id).await?;
        let mut keep = Vec::new();
        let mut to_delete = Vec::new();
        let mut unpinned_seen: HashMap<(String, String), usize> = HashMap::new();
        let mut reclaimable_bytes = 0u64;

        for record in records {
            if record.pinned {
                keep.push(BackupSummary::from(record));
                continue;
            }
            let seen = unpinned_seen
                .entry((record.account_ref.clone(), record.save_name.clone()))
                .or_default();
            if *seen < keep_unpinned_limit {
                *seen += 1;
                keep.push(BackupSummary::from(record));
            } else {
                let bak_bytes = record
                    .bak_hash
                    .and_then(|_| fs::metadata(companion_path(&record.path)).ok())
                    .map_or(0, |m| m.len());
                reclaimable_bytes = reclaimable_bytes
                    .saturating_add(record.size)
                    .saturating_add(bak_bytes);
                to_delete.push(BackupSummary::from(record));
            }
        }

        Ok(RetentionPlan {
            profile_id,
            keep_unpinned_limit,
            keep,
            to_delete,
            reclaimable_bytes,
        })
    }

    /// Применяет ранее показанный пользователю план удаления.
    /// Закрепление проверяется тем же запросом, что удаляет запись: успевшая закрепиться копия остаётся.
    pub async fn apply_retention(&self, plan: &RetentionPlan) -> Result<RetentionOutcome> {
        let _lock = lock_profile_saves(self.workspace, plan.profile_id)?;
        let backups_dir = profile_backups_dir(self.workspace, plan.profile_id);
        let mut deleted_ids = Vec::new();
        let mut skipped_pinned_ids = Vec::new();
        let mut freed_bytes = 0u64;

        for item in &plan.to_delete {
            let current = match self.db.save_backup_by_id(item.id).await {
                Ok(rec) => rec,
                Err(e) if e.code == "NOT_FOUND" => continue,
                Err(e) => return Err(e),
            };
            if current.profile_id != plan.profile_id {
                continue;
            }
            let bak_bytes = current
                .bak_hash
                .and_then(|_| fs::metadata(companion_path(&current.path)).ok())
                .map_or(0, |m| m.len());

            if !self.db.delete_unpinned_save_backup(current.id).await? {
                skipped_pinned_ids.push(current.id);
                continue;
            }

            let entry_dir = backups_dir.join(current.id.to_string());
            if entry_dir.starts_with(&backups_dir) && entry_dir.exists() {
                remove_tree(&entry_dir, &current.account_ref)?;
            }
            deleted_ids.push(current.id);
            freed_bytes = freed_bytes
                .saturating_add(current.size)
                .saturating_add(bak_bytes);
        }

        tracing::info!(
            profile_id = %plan.profile_id,
            deleted = deleted_ids.len(),
            skipped_pinned = skipped_pinned_ids.len(),
            freed_bytes,
            "применён план ротации резервных копий"
        );

        Ok(RetentionOutcome {
            profile_id: plan.profile_id,
            deleted_ids,
            skipped_pinned_ids,
            freed_bytes,
        })
    }

    /// Проверяет целостность резервной копии на диске по размеру и SHA-256 (включая `.bak`).
    pub async fn verify(&self, backup_id: Uuid) -> Result<BackupVerification> {
        let record = self.db.save_backup_by_id(backup_id).await?;
        let verification = blocking(move || verify_backup_record_sync(&record)).await?;
        tracing::debug!(
            backup_id = %verification.backup_id,
            account_ref = %verification.account_ref,
            size = verification.size,
            bak_verified = ?verification.bak_verified,
            "проверена целостность резервной копии"
        );
        Ok(verification)
    }

    /// Восстанавливает резервную копию в выбранный профиль и аккаунт.
    /// Сначала создаёт копию текущего состояния, затем выполняет атомарную замену и проверку.
    pub async fn restore_to_profile(
        &self,
        installation: &GameInstallation,
        target_profile: &Profile,
        account: &SaveAccountCandidate,
        backup_id: Uuid,
    ) -> Result<RestoreReport> {
        self.restore_to_profile_with_hook(installation, target_profile, account, backup_id, |_| {
            Ok(())
        })
        .await
    }

    /// Явное копирование ванильного `ER0000.sl2` в изолированный модовый профиль.
    /// Перенос modded/`.co2` в Vanilla блокируется с кодом `MODDED_TO_VANILLA_FORBIDDEN`.
    pub async fn copy_save_to_profile(
        &self,
        installation: &GameInstallation,
        target_profile: &Profile,
        account: &SaveAccountCandidate,
        source_origin: SaveOrigin,
        source_save_name: &str,
    ) -> Result<CopyToProfileReport> {
        self.copy_save_to_profile_inner(
            installation,
            target_profile,
            account,
            source_origin,
            source_save_name,
            true,
        )
        .await
    }

    /// Вызывается из `Launcher::prepare`, который сам держит текущую сессию `Preparing`.
    pub(crate) async fn copy_save_to_profile_for_session(
        &self,
        installation: &GameInstallation,
        target_profile: &Profile,
        account: &SaveAccountCandidate,
        source_origin: SaveOrigin,
        source_save_name: &str,
    ) -> Result<CopyToProfileReport> {
        self.copy_save_to_profile_inner(
            installation,
            target_profile,
            account,
            source_origin,
            source_save_name,
            false,
        )
        .await
    }

    async fn copy_save_to_profile_inner(
        &self,
        installation: &GameInstallation,
        target_profile: &Profile,
        account: &SaveAccountCandidate,
        source_origin: SaveOrigin,
        source_save_name: &str,
        require_no_session: bool,
    ) -> Result<CopyToProfileReport> {
        installation.validate()?;
        let target_save_name = profile_save_name(target_profile)?;
        let warnings =
            check_transfer_compatibility(source_origin, source_save_name, None, target_profile)?;
        if target_profile.mode == ProfileMode::Vanilla {
            return Err(Error::new(
                "MODDED_TO_VANILLA_FORBIDDEN",
                "Прямой перенос сохранения в профиль Vanilla запрещён",
                format!(
                    "{}: источник={} файл={source_save_name}",
                    account.account_ref,
                    source_origin.as_str()
                ),
                "Для Vanilla используйте только штатное восстановление проверенной ванильной резервной копии ER0000.sl2",
            ));
        }
        // Имя приходит снаружи: `..` увёл бы в чужой аккаунт, а чужое имя выдало бы модовый сейв за чистый.
        if Path::new(source_save_name).file_name() != Some(source_save_name.as_ref())
            || source_save_name.contains('\\')
            || (source_origin == SaveOrigin::Vanilla && source_save_name != VANILLA_SAVE_NAME)
        {
            return Err(Error::new(
                "SAVE_SOURCE_INVALID",
                "Этот файл нельзя использовать как источник копирования",
                account.redact_text(source_save_name),
                "Выберите ER0000.sl2 из папки выбранного аккаунта",
            ));
        }
        ensure_own_installation(installation, target_profile)?;

        ensure_game_not_running(&self.game_checker, installation)?;
        if require_no_session {
            ensure_no_unfinished_session(self.db, installation.id).await?;
        }
        ensure_account_dir(account)?;
        let _lock = lock_profile_saves(self.workspace, target_profile.id)?;
        let _account_lock = lock_account(self.workspace, account)?;

        let src_path = account.save_dir().join(source_save_name);
        if !check_optional_regular_file(&src_path, account)? {
            return Err(Error::new(
                "SAVE_NOT_FOUND",
                "Исходный файл сохранения не найден",
                format!("{}: {source_save_name}", account.account_ref),
                "Проверьте выбранный аккаунт и наличие исходного сохранения",
            ));
        }
        let target_path = account.save_dir().join(&target_save_name);
        if check_optional_regular_file(&target_path, account)? {
            return Err(Error::new(
                "TARGET_SAVE_EXISTS",
                "У профиля уже есть отдельный файл сохранения",
                format!("{}: {target_save_name}", account.account_ref),
                "Используйте восстановление из резервной копии, чтобы безопасно заменить текущее сохранение",
            ));
        }

        self.sync_checker
            .check_sync(account.save_dir(), Some(&src_path), &account.account_ref)?;
        check_profile_steam_cloud(self.db, target_profile, account).await?;

        let src_bak = account
            .save_dir()
            .join(companion_bak_name(source_save_name));
        let has_src_bak = check_optional_regular_file(&src_bak, account)?;
        let target_bak = account
            .save_dir()
            .join(companion_bak_name(&target_save_name));
        if check_optional_regular_file(&target_bak, account)? {
            return Err(Error::new(
                "TARGET_SAVE_EXISTS",
                "У профиля уже есть сопутствующий файл .bak",
                format!(
                    "{}: {}",
                    account.account_ref,
                    companion_bak_name(&target_save_name)
                ),
                "Используйте восстановление из резервной копии",
            ));
        }

        let op_id = Uuid::new_v4();
        let save_dir = account.save_dir().to_path_buf();
        let account_clone = account.clone();
        let staged_primary = save_dir.join(format!("{STAGE_PREFIX}{op_id}"));
        let staged_bak = save_dir.join(format!("{STAGE_PREFIX}{op_id}.bak"));
        let stage = (staged_primary.clone(), staged_bak.clone());
        let (size, save_hash, bak_hash) = blocking(move || {
            let (staged_primary, staged_bak) = stage;
            let src_len = fs::metadata(&src_path)
                .map_err(|e| {
                    save_io_error(
                        "SAVE_IO_ERROR",
                        "Не удалось прочитать метаданные сохранения",
                        &src_path,
                        &account_clone,
                        &e,
                    )
                })?
                .len();
            let bak_len = if has_src_bak {
                fs::metadata(&src_bak).map(|m| m.len()).unwrap_or(0)
            } else {
                0
            };
            ensure_space(
                &save_dir,
                src_len
                    .saturating_add(bak_len)
                    .saturating_add(SPACE_RESERVE),
            )
            .map_err(|mut e| {
                e.detail = account_clone.redact_text(&e.detail);
                e
            })?;

            let staged = (|| {
                let (size, hash) =
                    copy_stable_and_verify(&src_path, &staged_primary, &account_clone)?;
                let bak_hash = if has_src_bak {
                    Some(copy_stable_and_verify(&src_bak, &staged_bak, &account_clone)?.1)
                } else {
                    None
                };
                Ok((size, hash, bak_hash))
            })();
            if staged.is_err() {
                cleanup_stage(&staged_primary, &staged_bak);
            }
            staged
        })
        .await?;

        let installed = (|| {
            ensure_game_not_running(&self.game_checker, installation)?;
            install_new(&staged_primary, &target_path, account)?;
            let mut bak_installed = false;
            let finish = (|| -> Result<()> {
                if bak_hash.is_some() {
                    install_new(&staged_bak, &target_bak, account)?;
                    bak_installed = true;
                }
                sync_dir(account.save_dir(), &account.account_ref)?;
                let (written_size, written_hash) = hash_file(&target_path, account)?;
                if written_size != size || written_hash != save_hash {
                    return Err(Error::new(
                        "SAVE_VERIFY_FAILED",
                        "Проверка скопированного сохранения после записи не пройдена",
                        format!("{}: {target_save_name}", account.account_ref),
                        "Проверьте диск и повторите операцию",
                    ));
                }
                if let Some(expected_bak) = bak_hash {
                    let (_, written_bak_hash) = hash_file(&target_bak, account)?;
                    if written_bak_hash != expected_bak {
                        return Err(Error::new(
                            "SAVE_VERIFY_FAILED",
                            "Проверка скопированного .bak после записи не пройдена",
                            format!(
                                "{}: {}",
                                account.account_ref,
                                companion_bak_name(&target_save_name)
                            ),
                            "Проверьте диск и повторите операцию",
                        ));
                    }
                }
                Ok(())
            })();
            if let Err(e) = finish {
                // Иначе половина копии навсегда заняла бы имя сейва профиля. Исходник цел.
                let _ = fs::remove_file(&target_path);
                if bak_installed {
                    let _ = fs::remove_file(&target_bak);
                }
                return Err(e);
            }
            Ok(())
        })();
        cleanup_stage(&staged_primary, &staged_bak);
        installed?;

        tracing::info!(
            target_profile_id = %target_profile.id,
            account_ref = %account.account_ref,
            source_save_name = %source_save_name,
            target_save_name = %target_save_name,
            size,
            "создана копия ванильного сохранения для изолированного профиля"
        );

        Ok(CopyToProfileReport {
            target_profile_id: target_profile.id,
            account_ref: account.account_ref.clone(),
            source_save_name: source_save_name.to_owned(),
            target_save_name,
            save_hash,
            bak_hash,
            size,
            warnings,
        })
    }

    /// Удаляет сейв диагностической копии safe mode. Другие файлы аккаунта не трогает.
    pub(crate) fn remove_test_save(
        &self,
        installation: &GameInstallation,
        copy: &Profile,
        account: &SaveAccountCandidate,
    ) -> Result<()> {
        let name = profile_save_name(copy)?;
        if copy.mode == ProfileMode::Vanilla {
            return Err(Error::new(
                "SAFE_MODE_UNAVAILABLE",
                "Обычное сохранение удалять нельзя",
                copy.id,
                "Завершите проверку профиля с модами",
            ));
        }
        ensure_own_installation(installation, copy)?;
        ensure_game_not_running(&self.game_checker, installation)?;
        ensure_account_dir(account)?;
        let _lock = lock_profile_saves(self.workspace, copy.id)?;
        let _account_lock = lock_account(self.workspace, account)?;
        for file in [companion_bak_name(&name), name] {
            remove_if_exists(&account.save_dir().join(file), account).map_err(|e| Error {
                code: "SAFE_MODE_SAVE_NOT_REMOVED",
                message: "Не удалось удалить тестовый сейв",
                ..e
            })?;
        }
        sync_dir(account.save_dir(), &account.account_ref)
    }

    pub(crate) async fn restore_to_profile_with_hook<F>(
        &self,
        installation: &GameInstallation,
        target_profile: &Profile,
        account: &SaveAccountCandidate,
        backup_id: Uuid,
        mut hook: F,
    ) -> Result<RestoreReport>
    where
        F: FnMut(RestoreStep) -> Result<()>,
    {
        installation.validate()?;
        let target_save_name = profile_save_name(target_profile)?;
        ensure_own_installation(installation, target_profile)?;
        ensure_game_not_running(&self.game_checker, installation)?;
        ensure_no_unfinished_session(self.db, installation.id).await?;
        ensure_account_dir(account)?;

        let _lock = lock_profile_saves(self.workspace, target_profile.id)?;
        let _account_lock = lock_account(self.workspace, account)?;

        // 1. Загружаем запись копии и проверяем совместимость (блокируем modded/.co2 -> Vanilla).
        let backup = self.db.save_backup_by_id(backup_id).await?;
        let warnings = check_transfer_compatibility(
            backup.source_kind,
            &backup.save_name,
            Some(backup.profile_id),
            target_profile,
        )?;
        // Сейв Elden Ring привязан к аккаунту Steam: в чужом аккаунте игра его не примет.
        if backup.account_ref != account.account_ref.as_str() {
            return Err(Error::new(
                "ACCOUNT_MISMATCH",
                "Резервная копия сделана для другого аккаунта",
                format!("{} -> {}", backup.account_ref, account.account_ref),
                "Выберите аккаунт, для которого создана эта копия",
            ));
        }

        // 2. Проверяем целостность самой резервной копии до любых изменений.
        let backup_for_verify = backup.clone();
        blocking(move || verify_backup_record_sync(&backup_for_verify)).await?;

        // 3. Проверяем целевые файлы и внешнюю синхронизацию.
        let target_primary = account.save_dir().join(&target_save_name);
        let target_bak = account
            .save_dir()
            .join(companion_bak_name(&target_save_name));
        let target_exists = check_optional_regular_file(&target_primary, account)?;
        let target_bak_exists = check_optional_regular_file(&target_bak, account)?;

        self.sync_checker.check_sync(
            account.save_dir(),
            target_exists.then_some(target_primary.as_path()),
            &account.account_ref,
        )?;
        if target_bak_exists {
            self.sync_checker.check_sync(
                account.save_dir(),
                Some(&target_bak),
                &account.account_ref,
            )?;
        }
        check_profile_steam_cloud(self.db, target_profile, account).await?;

        // 4. Снимаем снимок текущего состояния цели до бэкапа и замены.
        let target_snap = snapshot_target(&target_primary, &target_bak, account)?;

        // 5. Шаг 1: резервная копия текущего состояния (основной файл или одинокий `.bak`).
        hook(RestoreStep::PreRestoreBackup)?;
        let pre_backup = if target_exists || target_bak_exists {
            Some(
                self.create_backup_locked(
                    installation,
                    target_profile,
                    account,
                    &target_save_name,
                    SaveOrigin::from(target_profile.mode),
                    false,
                    Some(PRE_RESTORE_LABEL),
                )
                .await?,
            )
        } else {
            None
        };

        // 6. Шаг 2: подготовка временного файла замены на том же разделе (в папке аккаунта).
        let op_id = Uuid::new_v4();
        let staged_primary = account.save_dir().join(format!("{STAGE_PREFIX}{op_id}"));
        let staged_bak = account
            .save_dir()
            .join(format!("{STAGE_PREFIX}{op_id}.bak"));

        let stage_result = async {
            hook(RestoreStep::StageReplacement)?;
            let save_dir = account.save_dir().to_path_buf();
            let backup_clone = backup.clone();
            let account_clone = account.clone();
            let staged_primary_clone = staged_primary.clone();
            let staged_bak_clone = staged_bak.clone();
            blocking(move || {
                let bak_len = backup_clone
                    .bak_hash
                    .and_then(|_| fs::metadata(companion_path(&backup_clone.path)).ok())
                    .map_or(0, |m| m.len());
                ensure_space(
                    &save_dir,
                    backup_clone
                        .size
                        .saturating_add(bak_len)
                        .saturating_add(SPACE_RESERVE),
                )
                .map_err(|mut e| {
                    e.detail = account_clone.redact_text(&e.detail);
                    e
                })?;
                copy_and_verify_exact(
                    &backup_clone.path,
                    &staged_primary_clone,
                    backup_clone.size,
                    backup_clone.save_hash,
                    &account_clone,
                )?;
                if let Some(expected_bak_hash) = backup_clone.bak_hash {
                    let src_bak = companion_path(&backup_clone.path);
                    let src_bak_len = fs::metadata(&src_bak)
                        .map_err(|e| {
                            Error::new(
                                "BACKUP_MISSING",
                                "Отсутствует сопутствующий файл .bak резервной копии",
                                format!("{}: {}", backup_clone.account_ref, e.kind()),
                                "Выберите другую резервную копию",
                            )
                        })?
                        .len();
                    copy_and_verify_exact(
                        &src_bak,
                        &staged_bak_clone,
                        src_bak_len,
                        expected_bak_hash,
                        &account_clone,
                    )?;
                }
                Ok(())
            })
            .await
        }
        .await;

        if let Err(err) = stage_result {
            cleanup_stage(&staged_primary, &staged_bak);
            return Err(err);
        }

        let steam_dir = self
            .db
            .runtimes()
            .await?
            .into_iter()
            .find(|r| r.id == target_profile.runtime_id)
            .and_then(|r| r.steam_dir);

        // 7. Шаг 3: повторная проверка игры, внешней синхронизации и неизменности цели прямо перед подменой.
        let pre_replace_result = (|| -> Result<()> {
            hook(RestoreStep::PreReplaceCheck)?;
            ensure_game_not_running(&self.game_checker, installation)?;
            self.sync_checker.check_sync(
                account.save_dir(),
                target_exists.then_some(target_primary.as_path()),
                &account.account_ref,
            )?;
            if let Some(steam_dir) = &steam_dir {
                crate::saves::discover::check_steam_remotecache(
                    steam_dir,
                    account.save_dir(),
                    &account.account_ref,
                )?;
            }
            let current_snap = snapshot_target(&target_primary, &target_bak, account)?;
            if current_snap.primary != target_snap.primary || current_snap.bak != target_snap.bak {
                return Err(Error::new(
                    "SAVE_FILE_CHANGING",
                    "Файл сохранения изменился во время подготовки восстановления",
                    format!("{}: {target_save_name}", account.account_ref),
                    "Убедитесь, что игра и облачная синхронизация не активны, затем повторите",
                ));
            }
            Ok(())
        })();

        if let Err(err) = pre_replace_result {
            cleanup_stage(&staged_primary, &staged_bak);
            return Err(err);
        }

        // 8. Шаг 4: атомарная замена основного файла на том же разделе. После `rename` любая ошибка
        // требует отката: файл уже подменён.
        let mut replaced = false;
        if let Err(err) = (|| -> Result<()> {
            hook(RestoreStep::AtomicReplace)?;
            fs::rename(&staged_primary, &target_primary).map_err(|e| {
                save_io_error(
                    "RESTORE_REPLACE_FAILED",
                    "Не удалось атомарно заменить файл сохранения",
                    &target_primary,
                    account,
                    &e,
                )
            })?;
            replaced = true;
            hook(RestoreStep::SyncAfterReplace)?;
            sync_dir(account.save_dir(), &account.account_ref)?;
            Ok(())
        })() {
            cleanup_stage(&staged_primary, &staged_bak);
            return Err(if replaced {
                rollback_after_failure(
                    err,
                    pre_backup.as_ref(),
                    target_exists,
                    &target_primary,
                    &target_bak,
                    account,
                )
            } else {
                err
            });
        }

        // 9. Шаг 4b: обновление или удаление сопутствующего .bak. При сбое — откат к pre_backup.
        let bak_result = (|| -> Result<()> {
            hook(RestoreStep::ReplaceCompanionBak)?;
            if backup.bak_hash.is_some() {
                fs::rename(&staged_bak, &target_bak).map_err(|e| {
                    save_io_error(
                        "RESTORE_REPLACE_FAILED",
                        "Не удалось атомарно заменить сопутствующий файл .bak",
                        &target_bak,
                        account,
                        &e,
                    )
                })?;
                sync_dir(account.save_dir(), &account.account_ref)?;
            } else if target_bak_exists {
                fs::remove_file(&target_bak).map_err(|e| {
                    save_io_error(
                        "RESTORE_REPLACE_FAILED",
                        "Не удалось удалить устаревший файл .bak после замены",
                        &target_bak,
                        account,
                        &e,
                    )
                })?;
                sync_dir(account.save_dir(), &account.account_ref)?;
            }
            Ok(())
        })();

        if let Err(err) = bak_result {
            cleanup_stage(&staged_primary, &staged_bak);
            return Err(rollback_after_failure(
                err,
                pre_backup.as_ref(),
                target_exists,
                &target_primary,
                &target_bak,
                account,
            ));
        }

        // 10. Шаг 5: проверка восстановленных файлов после замены. При сбое — откат к pre_backup.
        let verify_result = (|| -> Result<(Sha256, Option<Sha256>)> {
            hook(RestoreStep::PostReplaceVerify)?;
            let (actual_size, actual_hash) = hash_file(&target_primary, account)?;
            if actual_size != backup.size || actual_hash != backup.save_hash {
                return Err(Error::new(
                    "RESTORE_VERIFY_FAILED",
                    "Проверка файла сохранения после замены не пройдена",
                    format!("{}: {target_save_name}", account.account_ref),
                    "Выполнен откат к резервной копии состояния до восстановления",
                ));
            }
            let verified_bak = if let Some(expected_bak) = backup.bak_hash {
                let (_, actual_bak_hash) = hash_file(&target_bak, account)?;
                if actual_bak_hash != expected_bak {
                    return Err(Error::new(
                        "RESTORE_VERIFY_FAILED",
                        "Проверка сопутствующего файла .bak после замены не пройдена",
                        format!(
                            "{}: {}",
                            account.account_ref,
                            companion_bak_name(&target_save_name)
                        ),
                        "Выполнен откат к резервной копии состояния до восстановления",
                    ));
                }
                Some(actual_bak_hash)
            } else {
                None
            };
            Ok((actual_hash, verified_bak))
        })();

        let (verified_hash, verified_bak_hash) = match verify_result {
            Ok(v) => v,
            Err(err) => {
                return Err(rollback_after_failure(
                    err,
                    pre_backup.as_ref(),
                    target_exists,
                    &target_primary,
                    &target_bak,
                    account,
                ));
            }
        };

        tracing::info!(
            backup_id = %backup.id,
            pre_restore_backup_id = ?pre_backup.as_ref().map(|b| b.id),
            target_profile_id = %target_profile.id,
            account_ref = %account.account_ref,
            target_save_name = %target_save_name,
            "восстановление сохранения выполнено и проверено"
        );

        Ok(RestoreReport {
            restored_backup: BackupSummary::from(backup),
            pre_restore_backup: pre_backup.map(BackupSummary::from),
            target_profile_id: target_profile.id,
            target_save_name,
            account_ref: account.account_ref.as_str().to_owned(),
            verified_hash,
            verified_bak_hash,
            warnings,
        })
    }

    #[allow(clippy::too_many_arguments)]
    async fn create_backup_locked(
        &self,
        installation: &GameInstallation,
        profile: &Profile,
        account: &SaveAccountCandidate,
        save_name: &str,
        source_kind: SaveOrigin,
        pinned: bool,
        label: Option<&str>,
    ) -> Result<SaveBackupRecord> {
        let mut src_primary = account.save_dir().join(save_name);
        let src_bak = account.save_dir().join(companion_bak_name(save_name));
        let mut has_bak = check_optional_regular_file(&src_bak, account)?;
        let mut label = label;
        if !check_optional_regular_file(&src_primary, account)? && has_bak {
            // `.bak` — полный сейв. Без основного файла он и есть единственный прогресс игрока.
            src_primary.clone_from(&src_bak);
            has_bak = false;
            label = Some(LONE_BAK_LABEL);
        } else if !check_optional_regular_file(&src_primary, account)? {
            return Err(Error::new(
                "SAVE_NOT_FOUND",
                "Файл сохранения для резервной копии не найден",
                format!("{}: {save_name}", account.account_ref),
                "Проверьте выбранный аккаунт и профиль",
            ));
        }
        let bak_name = companion_bak_name(save_name);

        self.sync_checker.check_sync(
            account.save_dir(),
            Some(&src_primary),
            &account.account_ref,
        )?;
        if has_bak {
            self.sync_checker.check_sync(
                account.save_dir(),
                Some(&src_bak),
                &account.account_ref,
            )?;
        }
        check_profile_steam_cloud(self.db, profile, account).await?;

        let backup_id = Uuid::new_v4();
        let backups_dir = profile_backups_dir(self.workspace, profile.id);
        let final_dir = backups_dir.join(backup_id.to_string());
        let final_primary = final_dir.join(save_name);
        let save_name_owned = save_name.to_owned();
        let bak_name_owned = bak_name.clone();
        let account_clone = account.clone();
        let backups_dir_clone = backups_dir.clone();
        let final_dir_clone = final_dir.clone();

        let (size, save_hash, bak_hash) = blocking(move || {
            fs::create_dir_all(&backups_dir_clone).map_err(|e| {
                Error::new(
                    "BACKUP_IO_ERROR",
                    "Не удалось подготовить папку резервных копий профиля",
                    format!("{}: {}", account_clone.account_ref, e.kind()),
                    "Проверьте права доступа и свободное место на диске",
                )
            })?;

            let src_len = fs::metadata(&src_primary)
                .map_err(|e| {
                    save_io_error(
                        "SAVE_IO_ERROR",
                        "Не удалось прочитать метаданные сохранения",
                        &src_primary,
                        &account_clone,
                        &e,
                    )
                })?
                .len();
            let bak_len = if has_bak {
                fs::metadata(&src_bak).map(|m| m.len()).unwrap_or(0)
            } else {
                0
            };
            ensure_space(
                &backups_dir_clone,
                src_len
                    .saturating_add(bak_len)
                    .saturating_add(SPACE_RESERVE),
            )?;

            let tmp_dir = backups_dir_clone.join(format!(".tmp-{backup_id}"));
            fs::create_dir_all(&tmp_dir).map_err(|e| {
                Error::new(
                    "BACKUP_IO_ERROR",
                    "Не удалось создать временную папку резервной копии",
                    format!("{}: {}", account_clone.account_ref, e.kind()),
                    "Проверьте права доступа и свободное место на диске",
                )
            })?;

            let work = (|| -> Result<(u64, Sha256, Option<Sha256>)> {
                let tmp_primary = tmp_dir.join(&save_name_owned);
                let (size, save_hash) =
                    copy_stable_and_verify(&src_primary, &tmp_primary, &account_clone)?;
                let bak_hash = if has_bak {
                    let tmp_bak = tmp_dir.join(&bak_name_owned);
                    let (_, hash) = copy_stable_and_verify(&src_bak, &tmp_bak, &account_clone)?;
                    Some(hash)
                } else {
                    None
                };
                sync_dir(&tmp_dir, &account_clone.account_ref)?;
                fs::rename(&tmp_dir, &final_dir_clone).map_err(|e| {
                    Error::new(
                        "BACKUP_IO_ERROR",
                        "Не удалось зафиксировать резервную копию на диске",
                        format!("{}: {}", account_clone.account_ref, e.kind()),
                        "Проверьте права доступа и повторите",
                    )
                })?;
                sync_dir(&backups_dir_clone, &account_clone.account_ref)?;
                Ok((size, save_hash, bak_hash))
            })();

            if work.is_err() {
                let _ = fs::remove_dir_all(&tmp_dir);
            }
            work
        })
        .await?;

        let record = SaveBackupRecord {
            id: backup_id,
            profile_id: profile.id,
            profile_name: profile.name.clone(),
            installation_id: installation.id,
            account_ref: account.account_ref.as_str().to_owned(),
            save_name: save_name.to_owned(),
            source_kind,
            save_hash,
            bak_hash,
            path: final_primary,
            size,
            created_at: now(),
            pinned,
            label: label.map(str::to_owned),
        };

        if let Err(err) = self.db.save_backup(&record).await {
            let _ = fs::remove_dir_all(&final_dir);
            return Err(err);
        }

        tracing::info!(
            backup_id = %record.id,
            profile_id = %record.profile_id,
            account_ref = %record.account_ref,
            save_name = %record.save_name,
            size = record.size,
            has_bak = record.bak_hash.is_some(),
            pinned = record.pinned,
            "создана и проверена резервная копия сохранения"
        );

        Ok(record)
    }
}

fn check_transfer_compatibility(
    source_kind: SaveOrigin,
    source_save_name: &str,
    source_profile_id: Option<Uuid>,
    target_profile: &Profile,
) -> Result<Vec<Error>> {
    let mut warnings = Vec::new();
    let is_co2_file = source_save_name.to_ascii_lowercase().ends_with(".co2");
    let is_vanilla_file = source_save_name.eq_ignore_ascii_case(VANILLA_SAVE_NAME);

    match target_profile.mode {
        ProfileMode::Vanilla => {
            if source_kind != SaveOrigin::Vanilla || !is_vanilla_file || is_co2_file {
                return Err(Error::new(
                    "MODDED_TO_VANILLA_FORBIDDEN",
                    "Перенос модифицированного сохранения в профиль Vanilla запрещён",
                    format!("источник={} файл={source_save_name}", source_kind.as_str()),
                    "В профиль Vanilla можно восстанавливать только чистую резервную копию ER0000.sl2; переименование файла или смена расширения .co2 не делают сохранение безопасным для официального онлайна",
                ));
            }
        }
        ProfileMode::Modded => {
            if source_kind == SaveOrigin::SeamlessCoop || is_co2_file {
                return Err(Error::new(
                    "SAVE_FORMAT_INCOMPATIBLE",
                    "Сохранение Seamless Co-op (.co2) нельзя переносить в обычный модовый профиль (.sl2)",
                    format!("источник={} файл={source_save_name}", source_kind.as_str()),
                    "Используйте профиль Seamless Co-op для сохранений .co2",
                ));
            }
            if source_kind == SaveOrigin::Vanilla {
                warnings.push(warning(
                    "VANILLA_COPIED_TO_MODDED",
                    "Ванильное сохранение переносится копированием в отдельный файл модового профиля",
                    format!("источник={source_save_name}"),
                    "Исходный файл ER0000.sl2 не изменяется",
                ));
            } else if source_profile_id.is_some_and(|id| id != target_profile.id) {
                warnings.push(warning(
                    "CROSS_PROFILE_RESTORE",
                    "Восстанавливается резервная копия другого модового профиля",
                    format!("целевой профиль={}", target_profile.id),
                    "Файл будет записан в отдельный сейв целевого профиля",
                ));
            }
        }
        ProfileMode::SeamlessCoop => {
            if source_kind != SaveOrigin::SeamlessCoop || !is_co2_file {
                return Err(Error::new(
                    "SAVE_FORMAT_INCOMPATIBLE",
                    "В профиль Seamless Co-op можно восстанавливать только сохранение .co2",
                    format!("источник={} файл={source_save_name}", source_kind.as_str()),
                    "Выберите резервную копию Seamless Co-op (.co2)",
                ));
            }
            if source_profile_id.is_some_and(|id| id != target_profile.id) {
                warnings.push(warning(
                    "CROSS_PROFILE_RESTORE",
                    "Восстанавливается резервная копия другого профиля Seamless Co-op",
                    format!("целевой профиль={}", target_profile.id),
                    "Файл будет записан в отдельный сейв целевого профиля",
                ));
            }
        }
    }

    Ok(warnings)
}

fn ensure_game_not_running(
    checker: &dyn GameProcessChecker,
    installation: &GameInstallation,
) -> Result<()> {
    match checker.check_game_process(installation)? {
        GameProcessState::NotRunning => Ok(()),
        GameProcessState::Running => Err(Error::new(
            "GAME_RUNNING",
            "Операция с сохранениями невозможна, пока запущена игра",
            installation.id,
            "Закройте Elden Ring и повторите операцию",
        )),
        GameProcessState::Unknown => Err(Error::new(
            "GAME_STATE_UNKNOWN",
            "Не удалось подтвердить, что игра закрыта",
            installation.id,
            "Проверьте, что Elden Ring не запущена, и повторите",
        )),
    }
}

/// Проверка процесса относится к установке, поэтому установка должна быть именно от этого профиля.
fn ensure_own_installation(installation: &GameInstallation, profile: &Profile) -> Result<()> {
    if installation.id == profile.installation_id {
        return Ok(());
    }
    Err(Error::new(
        "INSTALLATION_MISMATCH",
        "Профиль привязан к другой установке игры",
        format!("{} != {}", installation.id, profile.installation_id),
        "Используйте установку, выбранную в профиле",
    ))
}

async fn ensure_no_unfinished_session(db: &Storage, installation_id: Uuid) -> Result<()> {
    if let Some(old) = db
        .unfinished_sessions()
        .await?
        .into_iter()
        .find(|s| s.installation_id == installation_id)
    {
        return Err(Error::new(
            "SESSION_UNFINISHED",
            "Операция с сохранениями невозможна, пока не завершена сессия игры",
            format!("{}: {}", old.id, old.status.as_str()),
            "Дождитесь завершения игры и выполните восстановление сессии",
        ));
    }
    Ok(())
}

async fn check_profile_steam_cloud(
    db: &Storage,
    profile: &Profile,
    account: &SaveAccountCandidate,
) -> Result<()> {
    if let Some(steam_dir) = db
        .runtimes()
        .await?
        .into_iter()
        .find(|r| r.id == profile.runtime_id)
        .and_then(|r| r.steam_dir)
    {
        crate::saves::discover::check_steam_remotecache(
            &steam_dir,
            account.save_dir(),
            &account.account_ref,
        )?;
    }
    Ok(())
}

fn ensure_account_dir(account: &SaveAccountCandidate) -> Result<()> {
    let dir = account.save_dir();
    let meta = fs::symlink_metadata(dir).map_err(|e| {
        save_io_error(
            "SAVE_ACCOUNT_NOT_FOUND",
            "Папка выбранного аккаунта сохранений недоступна",
            dir,
            account,
            &e,
        )
    })?;
    if meta.file_type().is_symlink() {
        return Err(Error::new(
            "SAVE_SYMLINK_UNSUPPORTED",
            "Папка сохранений аккаунта не может быть символической ссылкой",
            account.account_ref.as_str(),
            "Выберите обычную папку сохранений без символических ссылок",
        ));
    }
    if !meta.is_dir() {
        return Err(Error::new(
            "SAVE_ACCOUNT_NOT_FOUND",
            "Путь аккаунта не является папкой",
            account.account_ref.as_str(),
            "Повторите поиск сохранений и выберите существующий аккаунт",
        ));
    }
    Ok(())
}

fn check_optional_regular_file(path: &Path, account: &SaveAccountCandidate) -> Result<bool> {
    match fs::symlink_metadata(path) {
        Ok(meta) => {
            if meta.file_type().is_symlink() {
                return Err(Error::new(
                    "SAVE_SYMLINK_UNSUPPORTED",
                    "Файл сохранения является символической ссылкой",
                    account.redact_path(path),
                    "Удалите символическую ссылку и используйте обычный файл сохранения",
                ));
            }
            if !meta.is_file() {
                return Err(Error::new(
                    "SAVE_IO_ERROR",
                    "Путь файла сохранения занят папкой или специальным файлом",
                    account.redact_path(path),
                    "Проверьте содержимое папки сохранений",
                ));
            }
            Ok(true)
        }
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(false),
        Err(e) => Err(save_io_error(
            "SAVE_IO_ERROR",
            "Не удалось проверить файл сохранения",
            path,
            account,
            &e,
        )),
    }
}

fn snapshot_target(
    primary: &Path,
    bak: &Path,
    account: &SaveAccountCandidate,
) -> Result<TargetSnapshot> {
    Ok(TargetSnapshot {
        primary: snapshot_one(primary, account)?,
        bak: snapshot_one(bak, account)?,
    })
}

fn snapshot_one(path: &Path, account: &SaveAccountCandidate) -> Result<Option<FileSnapshot>> {
    if !check_optional_regular_file(path, account)? {
        return Ok(None);
    }
    let stamp_before = file_stamp(path, account)?;
    let (size, hash) = hash_file(path, account)?;
    let stamp_after = file_stamp(path, account)?;
    if stamp_before != stamp_after {
        return Err(Error::new(
            "SAVE_FILE_CHANGING",
            "Файл сохранения меняется прямо сейчас",
            account.redact_path(path),
            "Дождитесь завершения записи и повторите",
        ));
    }
    Ok(Some(FileSnapshot {
        stamp: stamp_before,
        size,
        hash,
    }))
}

fn copy_stable_and_verify(
    src: &Path,
    dst: &Path,
    account: &SaveAccountCandidate,
) -> Result<(u64, Sha256)> {
    let stamp_before = file_stamp(src, account)?;
    let (size, hash) = stream_copy_with_hash(src, dst, account)?;
    let stamp_after = file_stamp(src, account)?;
    let (rehash_size, rehash_hash) = hash_file(src, account)?;
    if stamp_before != stamp_after || rehash_size != size || rehash_hash != hash {
        return Err(Error::new(
            "SAVE_FILE_CHANGING",
            "Исходный файл сохранения изменился во время копирования",
            account.redact_path(src),
            "Убедитесь, что игра и облачная синхронизация закрыты, и повторите",
        ));
    }
    let (written_size, written_hash) = hash_file(dst, account)?;
    if written_size != size || written_hash != hash {
        return Err(Error::new(
            "BACKUP_VERIFY_FAILED",
            "Проверка копии после записи не пройдена",
            account.redact_path(src),
            "Проверьте состояние диска и повторите резервное копирование",
        ));
    }
    Ok((size, hash))
}

fn copy_and_verify_exact(
    src: &Path,
    dst: &Path,
    expected_size: u64,
    expected_hash: Sha256,
    account: &SaveAccountCandidate,
) -> Result<()> {
    let (copied_size, copied_hash) = stream_copy_with_hash(src, dst, account)?;
    if copied_size != expected_size || copied_hash != expected_hash {
        return Err(Error::new(
            "BACKUP_HASH_MISMATCH",
            "Хеш резервной копии не совпал при подготовке восстановления",
            account.account_ref.as_str(),
            "Резервная копия повреждена. Выберите другую копию",
        ));
    }
    let (written_size, written_hash) = hash_file(dst, account)?;
    if written_size != expected_size || written_hash != expected_hash {
        return Err(Error::new(
            "RESTORE_VERIFY_FAILED",
            "Проверка временного файла восстановления после записи не пройдена",
            account.account_ref.as_str(),
            "Проверьте состояние диска и повторите",
        ));
    }
    Ok(())
}

fn verify_backup_record_sync(record: &SaveBackupRecord) -> Result<BackupVerification> {
    let meta = fs::symlink_metadata(&record.path).map_err(|e| {
        if e.kind() == io::ErrorKind::NotFound {
            Error::new(
                "BACKUP_MISSING",
                "Файл резервной копии отсутствует на диске",
                format!("{}: {}", record.account_ref, record.id),
                "Выберите другую резервную копию",
            )
        } else {
            Error::new(
                "BACKUP_IO_ERROR",
                "Не удалось прочитать файл резервной копии",
                format!("{}: {}", record.account_ref, e.kind()),
                "Проверьте права доступа к папке бэкапов",
            )
        }
    })?;
    if meta.file_type().is_symlink() || !meta.is_file() {
        return Err(Error::new(
            "BACKUP_MISSING",
            "Файл резервной копии повреждён или заменён ссылкой",
            format!("{}: {}", record.account_ref, record.id),
            "Выберите другую резервную копию",
        ));
    }
    let (actual_size, actual_hash) = hash_file_redacted(&record.path, &record.account_ref)?;
    if actual_size != record.size || actual_hash != record.save_hash {
        return Err(Error::new(
            "BACKUP_HASH_MISMATCH",
            "Контрольная сумма или размер резервной копии не совпадают",
            format!(
                "{}: {} (ожидалось {} байт, фактически {} байт)",
                record.account_ref, record.id, record.size, actual_size
            ),
            "Резервная копия повреждена и не может быть восстановлена. Выберите другую копию",
        ));
    }

    let bak_verified = if let Some(expected_bak) = record.bak_hash {
        let bak_path = companion_path(&record.path);
        let bak_meta = fs::symlink_metadata(&bak_path).map_err(|_| {
            Error::new(
                "BACKUP_MISSING",
                "Сопутствующий файл .bak резервной копии отсутствует",
                format!("{}: {}", record.account_ref, record.id),
                "Выберите другую резервную копию",
            )
        })?;
        if bak_meta.file_type().is_symlink() || !bak_meta.is_file() {
            return Err(Error::new(
                "BACKUP_MISSING",
                "Сопутствующий файл .bak резервной копии повреждён",
                format!("{}: {}", record.account_ref, record.id),
                "Выберите другую резервную копию",
            ));
        }
        let (_, actual_bak_hash) = hash_file_redacted(&bak_path, &record.account_ref)?;
        if actual_bak_hash != expected_bak {
            return Err(Error::new(
                "BACKUP_HASH_MISMATCH",
                "Контрольная сумма сопутствующего файла .bak не совпадает",
                format!("{}: {}", record.account_ref, record.id),
                "Резервная копия повреждена. Выберите другую копию",
            ));
        }
        Some(true)
    } else {
        None
    };

    Ok(BackupVerification {
        backup_id: record.id,
        account_ref: record.account_ref.clone(),
        save_name: record.save_name.clone(),
        save_hash: actual_hash,
        size: actual_size,
        bak_verified,
    })
}

fn rollback_after_failure(
    original_error: Error,
    pre_backup: Option<&SaveBackupRecord>,
    had_primary: bool,
    target_primary: &Path,
    target_bak: &Path,
    account: &SaveAccountCandidate,
) -> Error {
    let rb_id = Uuid::new_v4();
    let rb_primary = account.save_dir().join(format!("{STAGE_PREFIX}rb-{rb_id}"));
    let rb_bak = account
        .save_dir()
        .join(format!("{STAGE_PREFIX}rb-{rb_id}.bak"));

    let rollback_outcome: Result<()> = match pre_backup {
        Some(pre) if had_primary => (|| {
            copy_and_verify_exact(&pre.path, &rb_primary, pre.size, pre.save_hash, account)?;
            fs::rename(&rb_primary, target_primary).map_err(|e| {
                save_io_error(
                    "RECOVERY_REQUIRED",
                    "Не удалось откатить основной файл сохранения",
                    target_primary,
                    account,
                    &e,
                )
            })?;
            if let Some(bak_hash) = pre.bak_hash {
                let src_bak = companion_path(&pre.path);
                let bak_len = fs::metadata(&src_bak)
                    .map_err(|e| {
                        save_io_error(
                            "RECOVERY_REQUIRED",
                            "Не удалось прочитать .bak автокопии для отката",
                            &src_bak,
                            account,
                            &e,
                        )
                    })?
                    .len();
                copy_and_verify_exact(&src_bak, &rb_bak, bak_len, bak_hash, account)?;
                fs::rename(&rb_bak, target_bak).map_err(|e| {
                    save_io_error(
                        "RECOVERY_REQUIRED",
                        "Не удалось откатить .bak сохранения",
                        target_bak,
                        account,
                        &e,
                    )
                })?;
            } else {
                remove_if_exists(target_bak, account)?;
            }
            sync_dir(account.save_dir(), &account.account_ref)?;
            let (sz, h) = hash_file(target_primary, account)?;
            if sz != pre.size || h != pre.save_hash {
                return Err(Error::new(
                    "RECOVERY_REQUIRED",
                    "Проверка файла сохранения после отката не пройдена",
                    format!("{}: автокопия {}", account.account_ref, pre.id),
                    "Восстановите сохранение вручную из автокопии перед восстановлением",
                ));
            }
            Ok(())
        })(),
        // Основного файла не было. Если был одинокий `.bak`, автокопия хранит именно его.
        lone_bak => (|| {
            remove_if_exists(target_primary, account)?;
            if let Some(pre) = lone_bak {
                copy_and_verify_exact(&pre.path, &rb_bak, pre.size, pre.save_hash, account)?;
                fs::rename(&rb_bak, target_bak).map_err(|e| {
                    save_io_error(
                        "RECOVERY_REQUIRED",
                        "Не удалось откатить .bak сохранения",
                        target_bak,
                        account,
                        &e,
                    )
                })?;
            } else {
                remove_if_exists(target_bak, account)?;
            }
            sync_dir(account.save_dir(), &account.account_ref)?;
            Ok(())
        })(),
    };

    cleanup_stage(&rb_primary, &rb_bak);

    match rollback_outcome {
        Ok(()) => {
            tracing::warn!(
                account_ref = %account.account_ref,
                error_code = original_error.code,
                pre_backup_id = ?pre_backup.map(|b| b.id),
                "восстановление завершилось ошибкой; исходное состояние сохранения успешно восстановлено откатом"
            );
            original_error
        }
        Err(rb_err) => {
            tracing::error!(
                account_ref = %account.account_ref,
                original_code = original_error.code,
                rollback_code = rb_err.code,
                pre_backup_id = ?pre_backup.map(|b| b.id),
                "не удалось выполнить автоматический откат после сбоя восстановления"
            );
            Error::new(
                "RECOVERY_REQUIRED",
                "Сбой восстановления и автоматического отката; требуется ручная проверка",
                format!(
                    "{}: исходная ошибка={}, откат={}, автокопия={:?}",
                    account.account_ref,
                    original_error.code,
                    rb_err.code,
                    pre_backup.map(|b| b.id)
                ),
                "Не запускайте игру. Проверьте диск и восстановите сохранение из созданной автокопии",
            )
        }
    }
}

fn remove_if_exists(path: &Path, account: &SaveAccountCandidate) -> Result<()> {
    match fs::remove_file(path) {
        Err(e) if e.kind() != io::ErrorKind::NotFound => Err(save_io_error(
            "RECOVERY_REQUIRED",
            "Не удалось убрать частично записанный файл",
            path,
            account,
            &e,
        )),
        _ => Ok(()),
    }
}

/// Переносит готовый файл на свободное имя. Существующий файл не заменяет.
fn install_new(staged: &Path, target: &Path, account: &SaveAccountCandidate) -> Result<()> {
    let error = |e: io::Error| {
        if e.kind() == io::ErrorKind::AlreadyExists {
            return Error::new(
                "TARGET_SAVE_EXISTS",
                "Файл сохранения профиля появился во время копирования",
                account.redact_path(target),
                "Проверьте этот файл и используйте восстановление из резервной копии",
            );
        }
        save_io_error(
            "SAVE_WRITE_FAILED",
            "Не удалось записать отдельный файл сохранения профиля",
            target,
            account,
            &e,
        )
    };
    match fs::hard_link(staged, target) {
        Ok(()) => {
            let _ = fs::remove_file(staged);
            Ok(())
        }
        // shortcut: на ФС без жёстких ссылок между проверкой и rename остаётся крошечное окно;
        // заменить на renameat2(NOREPLACE), если такие папки сейвов встретятся.
        Err(e) if e.kind() != io::ErrorKind::AlreadyExists => {
            if fs::symlink_metadata(target).is_ok() {
                return Err(error(io::ErrorKind::AlreadyExists.into()));
            }
            fs::rename(staged, target).map_err(error)
        }
        Err(e) => Err(error(e)),
    }
}

fn stream_copy_with_hash(
    src: &Path,
    dst: &Path,
    account: &SaveAccountCandidate,
) -> Result<(u64, Sha256)> {
    let mut reader = File::open(src).map_err(|e| {
        save_io_error(
            "SAVE_IO_ERROR",
            "Не удалось открыть файл для копирования",
            src,
            account,
            &e,
        )
    })?;
    let mut writer = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(dst)
        .map_err(|e| {
            save_io_error(
                "SAVE_WRITE_FAILED",
                "Не удалось создать временный файл копии",
                dst,
                account,
                &e,
            )
        })?;
    let mut hasher = sha2::Sha256::new();
    let mut buf = [0u8; COPY_BUF_SIZE];
    let mut total = 0u64;
    loop {
        let n = reader.read(&mut buf).map_err(|e| {
            save_io_error(
                "SAVE_IO_ERROR",
                "Ошибка чтения файла при копировании",
                src,
                account,
                &e,
            )
        })?;
        if n == 0 {
            break;
        }
        writer.write_all(&buf[..n]).map_err(|e| {
            save_io_error(
                "SAVE_WRITE_FAILED",
                "Ошибка записи файла при копировании",
                dst,
                account,
                &e,
            )
        })?;
        hasher.update(&buf[..n]);
        total = total.saturating_add(n as u64);
    }
    writer.sync_all().map_err(|e| {
        save_io_error(
            "SAVE_WRITE_FAILED",
            "Не удалось сбросить буферы записанного файла на диск",
            dst,
            account,
            &e,
        )
    })?;
    Ok((total, Sha256(hasher.finalize().into())))
}

fn hash_file(path: &Path, account: &SaveAccountCandidate) -> Result<(u64, Sha256)> {
    let mut file = File::open(path).map_err(|e| {
        save_io_error(
            "SAVE_IO_ERROR",
            "Не удалось открыть файл для расчёта SHA-256",
            path,
            account,
            &e,
        )
    })?;
    let mut hasher = sha2::Sha256::new();
    let mut buf = [0u8; COPY_BUF_SIZE];
    let mut total = 0u64;
    loop {
        let n = file.read(&mut buf).map_err(|e| {
            save_io_error(
                "SAVE_IO_ERROR",
                "Ошибка чтения файла при расчёте SHA-256",
                path,
                account,
                &e,
            )
        })?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
        total = total.saturating_add(n as u64);
    }
    Ok((total, Sha256(hasher.finalize().into())))
}

fn hash_file_redacted(path: &Path, account_ref: &str) -> Result<(u64, Sha256)> {
    let mut file = File::open(path).map_err(|e| {
        Error::new(
            "BACKUP_IO_ERROR",
            "Не удалось открыть файл резервной копии",
            format!("{account_ref}: {}", e.kind()),
            "Проверьте права доступа к папке бэкапов",
        )
    })?;
    let mut hasher = sha2::Sha256::new();
    let mut buf = [0u8; COPY_BUF_SIZE];
    let mut total = 0u64;
    loop {
        let n = file.read(&mut buf).map_err(|e| {
            Error::new(
                "BACKUP_IO_ERROR",
                "Ошибка чтения файла резервной копии",
                format!("{account_ref}: {}", e.kind()),
                "Проверьте состояние диска и повторите",
            )
        })?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
        total = total.saturating_add(n as u64);
    }
    Ok((total, Sha256(hasher.finalize().into())))
}

fn file_stamp(path: &Path, account: &SaveAccountCandidate) -> Result<FileStamp> {
    let meta = fs::symlink_metadata(path).map_err(|e| {
        save_io_error(
            "SAVE_IO_ERROR",
            "Не удалось прочитать метаданные файла сохранения",
            path,
            account,
            &e,
        )
    })?;
    #[cfg(unix)]
    let (dev, ino) = {
        use std::os::unix::fs::MetadataExt;
        (meta.dev(), meta.ino())
    };
    Ok(FileStamp {
        len: meta.len(),
        modified: meta.modified().ok(),
        #[cfg(unix)]
        dev,
        #[cfg(unix)]
        ino,
    })
}

fn companion_path(primary: &Path) -> PathBuf {
    let mut os = primary.as_os_str().to_os_string();
    os.push(".bak");
    PathBuf::from(os)
}

fn profile_backups_dir(workspace: &Workspace, profile_id: Uuid) -> PathBuf {
    workspace.profile_dir(profile_id).join("backups")
}

/// Снимает блокировку явно: закрытия файла мало, пока копия дескриптора есть у процесса,
/// запущенного параллельно и ещё не дошедшего до `exec`.
pub(super) struct SaveLock(pub(super) File);

impl Drop for SaveLock {
    fn drop(&mut self) {
        let _ = self.0.unlock();
    }
}

pub(super) fn lock_profile_saves(workspace: &Workspace, profile_id: Uuid) -> Result<SaveLock> {
    let dir = profile_backups_dir(workspace, profile_id);
    fs::create_dir_all(&dir).map_err(|e| {
        Error::new(
            "BACKUP_IO_ERROR",
            "Не удалось подготовить папку резервных копий профиля",
            format!("{profile_id}: {}", e.kind()),
            "Проверьте права доступа к папке приложения",
        )
    })?;
    let path = dir.join(".saves.lock");
    let file = File::create(&path).map_err(|e| {
        Error::new(
            "BACKUP_IO_ERROR",
            "Не удалось открыть файл блокировки операций с сохранениями",
            format!("{profile_id}: {}", e.kind()),
            "Проверьте права доступа к папке приложения",
        )
    })?;
    match file.try_lock() {
        Ok(()) => Ok(SaveLock(file)),
        Err(TryLockError::WouldBlock) => Err(Error::new(
            "SAVES_BUSY",
            "Другая операция с сохранениями этого профиля ещё не завершена",
            profile_id,
            "Дождитесь окончания текущей операции и повторите",
        )),
        Err(TryLockError::Error(e)) => Err(Error::new(
            "BACKUP_IO_ERROR",
            "Ошибка блокировки операций с сохранениями",
            format!("{profile_id}: {}", e.kind()),
            "Повторите операцию",
        )),
    }
}

/// Одна операция на папку аккаунта: `ER0000.sl2` общий для всех профилей Vanilla.
/// Под блокировкой любой файл подготовки — остаток прерванной операции, его данные есть в копии.
pub(super) fn lock_account(
    workspace: &Workspace,
    account: &SaveAccountCandidate,
) -> Result<SaveLock> {
    let failed = |e: &io::Error| {
        Error::new(
            "BACKUP_IO_ERROR",
            "Не удалось заблокировать папку сохранений аккаунта",
            format!("{}: {}", account.account_ref, e.kind()),
            "Проверьте права доступа к папке приложения",
        )
    };
    let dir = workspace.locations().data.join("locks");
    fs::create_dir_all(&dir).map_err(|e| failed(&e))?;
    let file = File::create(dir.join(format!("saves-{}.lock", account.account_ref)))
        .map_err(|e| failed(&e))?;
    let lock = match file.try_lock() {
        Ok(()) => SaveLock(file),
        Err(TryLockError::WouldBlock) => {
            return Err(Error::new(
                "SAVES_BUSY",
                "Другая операция с сохранениями этого аккаунта ещё не завершена",
                &account.account_ref,
                "Дождитесь окончания текущей операции и повторите",
            ));
        }
        Err(TryLockError::Error(e)) => return Err(failed(&e)),
    };
    for entry in fs::read_dir(account.save_dir())
        .into_iter()
        .flatten()
        .flatten()
    {
        if entry
            .file_name()
            .to_string_lossy()
            .starts_with(STAGE_PREFIX)
        {
            let _ = fs::remove_file(entry.path());
        }
    }
    Ok(lock)
}

fn cleanup_stage(primary: &Path, bak: &Path) {
    let _ = fs::remove_file(primary);
    let _ = fs::remove_file(bak);
}

fn remove_tree(path: &Path, account_ref: &str) -> Result<()> {
    match fs::remove_dir_all(path) {
        Err(e) if e.kind() != io::ErrorKind::NotFound => Err(Error::new(
            "BACKUP_IO_ERROR",
            "Не удалось удалить старую папку резервной копии",
            format!("{account_ref}: {}", e.kind()),
            "Проверьте права доступа к папке бэкапов",
        )),
        _ => Ok(()),
    }
}

#[cfg(unix)]
fn sync_dir(dir: &Path, account_ref: &AccountRef) -> Result<()> {
    File::open(dir).and_then(|d| d.sync_all()).map_err(|e| {
        Error::new(
            "SAVE_WRITE_FAILED",
            "Не удалось синхронизировать каталог на диске",
            format!("{account_ref}: {}", e.kind()),
            "Проверьте состояние диска и права доступа",
        )
    })
}

#[cfg(not(unix))]
fn sync_dir(_dir: &Path, _account_ref: &AccountRef) -> Result<()> {
    Ok(())
}

async fn blocking<T: Send + 'static>(
    work: impl FnOnce() -> Result<T> + Send + 'static,
) -> Result<T> {
    tokio::task::spawn_blocking(work).await.unwrap_or_else(|e| {
        Err(Error::new(
            "SAVE_TASK_FAILED",
            "Операция с сохранениями прервана внутренней ошибкой",
            e,
            "Повторите операцию",
        ))
    })
}

fn validate_label(label: &str) -> Result<()> {
    if label.trim().is_empty() || label.chars().any(char::is_control) {
        return Err(Error::new(
            "INVALID_VALUE",
            "Недопустимая метка резервной копии",
            "label",
            "Укажите непустую метку без управляющих символов",
        ));
    }
    Ok(())
}

fn save_io_error(
    default_code: &'static str,
    message: &'static str,
    path: &Path,
    account: &SaveAccountCandidate,
    error: &io::Error,
) -> Error {
    let detail = format!(
        "{}: {}",
        account.redact_path(path),
        account.redact_text(&error.to_string())
    );
    match error.kind() {
        io::ErrorKind::StorageFull | io::ErrorKind::QuotaExceeded => Error::new(
            "DISK_FULL",
            "Недостаточно места на диске",
            detail,
            "Освободите место на диске и повторите",
        ),
        io::ErrorKind::PermissionDenied | io::ErrorKind::ReadOnlyFilesystem => Error::new(
            "SAVE_ACCESS_DENIED",
            "Нет прав на запись или чтение файла сохранения",
            detail,
            "Проверьте права доступа и что диск не защищён от записи",
        ),
        _ => Error::new(
            default_code,
            message,
            detail,
            "Проверьте диск, права доступа и повторите операцию",
        ),
    }
}

fn warning(
    code: &'static str,
    message: &'static str,
    detail: impl ToString,
    fix: &'static str,
) -> Error {
    let mut err = Error::new(code, message, detail, fix);
    err.severity = Severity::Warning;
    err
}
