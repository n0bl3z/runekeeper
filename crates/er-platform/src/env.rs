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

    pub fn changes() -> Vec<(OsString, Option<OsString>)> {
        let Some(appdir) = std::env::var_os("APPDIR").map(PathBuf::from) else {
            return Vec::new();
        };
        // APPDIR чужого AppImage (например, редактора, из терминала которого нас запустили)
        // не повод трогать среду: мы сами должны лежать внутри него.
        let inside = std::env::current_exe()
            .ok()
            .zip(appdir.canonicalize().ok())
            .is_some_and(|(exe, dir)| exe.starts_with(dir));
        if !inside {
            return Vec::new();
        }
        clean(std::env::vars_os().collect(), &appdir)
    }

    /// `None` — убрать переменную.
    fn clean(
        vars: HashMap<OsString, OsString>,
        appdir: &Path,
    ) -> Vec<(OsString, Option<OsString>)> {
        let get = |name: &str| vars.get(OsStr::new(name));
        let mut changes = Vec::new();
        for (key, value) in &vars {
            let name = key.to_string_lossy();
            let parts: Vec<&[u8]> = value.as_bytes().split(|&b| b == b':').collect();
            let ours = |part: &[u8]| Path::new(OsStr::from_bytes(part)).starts_with(appdir);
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
                    // Хук GTK дописывает /usr/share перед значением человека.
                    if name == "XDG_DATA_DIRS"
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
            for (key, value) in clean(env.clone(), Path::new("/tmp/.mount_R")) {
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
    }
}
