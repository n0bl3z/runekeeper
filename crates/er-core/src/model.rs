use std::{
    collections::{BTreeSet, HashSet},
    fmt,
    path::{Component, Path, PathBuf},
    str::FromStr,
    time::{SystemTime, UNIX_EPOCH},
};

use serde::{Deserialize, Deserializer, Serialize, Serializer};
use serde_json::Value;
use sha2::Digest;
use uuid::Uuid;

use crate::{Error, Result};

pub const ELDEN_RING: &str = "eldenring";

/// Секунды Unix, UTC. В этом виде хранятся все даты.
pub fn now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs() as i64)
}

/// Перечисление с одним текстовым видом для БД и JSON.
macro_rules! text_enum {
    ($(#[$meta:meta])* $name:ident { $($variant:ident = $text:literal),+ $(,)? }) => {
        $(#[$meta])*
        #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
        pub enum $name { $(#[serde(rename = $text)] $variant),+ }

        impl $name {
            pub const fn as_str(self) -> &'static str {
                match self { $(Self::$variant => $text),+ }
            }
        }

        impl FromStr for $name {
            type Err = Error;
            fn from_str(text: &str) -> Result<Self> {
                match text {
                    $($text => Ok(Self::$variant),)+
                    _ => Err(invalid(stringify!($name), text)),
                }
            }
        }
    };
}

text_enum!(SourceKind { Steam = "steam", Manual = "manual" });
text_enum!(
    /// Состояния раздела 3.3.
    InstallationStatus {
        Detected = "detected",
        Configured = "configured",
        Supported = "supported",
        Experimental = "experimental",
        Unsupported = "unsupported",
        Missing = "missing",
    }
);
text_enum!(RuntimeKind {
    WindowsNative = "windows_native",
    SteamProton = "steam_proton",
    WineCustom = "wine_custom",
    ExternalSupported = "external_supported",
});
text_enum!(EngineStatus {
    Installed = "installed",
    Missing = "missing",
    Damaged = "damaged",
});
text_enum!(Provider { Local = "local", Nexus = "nexus", GitHub = "github" });
text_enum!(Compatibility {
    Unknown = "unknown",
    Compatible = "compatible",
    Incompatible = "incompatible",
});
text_enum!(FileRole {
    Package = "package",
    Native = "native",
    Proxy = "proxy",
    Config = "config",
    Readme = "readme",
    Unknown = "unknown",
});
text_enum!(ContentKind {
    Ordinary = "ordinary",
    Graphics = "graphics",
    Utility = "utility",
    Overhaul = "overhaul",
    OverhaulAddon = "overhaul_addon",
    CompatibilityPatch = "compatibility_patch",
    Unknown = "unknown",
});
text_enum!(ProfileKind {
    Vanilla = "vanilla",
    ModdedVanilla = "modded_vanilla",
    Overhaul = "overhaul",
});
text_enum!(LaunchStrategy {
    Me3Managed = "me3_managed",
    Me2ManagedLegacy = "me2_managed_legacy",
    ImportOnly = "import_only",
});
text_enum!(ProfileMode {
    Vanilla = "vanilla",
    Modded = "modded",
    SeamlessCoop = "seamless_coop",
});
text_enum!(SavePolicy { Vanilla = "vanilla", Isolated = "isolated" });
text_enum!(Relation {
    Required = "required",
    Optional = "optional",
    Incompatible = "incompatible",
    // Указания о порядке. Действуют, только если второй мод включён.
    LoadBefore = "load_before",
    LoadAfter = "load_after",
});
text_enum!(
    /// Кто объявил зависимость. Эвристика — догадка, она не блокирует запуск.
    Evidence {
        Author = "author",
        User = "user",
        Recipe = "recipe",
        Heuristic = "heuristic",
    }
);

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub struct Sha256(pub [u8; 32]);

impl Sha256 {
    pub fn read(mut reader: impl std::io::Read) -> std::io::Result<Self> {
        let mut digest = sha2::Sha256::new();
        let mut block = [0; 65536];
        loop {
            let n = reader.read(&mut block)?;
            if n == 0 {
                return Ok(Self(digest.finalize().into()));
            }
            digest.update(&block[..n]);
        }
    }

    pub fn of(bytes: &[u8]) -> Self {
        Self(sha2::Sha256::digest(bytes).into())
    }
}

impl fmt::Display for Sha256 {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.iter().try_for_each(|byte| write!(f, "{byte:02x}"))
    }
}

impl fmt::Debug for Sha256 {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Display::fmt(self, f)
    }
}

impl FromStr for Sha256 {
    type Err = Error;
    fn from_str(text: &str) -> Result<Self> {
        if text.len() != 64 || !text.bytes().all(|b| b.is_ascii_hexdigit()) {
            return Err(invalid("sha256", text));
        }
        let mut bytes = [0; 32];
        for (i, byte) in bytes.iter_mut().enumerate() {
            *byte = u8::from_str_radix(&text[i * 2..i * 2 + 2], 16).expect("проверено выше");
        }
        Ok(Self(bytes))
    }
}

impl Serialize for Sha256 {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.collect_str(self)
    }
}

