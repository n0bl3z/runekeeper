//! Папка, где лежит сразу много модов: какие файлы к какой DLL относятся.
//! Связь по имени — догадка, поэтому последнее слово за человеком.
use std::collections::{BTreeMap, BTreeSet};

use er_core::{Error, FileRole, Result};
use serde::Serialize;

use crate::{
    archive::ArchiveEntry,
    layout::{
        FileHint, LayoutChoice, content_root, extension, file_name, optional_kind, parent,
        relative, role, within,
    },
};

/// shortcut: список целиком уходит в окно, для больших папок остаётся «одним модом».
const MAX_ENTRIES: usize = 5000;

#[derive(Debug, Serialize)]
pub struct Split {
    pub mods: Vec<SuggestedMod>,
    /// Файлы без понятного хозяина.
    pub loose: Vec<FileHint>,
}

#[derive(Debug, Serialize)]
pub struct SuggestedMod {
    pub name: String,
    /// Другой загрузчик модов: по умолчанию выключен.
    pub loader: bool,
    pub files: Vec<FileHint>,
}

/// DLL, вокруг которой собирается мод.
struct Seed<'a> {
    path: &'a str,
    dir: &'a str,
    stem: String,
}

struct Seeds<'a>(Vec<Seed<'a>>);

impl<'a> Seeds<'a> {
    fn find(paths: impl Iterator<Item = &'a str>) -> Self {
        let kept = |p: &&str| matches!(optional_kind(p), None | Some("loader"));
        let mut dlls: Vec<_> = paths
            .filter(|p| extension(p) == "dll")
            .filter(kept)
            .collect();
        dlls.sort_by_key(|p| (p.matches('/').count(), *p));
        let mut seeds = Self(Vec::new());
        for path in dlls {
            let dir = parent(path);
            let helper = seeds.by_folder(path).is_some() || seeds.alone_above(path, true).is_some();
            if !helper && content_root(path).is_none() {
                let stem = file_name(path).to_lowercase();
                let stem = stem.trim_end_matches(".dll").to_owned();
                seeds.0.push(Seed { path, dir, stem });
            }
        }
        seeds
    }

    /// Файл лежит в папке, названной как DLL рядом с ней.
    fn by_folder(&self, path: &str) -> Option<usize> {
        self.0.iter().position(|seed| {
            let folder = relative(path, seed.dir).and_then(|rel| rel.split_once('/'));
            folder.is_some_and(|(folder, _)| folder.to_lowercase() == seed.stem)
        })
    }

    /// DLL ближайшей папки, внутри которой лежит файл.
    fn nearest(&self, path: &str, strictly_above: bool) -> Vec<usize> {
        let dir = parent(path);
        let above = |s: &Seed| within(dir, s.dir) && !(strictly_above && dir == s.dir);
        let near = self.0.iter().filter(|s| above(s)).map(|s| s.dir.len());
        let Some(near) = near.max() else {
            return vec![];
        };
        let seeds = self.0.iter().enumerate();
        let same = seeds.filter(|(_, s)| above(s) && s.dir.len() == near);
        same.map(|(i, _)| i).collect()
    }

    /// Единственная DLL своей папки владеет всем, что лежит внутри. Корень — общая папка.
    fn alone_above(&self, path: &str, strictly: bool) -> Option<usize> {
        match self.nearest(path, strictly)[..] {
            [one] if !self.0[one].dir.is_empty() => Some(one),
            _ => None,
        }
    }

    fn by_name(&self, path: &str) -> Option<usize> {
        let near = self.nearest(path, false);
        let rel = relative(path, self.0[*near.first()?].dir)?;
        rel.split('/').find_map(|part| {
            let score = |i: &usize| likeness(&part.to_lowercase(), &self.0[*i].stem);
            let best = near.iter().map(score).max().filter(|s| s.0 > 0)?;
            let mut found = near.iter().filter(|i| score(i) == best);
            let first = found.next().copied();
            // Две одинаково похожие DLL: угадывать не будем.
            first.filter(|_| found.next().is_none())
        })
    }

    /// Корень данных игры. Папка вроде `menu` внутри папки DLL — ресурсы самой DLL.
    fn game_root<'p>(&self, path: &'p str) -> Option<&'p str> {
        content_root(path).filter(|_| self.by_folder(path).is_none())
    }
}

