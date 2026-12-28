//! Среда дочерних процессов. AppRun и apprun-hooks настраивают переменные под файлы внутри
//! AppImage; Proton, Wine, ME3 и Steam должны получить среду человека, а не нашу.

use std::{ffi::OsStr, process::Command};

/// Все внешние программы запускаются только через эту функцию.
pub fn host_command(program: impl AsRef<OsStr>) -> Command {
    #[cfg(not(unix))]
    return Command::new(program);
    #[cfg(unix)]
    {
        let mut command = Command::new(program);
        for (key, value) in appimage::changes() {
            match value {
                Some(value) => command.env(key, value),
                None => command.env_remove(key),
            };
        }
        command
    }
}

/// Файл AppImage, из которого запущены мы сами. Внутри образа программа лежит во временной папке.
pub fn own_appimage() -> Option<std::path::PathBuf> {
    #[cfg(unix)]
    appimage::own()?;
    std::env::var_os("APPIMAGE").map(Into::into)
}

#[cfg(unix)]
mod appimage {
    use std::{
        collections::HashMap,
        ffi::{OsStr, OsString},
        os::unix::ffi::{OsStrExt, OsStringExt},
        path::{Path, PathBuf},
    };

    /// Ставятся средой выполнения AppImage, AppRun и хуком GTK, но путей внутри образа не несут.
    const MARKERS: [&str; 5] = [
        "APPDIR",
        "APPIMAGE",
        "ARGV0",
        "OWD",
        "PYTHONDONTWRITEBYTECODE",
    ];

    /// Папка образа, внутри которого лежим мы сами. APPDIR чужого AppImage (например, редактора,
    /// из терминала которого нас запустили) не в счёт. Второй путь — без символьных ссылок.
    fn own_dir(appdir: PathBuf, exe: &Path) -> Option<[PathBuf; 2]> {
        let real = appdir.canonicalize().ok()?;
        exe.starts_with(&real).then_some([appdir, real])
    }

    pub fn own() -> Option<[PathBuf; 2]> {
        own_dir(
            std::env::var_os("APPDIR")?.into(),
            &std::env::current_exe().ok()?,
        )
    }

    pub fn changes() -> Vec<(OsString, Option<OsString>)> {
        own().map_or_else(Vec::new, |dirs| clean(std::env::vars_os().collect(), &dirs))
    }