impl<'de> Deserialize<'de> for Sha256 {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        String::deserialize(deserializer)?
            .parse()
            .map_err(serde::de::Error::custom)
    }
}

// GameInstallation, Runtime и EngineVersion намеренно без Serialize:
// serde не переносит PathBuf не в UTF-8.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GameInstallation {
    pub id: Uuid,
    pub game_id: String,
    pub source_kind: SourceKind,
    pub exe_path: PathBuf,
    pub game_root: PathBuf,
    pub display_name: String,
    pub version: Option<String>,
    pub exe_hash: Option<Sha256>,
    pub regulation_hash: Option<Sha256>,
    pub steam_library: Option<PathBuf>,
    pub steam_app_id: Option<u32>,
    pub status: InstallationStatus,
}

impl GameInstallation {
    pub fn validate(&self) -> Result<()> {
        check_id(self.id)?;
        check_text(&self.game_id, "game_id")?;
        check_text(&self.display_name, "display_name")?;
        check_path(&self.exe_path, "exe_path")?;
        check_path(&self.game_root, "game_root")?;
        if let Some(path) = &self.steam_library {
            check_path(path, "steam_library")?;
        }
        if self.exe_path == self.game_root || !self.exe_path.starts_with(&self.game_root) {
            return Err(Error::new(
                "EXE_OUTSIDE_GAME_ROOT",
                "Файл игры находится вне её папки",
                self.exe_path.display(),
                "Выберите папку, в которой лежит файл игры",
            ));
        }
        Ok(())
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Runtime {
    pub id: Uuid,
    pub kind: RuntimeKind,
    pub runner_path: Option<PathBuf>,
    pub runner_version: Option<String>,
    pub prefix_path: Option<PathBuf>,
    pub work_dir: Option<PathBuf>,
    /// Корень клиента Steam, если среда от него зависит.
    pub steam_dir: Option<PathBuf>,
    /// Название или версия Steam Linux Runtime.
    pub steam_runtime: Option<String>,
    pub capabilities: BTreeSet<String>,
}

impl Runtime {
    pub fn validate(&self) -> Result<()> {
        check_id(self.id)?;
        for (path, field) in [
            (&self.runner_path, "runner_path"),
            (&self.prefix_path, "prefix_path"),
            (&self.work_dir, "work_dir"),
            (&self.steam_dir, "steam_dir"),
        ] {
            if let Some(path) = path {
                check_path(path, field)?;
            }
        }
        Ok(())
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EngineVersion {
    pub id: Uuid,
    pub engine: String,
    pub version: String,
    pub target: String,
    pub artifact_hash: Sha256,
    pub path: PathBuf,
    pub status: EngineStatus,
}

impl EngineVersion {
    pub fn validate(&self) -> Result<()> {
        check_id(self.id)?;
        check_text(&self.engine, "engine")?;
        check_text(&self.version, "version")?;
        check_text(&self.target, "target")?;
        check_path(&self.path, "path")
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Mod {
    pub classification: crate::Classification,
    pub id: Uuid,
    pub name: String,
    pub author: Option<String>,
    pub provider: Provider,
    pub provider_game: Option<String>,
    pub provider_mod_id: Option<String>,
    pub source_url: Option<String>,
    pub created_at: i64,
}

impl Mod {
    pub fn validate(&self) -> Result<()> {
        self.classification.validate()?;
        check_id(self.id)?;
        check_text(&self.name, "name")
    }
}

/// Неизменяемая версия мода. Обновление — новая запись, а не правка этой.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct ModVersion {
    pub id: Uuid,
    pub mod_id: Uuid,
    pub version_label: String,
    pub provider_file_id: Option<String>,
    /// `None`, если мод импортирован из папки.
    pub archive_hash: Option<Sha256>,
    pub manifest: Value,
    pub installed_at: i64,
    pub compatibility: Compatibility,
}

impl ModVersion {
    pub fn validate(&self) -> Result<()> {
        check_id(self.id)?;
        check_id(self.mod_id)?;
        check_text(&self.version_label, "version_label")?;
        check_object(&self.manifest, "manifest")
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct ModFile {
    /// Имя в источнике как есть. Для записи на диск не использовать.
    pub original_path: String,
    /// Путь внутри папки версии с исходным регистром и `/`. Из него строится ключ конфликтов.
    pub managed_path: String,
    pub content_hash: Sha256,
    pub size: u64,
    pub role: FileRole,
}

/// Объявленная связь версии мода с другим модом.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Dependency {
    /// Название, под которым мод указал автор.
    pub name: String,
    /// `None`, если такого мода нет в библиотеке.
    pub mod_id: Option<Uuid>,
    /// Точная метка версии. `None` — любая.
    pub version_label: Option<String>,
    /// Диапазон вида `>=1.2, <2`. Действует вместе с `version_label`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub version_range: Option<String>,
    /// Должны выполняться все. Пустой список — зависимость действует всегда.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub conditions: Vec<crate::Condition>,
    pub relation: Relation,
    pub evidence: Evidence,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Profile {
    pub id: Uuid,
    pub name: String,
    pub installation_id: Uuid,
    pub runtime_id: Uuid,
    pub engine_version_id: Option<Uuid>,
    pub mode: ProfileMode,
    pub save_policy: SavePolicy,
    /// Отсутствует в старых снапшотах. Основа загружается до всех дополнений.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub overhaul: Option<crate::OverhaulBase>,
    pub settings: Value,
    /// Порядок элементов и есть приоритет: первый загружается первым.
    pub mods: Vec<ProfileMod>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProfileMod {
    pub mod_id: Uuid,
    pub version_id: Uuid,
    pub enabled: bool,
    pub options: Value,
}

impl Profile {
    pub fn validate(&self) -> Result<()> {
        check_id(self.id)?;
        check_text(&self.name, "name")?;
        check_object(&self.settings, "settings")?;
        if let Some(base) = self.overhaul {
            check_id(base.mod_id)?;
            check_id(base.version_id)?;
            if self.mode != ProfileMode::Modded
                || self
                    .mods
                    .iter()
                    .any(|m| m.mod_id == base.mod_id || m.version_id == base.version_id)
            {
                return Err(crate::base_conflict(base.version_id));
            }
        }
        let vanilla = self.mode == ProfileMode::Vanilla;
        if vanilla != (self.save_policy == SavePolicy::Vanilla) {
            return Err(Error::new(
                "SAVE_POLICY_MISMATCH",
                "Режим профиля не подходит к выбранному сохранению",
                format!("{} / {}", self.mode.as_str(), self.save_policy.as_str()),
                "Ванильный сейв доступен только профилю Vanilla, остальным нужен отдельный",
            ));
        }
        if vanilla && self.mods.iter().any(|m| m.enabled) {
            return Err(Error::new(
                "VANILLA_HAS_MODS",
                "В профиле Vanilla включены моды",
                &self.name,
                "Отключите моды или смените режим профиля",
            ));
        }
        let mut seen = HashSet::new();
        for item in &self.mods {
            check_object(&item.options, "options")?;
            if !seen.insert(item.mod_id) {
                return Err(Error::new(
                    "DUPLICATE_PROFILE_MOD",
                    "Мод добавлен в профиль дважды",
                    item.mod_id,
                    "Оставьте одну версию мода",
                ));
            }
        }
        Ok(())
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SnapshotManifest {
    pub schema_version: u32,
    pub profile: Profile,
}

/// Состояние профиля на момент создания. Хеш считается по точному тексту манифеста.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Snapshot {
    pub id: Uuid,
    pub profile_id: Uuid,
    pub manifest_hash: Sha256,
    pub manifest_json: String,
    pub created_at: i64,
}

impl Snapshot {
    // Сохраняем формат и хеш прежних профилей. Старый читатель должен отвергнуть
    // снапшот с основой, иначе при восстановлении он пропустил бы её.
    fn schema_version(profile: &Profile) -> u32 {
        if profile.overhaul.is_some() { 2 } else { 1 }
    }

    pub fn new(profile: &Profile) -> Result<Self> {
        profile.validate()?;
        let manifest_json = serde_json::to_string(&SnapshotManifest {
            schema_version: Self::schema_version(profile),
            profile: profile.clone(),
        })
        .expect("в профиле нет путей и нестроковых ключей");
        Ok(Self {
            id: Uuid::new_v4(),
            profile_id: profile.id,
            manifest_hash: Sha256::of(manifest_json.as_bytes()),
            manifest_json,
            created_at: now(),
        })
    }

    /// Проверяет хеш и версию схемы, затем разбирает манифест.
    pub fn manifest(&self) -> Result<SnapshotManifest> {
        let broken = |detail: String| {
            Error::new(
                "SNAPSHOT_INVALID",
                "Снапшот повреждён или создан другой версией приложения",
                detail,
                "Выберите другой снапшот или обновите приложение",
            )
        };
        if Sha256::of(self.manifest_json.as_bytes()) != self.manifest_hash {
            return Err(broken(format!("{}: хеш не совпал", self.id)));
        }
        let manifest: SnapshotManifest =
            serde_json::from_str(&self.manifest_json).map_err(|e| broken(e.to_string()))?;
        if manifest.schema_version != Self::schema_version(&manifest.profile)
            || manifest.profile.id != self.profile_id
        {
            return Err(broken(format!(
                "schema_version {}, профиль {}",
                manifest.schema_version, manifest.profile.id
            )));
        }
        manifest
            .profile
            .validate()
            .map_err(|e| broken(e.to_string()))?;
        Ok(manifest)
    }
}

fn invalid(field: &str, value: &str) -> Error {
    Error::new(
        "INVALID_VALUE",
        "Недопустимое значение поля",
        format!("{field}: {value:?}"),
        "Проверьте введённые данные",
    )
}

fn check_id(id: Uuid) -> Result<()> {
    if id.is_nil() {
        return Err(invalid("id", "00000000-0000-0000-0000-000000000000"));
    }
    Ok(())
}

fn check_text(text: &str, field: &str) -> Result<()> {
    if text.trim().is_empty() || text.chars().any(char::is_control) {
        return Err(invalid(field, text));
    }
    Ok(())
}

fn check_object(value: &Value, field: &str) -> Result<()> {
    if !value.is_object() {
        return Err(invalid(field, "ожидается объект JSON"));
    }
    Ok(())
}

fn check_path(path: &Path, field: &str) -> Result<()> {
    if !path.is_absolute() || path.components().any(|c| c == Component::ParentDir) {
        return Err(Error::new(
            "INVALID_PATH",
            "Нужен абсолютный путь без переходов ..",
            format!("{field}: {}", path.display()),
            "Укажите полный путь",
        ));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn abs(path: &str) -> PathBuf {
        PathBuf::from(if cfg!(windows) { "C:/" } else { "/" }).join(path)
    }

    fn profile() -> Profile {
        Profile {
            id: Uuid::new_v4(),
            name: "Основной".into(),
            installation_id: Uuid::new_v4(),
            runtime_id: Uuid::new_v4(),
            engine_version_id: None,
            mode: ProfileMode::Modded,
            save_policy: SavePolicy::Isolated,
            overhaul: None,
            settings: json!({}),
            mods: vec![ProfileMod {
                mod_id: Uuid::new_v4(),
                version_id: Uuid::new_v4(),
                enabled: true,
                options: json!({}),
            }],
        }
    }

    #[test]
    fn installation_requires_exe_inside_absolute_root() {
        let good = GameInstallation {
            id: Uuid::new_v4(),
            game_id: ELDEN_RING.into(),
            source_kind: SourceKind::Manual,
            exe_path: abs("Игры/ELDEN RING/Game/eldenring.exe"),
            game_root: abs("Игры/ELDEN RING/Game"),
            display_name: "Elden Ring".into(),
            version: None,
            exe_hash: None,
            regulation_hash: None,
            steam_library: None,
            steam_app_id: None,
            status: InstallationStatus::Detected,
        };
        good.validate().unwrap();
        for (exe, root, code) in [
            (
                abs("Игры/Game 2/eldenring.exe"),
                abs("Игры/Game"),
                "EXE_OUTSIDE_GAME_ROOT",
            ),
            (abs("Game"), abs("Game"), "EXE_OUTSIDE_GAME_ROOT"),
            (
                abs("Game/../other/eldenring.exe"),
                abs("Game"),
                "INVALID_PATH",
            ),
            ("Game/eldenring.exe".into(), "Game".into(), "INVALID_PATH"),
        ] {
            let bad = GameInstallation {
                exe_path: exe,
                game_root: root,
                ..good.clone()
            };
            assert_eq!(bad.validate().unwrap_err().code, code);
        }
        let bad = GameInstallation {
            id: Uuid::nil(),
            ..good
        };
        assert_eq!(bad.validate().unwrap_err().code, "INVALID_VALUE");
    }

    #[test]
    fn profile_rules() {
        profile().validate().unwrap();

        let mut p = profile();
        p.save_policy = SavePolicy::Vanilla;
        assert_eq!(p.validate().unwrap_err().code, "SAVE_POLICY_MISMATCH");
        p.mode = ProfileMode::Vanilla;
        assert_eq!(p.validate().unwrap_err().code, "VANILLA_HAS_MODS");
        p.mods[0].enabled = false;
        p.validate().unwrap();

        let mut p = profile();
        p.mods.push(ProfileMod {
            version_id: Uuid::new_v4(),
            ..p.mods[0].clone()
        });
        assert_eq!(p.validate().unwrap_err().code, "DUPLICATE_PROFILE_MOD");

        let mut p = profile();
        p.settings = json!([]);
        assert_eq!(p.validate().unwrap_err().code, "INVALID_VALUE");
    }

    #[test]
    fn snapshot_restores_profile_and_detects_changes() {
        let p = profile();
        let mut snapshot = Snapshot::new(&p).unwrap();
        assert_eq!(snapshot.manifest().unwrap().profile, p);
        snapshot.manifest_json = snapshot.manifest_json.replace("Основной", "Другой");
        assert_eq!(snapshot.manifest().unwrap_err().code, "SNAPSHOT_INVALID");
    }

    #[test]
    fn text_forms_round_trip() {
        assert_eq!(
            "steam_proton".parse::<RuntimeKind>().unwrap(),
            RuntimeKind::SteamProton
        );
        assert_eq!(
            serde_json::to_value(RuntimeKind::SteamProton).unwrap(),
            RuntimeKind::SteamProton.as_str()
        );
        assert!("steam".parse::<RuntimeKind>().is_err());

        let hash = Sha256::of(b"abc");
        assert_eq!(
            hash.to_string(),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
        assert_eq!(hash.to_string().parse::<Sha256>().unwrap(), hash);
        assert!("é".repeat(32).parse::<Sha256>().is_err());
    }
}
