//! Поддерживаемое подмножество ME3 v1 и legacy TOML. Ничего не исполняем.
use super::{io_error, stage::Staged};
use crate::layout::{Roots, extension, role};
use er_core::{FileRole, Result, managed::*, normalized_key};
use serde::{Deserialize, Serialize};
use std::{collections::BTreeSet, fs};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Method {
    Me3,
    Me2,
    Recipe,
    Heuristic,
}

#[derive(Debug, Clone, Serialize)]
pub struct Discovery {
    pub method: Method,
    pub schema_version: u32,
    pub evidence: String,
    pub components: Vec<Component>,
    pub blockers: Vec<String>,
    pub savefile_hint: Option<String>,
}

fn component(path: String, id: String, role: Role, source: &str) -> Component {
    Component {
        component_id: id,
        role,
        relative_path: path,
        required: true,
        source_evidence: source.into(),
        hash: None,
        load_before: vec![],
        load_after: vec![],
    }
}

fn relative(config: &str, path: &str) -> Result<String> {
    let clean = path.replace('\\', "/");
    let clean = clean.strip_prefix("./").unwrap_or(&clean);
    normalized_key(clean)?;
    Ok(match config.rsplit_once('/') {
        Some((dir, _)) => format!("{dir}/{clean}"),
        None => clean.to_owned(),
    })
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Dependency {
    id: String,
    #[serde(default)]
    optional: bool,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Entry {
    id: Option<String>,
    path: String,
    enabled: Option<bool>,
    #[serde(default)]
    load_after: Vec<Dependency>,
    #[serde(default)]
    load_before: Vec<Dependency>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Game {
    game: String,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Me3 {
    #[serde(rename = "profileVersion")]
    version: String,
    #[serde(default)]
    supports: Vec<Game>,
    savefile: Option<String>,
    start_online: Option<bool>,
    #[serde(default)]
    packages: Vec<Entry>,
    #[serde(default)]
    natives: Vec<Entry>,
}

fn parse_me3(path: &str, text: &str) -> Result<Discovery> {
    let profile: Me3 = toml::from_str(text).map_err(parse_error)?;
    if profile.version != "v1"
        || profile.start_online == Some(true)
        || profile
            .supports
            .iter()
            .any(|g| g.game != er_core::ELDEN_RING)
    {
        return Err(invalid("Неподдерживаемая версия ME3, игра или онлайн"));
    }
    let mut components = vec![];
    if let Some(hint) = &profile.savefile {
        normalized_key(&hint.replace('\\', "/"))?;
    }
    let mut edges = vec![];
    for (entries, kind) in [
        (profile.packages, Role::Package),
        (profile.natives, Role::Native),
    ] {
        for e in entries {
            let target = relative(path, &e.path)?;
            if e.enabled == Some(false) {
                continue;
            }
            if kind == Role::Native && (e.id.is_some() || role(&target) != FileRole::Native) {
                return Err(invalid(&target));
            }
            let id =
                e.id.unwrap_or_else(|| target.rsplit('/').next().unwrap().into());
            components.push(component(target, id, kind, path));
            edges.push((e.load_before, e.load_after));
        }
    }
    let names: BTreeSet<_> = components.iter().map(|c| c.component_id.clone()).collect();
    let resolve = |list: Vec<Dependency>| {
        list.into_iter()
            .filter(|d| !d.optional || names.contains(&d.id))
            .map(|d| d.id)
            .collect()
    };
    for (c, (before, after)) in components.iter_mut().zip(edges) {
        c.load_before = resolve(before);
        c.load_after = resolve(after);
    }
    order(&components)?;
    Ok(Discovery {
        method: Method::Me3,
        schema_version: 1,
        evidence: path.into(),
        components,
        blockers: vec![],
        savefile_hint: profile.savefile,
    })
}

#[derive(Default, Deserialize)]
#[serde(deny_unknown_fields, default)]
struct Engine {
    debug: bool,
    external_dlls: Vec<String>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Mod {
    enabled: bool,
    name: String,
    path: String,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Loader {
    enabled: bool,
    #[serde(default)]
    loose_params: bool,
    mods: Vec<Mod>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Switch {
    enabled: bool,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Extension {
    mod_loader: Loader,
    scylla_hide: Option<Switch>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Me2 {
    extension: Extension,
    #[serde(default)]
    modengine: Engine,
}

fn parse_error(error: toml::de::Error) -> er_core::Error {
    invalid(error.message())
}

fn parse_me2(path: &str, text: &str) -> Result<Discovery> {
    let profile: Me2 = toml::from_str(text).map_err(parse_error)?;
    let loader = profile.extension.mod_loader;
    if loader.loose_params
        || profile.modengine.debug
        || profile.extension.scylla_hide.is_some_and(|x| x.enabled)
    {
        return Err(invalid("Неподдерживаемое расширение ME2"));
    }
    let mut components = vec![];
    for item in loader.mods {
        let target = relative(path, &item.path)?;
        if loader.enabled && item.enabled {
            components.push(component(target, item.name, Role::Package, path));
        }
    }
    for dll in profile.modengine.external_dlls {
        let target = relative(path, &dll)?;
        if role(&target) != FileRole::Native {
            return Err(invalid(&target));
        }
        let id = target.rsplit('/').next().unwrap().into();
        components.push(component(target, id, Role::Native, path));
    }
    order(&components)?;
    Ok(Discovery {
        method: Method::Me2,
        schema_version: 2,
        evidence: path.into(),
        components,
        blockers: vec![],
        savefile_hint: None,
    })
}

pub(super) fn inspect(stage: &Staged) -> Result<Vec<Discovery>> {
    let mut candidates = vec![];
    let mut remaining = 8 << 20;
    for file in &stage.files {
        let path = &file.original_path;
        let ext = extension(path);
        if !matches!(ext.as_str(), "me3" | "toml") {
            continue;
        }
        let me3 = ext == "me3";
        let result = if file.size > remaining || file.size > 1 << 20 {
            Err(invalid("Превышен лимит чтения конфигов"))
        } else {
            remaining -= file.size;
            let data = fs::read(stage.dir.join("payload").join(path)).map_err(io_error)?;
            match std::str::from_utf8(&data) {
                Err(_) => Err(invalid("Конфиг не в UTF-8")),
                Ok(text) if me3 => parse_me3(path, text),
                Ok(text)
                    if text.contains("mod_loader")
                        || text.contains("[modengine]")
                        || path.ends_with("config_eldenring.toml") =>
                {
                    parse_me2(path, text)
                }
                _ => continue,
            }
        };
        candidates.push(result.unwrap_or_else(|error| Discovery {
            method: if me3 { Method::Me3 } else { Method::Me2 },
            schema_version: if me3 { 1 } else { 2 },
            evidence: path.clone(),
            components: vec![],
            blockers: vec![error.detail],
            savefile_hint: None,
        }));
    }
    candidates.sort_by_key(|c| c.method != Method::Me3);
    Ok(candidates)
}

/// Не оставляем изменяемые файлы внутри активного пакета или рядом с DLL
/// единственным экземпляром в библиотеке. Конфиги самого загрузчика не переносим.
pub(super) fn adjacent(stage: &Staged, candidates: &[Discovery], components: &mut Vec<Component>) {
    let configs: BTreeSet<_> = candidates.iter().map(|c| c.evidence.as_str()).collect();
    let mut packages = BTreeSet::new();
    let mut dll_dirs = BTreeSet::new();
    let mut known = BTreeSet::new();
    let parent = |p: &str| {
        p.rsplit_once('/')
            .map_or(String::new(), |(dir, _)| dir.to_owned())
    };
    for c in components.iter() {
        let path = &c.relative_path;
        known.insert(path.clone());
        match c.role {
            Role::Package | Role::OptionalAddon => {
                packages.insert(path.clone());
            }
            Role::Native => {
                dll_dirs.insert(parent(path));
            }
            _ => {}
        }
    }
    for f in &stage.files {
        let path = &f.original_path;
        if known.contains(path)
            || configs.contains(path.as_str())
            || !matches!(extension(path).as_str(), "ini" | "toml")
        {
            continue;
        }
        if dll_dirs.contains(&parent(path))
            || packages.contains(".")
            || path
                .match_indices('/')
                .any(|(end, _)| packages.contains(&path[..end]))
        {
            let mut config = component(
                path.clone(),
                format!("config-{}", components.len()),
                Role::Config,
                "Соседний конфиг выбранного компонента",
            );
            config.required = false;
            components.push(config);
        }
    }
}

pub(super) fn heuristic(stage: &Staged) -> Discovery {
    let mut roots = Roots::find(&stage.entries).package;
    for f in &stage.files {
        let path = &f.original_path;
        for (i, _) in path.match_indices('/') {
            let dir = &path[..i];
            if dir.rsplit('/').next().unwrap().eq_ignore_ascii_case("mod") {
                roots.insert(dir.into());
            }
        }
    }
    let source = "Структура источника, требуется ручной выбор";
    let mut components = vec![];
    for root in roots {
        let path = if root.is_empty() {
            ".".to_owned()
        } else {
            root
        };
        components.push(component(
            path,
            format!("package-{}", components.len()),
            Role::Package,
            source,
        ));
    }
    for f in &stage.files {
        let path = &f.original_path;
        let kind = match role(path) {
            FileRole::Native => Role::Native,
            FileRole::Proxy => Role::Proxy,
            FileRole::Config if matches!(extension(path).as_str(), "ini" | "toml") => Role::Config,
            _ => continue,
        };
        let mut item = component(
            path.clone(),
            format!("file-{}", components.len()),
            kind,
            source,
        );
        item.required = false;
        components.push(item);
    }
    Discovery {
        method: Method::Heuristic,
        schema_version: 1,
        evidence: source.into(),
        components,
        blockers: vec![],
        savefile_hint: None,
    }
}