    /// `None` — убрать переменную.
    fn clean(
        vars: HashMap<OsString, OsString>,
        appdirs: &[PathBuf],
    ) -> Vec<(OsString, Option<OsString>)> {
        let get = |name: &str| vars.get(OsStr::new(name));
        let mut changes = Vec::new();
        for (key, value) in &vars {
            let name = key.to_string_lossy();
            let parts: Vec<&[u8]> = value.as_bytes().split(|&b| b == b':').collect();
            let ours = |part: &[u8]| {
                let part = Path::new(OsStr::from_bytes(part));
                appdirs.iter().any(|dir| part.starts_with(dir))
            };
            // Хук GTK дописывает «образ/usr/share:/usr/share», AppRun — свой путь с «/» на конце.
            let hooked = parts
                .windows(2)
                .any(|pair| ours(pair[0]) && !pair[0].ends_with(b"/") && pair[1] == b"/usr/share");
            let marker = MARKERS.contains(&name.as_ref())
                // Хук GTK перезаписывает тему; APPIMAGE_GTK_THEME есть в среде, только если её
                // задал сам человек.
                || name == "GTK_THEME"
                    && match get("APPIMAGE_GTK_THEME") {
                        Some(own) => own == value,
                        None => value == "Adwaita:light" || value == "Adwaita:dark",
                    };
            if !marker && !parts.iter().any(|p| ours(p)) {
                continue;
            }
            let saved = ["", "APPRUN_ORIGINAL_", "APPIMAGE_ORIGINAL_"]
                .iter()
                .find_map(|prefix| {
                    let suffix = if prefix.is_empty() { "_ORIG" } else { "" };
                    vars.get(OsStr::new(&format!("{prefix}{name}{suffix}")))
                });
            let restored = match saved {
                Some(saved) => saved.clone(),
                None if marker => OsString::new(),
                None => {
                    // shortcut: значение, которое AppRun перезаписал, а не дополнил (GTK_PATH,
                    // GSETTINGS_SCHEMA_DIR и т. п.), взять неоткуда — переменная убирается.
                    let mut kept: Vec<&[u8]> = parts
                        .into_iter()
                        .filter(|p| !p.is_empty() && !ours(p))
                        .collect();
                    if name == "XDG_DATA_DIRS"
                        && hooked
                        && let Some(at) = kept.iter().position(|p| *p == b"/usr/share")
                    {
                        kept.remove(at);
                    }
                    OsString::from_vec(kept.join(&b':'))
                }
            };
            changes.push((key.clone(), (!restored.is_empty()).then_some(restored)));
        }
        changes
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        #[test]
        fn appimage_values_leave_and_own_values_stay() {
            let vars = [
                ("APPDIR", "/tmp/.mount_R"),
                ("PYTHONHOME", "/tmp/.mount_R/usr/"),
                ("PATH", "/tmp/.mount_R/usr/bin/:/tmp/.mount_R/bin/:/usr/bin"),
                ("LD_LIBRARY_PATH", "/tmp/.mount_R/usr/lib/:/opt/own/lib"),
                (
                    "XDG_DATA_DIRS",
                    "/tmp/.mount_R/usr/share/:/tmp/.mount_R/usr/share:/usr/share:/usr/local/share:/usr/share",
                ),
                ("PERLLIB", "/tmp/.mount_R/usr/share/perl5/:"),
                ("GTK_THEME", "Adwaita:dark"),
                ("GTK_PATH", "/tmp/.mount_R//usr/lib/gtk-3.0"),
                ("GIO_MODULE_DIR", "/tmp/.mount_R//usr/lib/gio/modules"),
                ("GIO_MODULE_DIR_ORIG", "/own/gio"),
                ("HOME", "/home/x"),
                ("OTHER", "/tmp/.mount_Rother/usr:"),
            ]
            .map(|(k, v)| (k.into(), v.into()));
            let mut env: HashMap<OsString, OsString> = vars.into();
            for (key, value) in clean(env.clone(), &["/tmp/.mount_R".into()]) {
                match value {
                    Some(value) => env.insert(key, value),
                    None => env.remove(&key),
                };
            }
            let expected = [
                ("PATH", "/usr/bin"),
                ("LD_LIBRARY_PATH", "/opt/own/lib"),
                ("XDG_DATA_DIRS", "/usr/local/share:/usr/share"),
                ("GIO_MODULE_DIR", "/own/gio"),
                ("GIO_MODULE_DIR_ORIG", "/own/gio"),
                ("HOME", "/home/x"),
                ("OTHER", "/tmp/.mount_Rother/usr:"),
            ]
            .map(|(k, v)| (k.into(), v.into()));
            assert_eq!(env, expected.into());
        }

        /// Без хука GTK первый `/usr/share` поставил сам человек.
        #[test]
        fn own_first_data_dir_stays_without_the_gtk_hook() {
            let value = "/tmp/.mount_R/usr/share/:/usr/share:/opt/share";
            let vars = HashMap::from([("XDG_DATA_DIRS".into(), value.into())]);
            let left = Some("/usr/share:/opt/share".into());
            assert_eq!(
                clean(vars, &["/tmp/.mount_R".into()]),
                [("XDG_DATA_DIRS".into(), left)]
            );
        }

        #[test]
        fn linked_image_is_ours_and_a_foreign_one_is_not() {
            let root = std::env::temp_dir().join(format!("rk-appdir-{}", std::process::id()));
            let (real, link) = (root.join("real"), root.join("link"));
            std::fs::create_dir_all(&real).unwrap();
            std::os::unix::fs::symlink(&real, &link).unwrap();
            let real = real.canonicalize().unwrap();
            let ours = own_dir(link.clone(), &real.join("usr/bin/runekeeper"));
            let foreign = own_dir(link.clone(), Path::new("/usr/bin/runekeeper"));
            std::fs::remove_dir_all(&root).unwrap();
            assert_eq!(foreign, None);
            // Переменная с путём без ссылок тоже очищается.
            let vars = HashMap::from([("GTK_PATH".into(), real.join("usr/lib").into())]);
            assert_eq!(clean(vars, &ours.unwrap()), [("GTK_PATH".into(), None)]);
        }
    }
}