/// Насколько имя файла или папки похоже на имя DLL: (уверенность, длина совпадения).
fn likeness(name: &str, dll: &str) -> (u8, usize) {
    let words = |text: &str| -> BTreeSet<String> {
        let parts = text.split(|c: char| !c.is_alphanumeric());
        parts.filter(|w| !w.is_empty()).map(Into::into).collect()
    };
    if let Some(rest) = name.strip_prefix(dll)
        && !rest.starts_with(char::is_alphanumeric)
    {
        return (3, dll.len());
    }
    let ours = words(name.rsplit_once('.').map_or(name, |(stem, _)| stem));
    let theirs = words(dll);
    let shared: Vec<_> = ours.intersection(&theirs).collect();
    let length = shared.iter().map(|w| w.len()).sum();
    // Короткие слова вроде `er` и числа есть у многих модов.
    let telling = |w: &&&String| w.chars().count() >= 4 && !w.chars().all(|c| c.is_numeric());
    if !shared.iter().any(|w| telling(&w)) {
        (0, 0)
    } else if shared.len() == ours.len().min(theirs.len()) {
        (2, length)
    } else {
        (1, length)
    }
}

/// `None` — независимых DLL меньше двух, делить нечего.
pub(crate) fn suggest(files: &[ArchiveEntry], folder: &str) -> Option<Split> {
    if files.len() > MAX_ENTRIES {
        return None;
    }
    let paths = || files.iter().map(|f| f.path.as_str());
    let seeds = Seeds::find(paths());
    let loader = |seed: &Seed| optional_kind(seed.path) == Some("loader");
    // Одно имя в разных папках — варианты одного мода, а не разные моды.
    let own = seeds.0.iter().filter(|s| !loader(s));
    if own.map(|s| &s.stem).collect::<BTreeSet<_>>().len() < 2 {
        return None;
    }

    let mut mods: Vec<_> = seeds
        .0
        .iter()
        .map(|seed| SuggestedMod {
            name: file_name(seed.path)[..file_name(seed.path).len() - ".dll".len()].into(),
            loader: loader(seed),
            files: vec![],
        })
        .collect();
    let hint = |path: &str| match seeds.game_root(path) {
        Some(_) if extension(path) != "dll" => FileHint::new(path, FileRole::Package),
        _ => FileHint::new(path, role(path)),
    };
    let mut packages = BTreeMap::<&str, Vec<FileHint>>::new();
    let mut rest = Vec::new();
    for path in paths() {
        let itself = seeds.0.iter().position(|s| s.path == path);
        let owner = itself
            .or_else(|| seeds.by_folder(path))
            .or_else(|| seeds.alone_above(path, false));
        if let Some(i) = owner {
            mods[i].files.push(hint(path));
        } else if let Some(root) = seeds.game_root(path) {
            packages.entry(root).or_default().push(hint(path));
        } else if let Some(i) = seeds.by_name(path) {
            mods[i].files.push(hint(path));
        } else {
            rest.push(path);
        }
    }
    let mut loose = Vec::new();
    for path in rest {
        let near = packages.keys().filter(|root| !root.is_empty());
        let near = near.filter(|root| within(parent(path), root));
        match near.max_by_key(|root| root.len()).copied() {
            Some(root) => packages.entry(root).or_default().push(hint(path)),
            None => loose.push(hint(path)),
        }
    }
    mods.extend(packages.into_iter().map(|(root, files)| {
        SuggestedMod {
            name: if root.is_empty() {
                folder
            } else {
                file_name(root)
            }
            .into(),
            loader: false,
            files,
        }
    }));
    mods.sort_by_key(|m| m.loader);
    Some(Split { mods, loose })
}

/// Папки для набора файлов, который собрал человек.
pub(crate) fn choice(files: BTreeSet<String>) -> Result<LayoutChoice> {
    let seeds = Seeds::find(files.iter().map(String::as_str));
    let mut roots = files.iter().filter_map(|p| seeds.game_root(p));
    let package = roots.next();
    if let Some(other) = roots.find(|root| Some(*root) != package) {
        return Err(Error::new(
            "LAYOUT_TWO_PACKAGES",
            "В одном моде оказались два набора файлов игры",
            other,
            "Разделите их на два мода",
        ));
    }
    let others = || files.iter().filter(|p| seeds.game_root(p).is_none());
    let outside = |p: &String| package.is_none_or(|root| !within(parent(p), root));
    let native = others()
        .any(|p| extension(p) == "dll" || outside(p))
        .then(|| {
            let mut root = others().next().map_or("", |p| parent(p));
            while !others().all(|p| within(parent(p), root)) {
                root = parent(root);
            }
            root.to_owned()
        });
    Ok(LayoutChoice {
        package_root: package.map(Into::into),
        native_root: native,
        service_files: None,
        only_files: Some(files),
    })
}
