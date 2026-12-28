//! Поиск процесса игры и его принадлежности установке (раздел 6.2, п. 5).
//! Поддержан Linux: под Proton игра видна в `/proc` с именем `eldenring.exe`. В других системах
//! ответ всегда «неизвестно», поэтому запуск и подмена сейвов там не разрешаются.
use std::{io, path::Path, sync::Arc};

use er_core::{GameInstallation, Result};
use er_storage::{ProcessStamp, Workspace};

use crate::saves::{GameProcessChecker, GameProcessState};

/// Источник списка PID, среди которых ищутся игра, ME3 и Steam.
/// По умолчанию на Linux читает `/proc`; подмена нужна для изоляции тестов от чужих процессов.
pub trait ProcessSource: Send + Sync + std::fmt::Debug {
    fn pids(&self) -> io::Result<Vec<u32>>;
}

/// Системный список процессов машины (поведение по умолчанию).
#[derive(Clone, Copy, Debug, Default)]
pub struct SystemProcesses;

impl ProcessSource for SystemProcesses {
    fn pids(&self) -> io::Result<Vec<u32>> {
        #[cfg(target_os = "linux")]
        {
            Ok(std::fs::read_dir("/proc")?
                .flatten()
                .filter_map(|entry| entry.file_name().to_str()?.parse().ok())
                .collect())
        }
        #[cfg(not(target_os = "linux"))]
        {
            Err(io::Error::new(
                io::ErrorKind::Unsupported,
                "process listing is only supported on Linux",
            ))
        }
    }
}

/// Что известно о процессах с именем игры.
#[derive(Clone, Debug, Default)]
pub(crate) struct Scan {
    /// Точно эта установка.
    pub owned: Vec<ProcessStamp>,
    /// Игра запущена, но из другой папки.
    pub foreign: bool,
    /// Имя совпало, а принадлежность прочитать не удалось, или список процессов недоступен.
    pub uncertain: bool,
}

/// Проверка без учёта сессий лаунчера: только процессы.
#[derive(Clone, Debug)]
pub(crate) struct ProcessChecker {
    pub(crate) processes: Arc<dyn ProcessSource>,
}

impl GameProcessChecker for ProcessChecker {
    fn check_game_process(&self, installation: &GameInstallation) -> Result<GameProcessState> {
        let scan = scan(
            self.processes.as_ref(),
            &installation.game_root,
            &installation.exe_path,
        );
        Ok(if !scan.owned.is_empty() {
            GameProcessState::Running
        } else if scan.uncertain || scan.foreign {
            // Другая копия игры может писать в ту же папку сохранений.
            GameProcessState::Unknown
        } else {
            GameProcessState::NotRunning
        })
    }
}

/// Проверка для `SaveManager` вне сессии: игра считается работающей и тогда, когда лаунчер её
/// ещё только запускает и процесса пока нет.
#[derive(Clone, Debug)]
pub struct GameGuard {
    pub(crate) workspace: Workspace,
    pub(crate) processes: Arc<dyn ProcessSource>,
}

impl GameProcessChecker for GameGuard {
    fn check_game_process(&self, installation: &GameInstallation) -> Result<GameProcessState> {
        if super::session_is_locked(&self.workspace, installation.id)? {
            return Ok(GameProcessState::Running);
        }
        ProcessChecker {
            processes: self.processes.clone(),
        }
        .check_game_process(installation)
    }
}

/// Имя файла из `argv[0]`: Wine показывает там путь Windows, иногда вместе с аргументами.
#[cfg(any(target_os = "linux", test))]
fn is_game_name(argv0: &str) -> bool {
    argv0
        .rsplit(['/', '\\'])
        .next()
        .is_some_and(|name| name.to_lowercase().starts_with("eldenring.exe"))
}

#[cfg(target_os = "linux")]
mod imp {
    use std::{ffi::OsString, fs, io, os::unix::ffi::OsStringExt, path::PathBuf};

    use rustix::process::{Pid, PidfdFlags, Signal, pidfd_open, pidfd_send_signal};

    use super::*;

    fn boot_id() -> String {
        fs::read_to_string("/proc/sys/kernel/random/boot_id")
            .unwrap_or_default()
            .trim()
            .to_owned()
    }

    /// Время старта в тактах. `None`, если процесса нет или он уже завершился (зомби).
    fn start_of(pid: u32) -> Option<u64> {
        let stat = fs::read_to_string(format!("/proc/{pid}/stat")).ok()?;
        // Имя процесса в скобках само может содержать пробелы и скобки.
        let mut fields = stat.rsplit_once(')')?.1.split_whitespace();
        if matches!(fields.next()?, "Z" | "X") {
            return None;
        }
        fields.nth(18)?.parse().ok()
    }

    pub(crate) fn stamp(pid: u32) -> Option<ProcessStamp> {
        Some(ProcessStamp {
            pid,
            start: start_of(pid)?,
            boot_id: boot_id(),
        })
    }

    pub(crate) fn is_alive(stamp: &ProcessStamp) -> bool {
        start_of(stamp.pid) == Some(stamp.start) && boot_id() == stamp.boot_id
    }

    /// Сигнал только этому процессу. `false`, если его уже нет или послать не удалось.
    pub(crate) fn signal(stamp: &ProcessStamp, force: bool) -> bool {
        let signal = if force { Signal::KILL } else { Signal::TERM };
        // pidfd держит процесс, а не номер: между сверкой и сигналом номер не достанется другому.
        i32::try_from(stamp.pid)
            .ok()
            .and_then(Pid::from_raw)
            .and_then(|pid| pidfd_open(pid, PidfdFlags::empty()).ok())
            .is_some_and(|fd| is_alive(stamp) && pidfd_send_signal(&fd, signal).is_ok())
    }

    pub(crate) fn env_of(pid: u32, name: &str) -> Option<OsString> {
        let raw = fs::read(format!("/proc/{pid}/environ")).ok()?;
        raw.split(|byte| *byte == 0)
            .find_map(|line| line.strip_prefix(name.as_bytes())?.strip_prefix(b"="))
            .map(|value| OsString::from_vec(value.to_vec()))
    }

    /// Работает ли процесс в этом prefix. `None`, если по его среде не понять.
    pub(crate) fn in_prefix(pid: u32, prefix: &Path) -> Option<bool> {
        let real = |path: PathBuf| fs::canonicalize(&path).unwrap_or(path);
        let theirs = env_of(pid, "WINEPREFIX")
            .map(PathBuf::from)
            .or_else(|| Some(PathBuf::from(env_of(pid, "STEAM_COMPAT_DATA_PATH")?).join("pfx")))?;
        Some(real(theirs) == real(prefix.to_path_buf()))
    }

    fn processes(source: &dyn ProcessSource) -> io::Result<Vec<(u32, Vec<String>)>> {
        Ok(source
            .pids()?
            .into_iter()
            .filter_map(|pid: u32| {
                let raw = fs::read(format!("/proc/{pid}/cmdline")).ok()?;
                let args = raw
                    .split(|byte| *byte == 0)
                    .map(|arg| String::from_utf8_lossy(arg).into_owned())
                    .collect();
                Some((pid, args))
            })
            .collect())
    }

    enum Owner {
        Ours,
        Other,
        Unknown,
    }

    fn owner(pid: u32, argv0: &str, root: &Path, exe: &Path) -> Owner {
        let dir = format!("/proc/{pid}");
        let mut readable = false;
        let mut other = false;
        let mut paths = Vec::new();
        if let Ok(cwd) = fs::read_link(format!("{dir}/cwd")) {
            paths.push(cwd);
        }
        if let Ok(files) = fs::read_dir(format!("{dir}/fd")) {
            readable = true;
            paths.extend(files.flatten().filter_map(|f| fs::read_link(f.path()).ok()));
        }
        if let Ok(maps) = fs::read(format!("{dir}/maps")) {
            for line in String::from_utf8_lossy(&maps).lines() {
                if let Some(at) = line.find('/') {
                    paths.push(line[at..].into());
                }
            }
        }
        // Диск Z: в Wine — корень Linux. Остальные буквы зависят от prefix и ничего не доказывают.
        if let Some(path) = argv0
            .strip_prefix("Z:")
            .or_else(|| argv0.strip_prefix("z:"))
        {
            paths.push(path.replace('\\', "/").into());
        }
        for path in &paths {
            if path.starts_with(root) || path == exe {
                return Owner::Ours;
            }
            other |= path
                .file_name()
                .is_some_and(|name| name.eq_ignore_ascii_case("eldenring.exe"));
        }
        if other && readable {
            Owner::Other
        } else {
            Owner::Unknown
        }
    }

    pub(crate) fn scan(source: &dyn ProcessSource, root: &Path, exe: &Path) -> Scan {
        let mut result = Scan::default();
        let Ok(processes) = processes(source) else {
            result.uncertain = true;
            return result;
        };
        let real = fs::canonicalize(root).unwrap_or_else(|_| root.to_path_buf());
        for (pid, args) in processes {
            let argv0 = args.first().map_or("", String::as_str);
            let named = is_game_name(argv0)
                || fs::read_to_string(format!("/proc/{pid}/comm"))
                    .is_ok_and(|name| is_game_name(name.trim()));
            if !named {
                continue;
            }
            let owner = owner(pid, argv0, &real, exe);
            // Процесс мог завершиться, пока читались его файлы.
            let Some(stamp) = stamp(pid) else { continue };
            match owner {
                Owner::Ours => result.owned.push(stamp),
                Owner::Other => result.foreign = true,
                Owner::Unknown => result.uncertain = true,
            }
        }
        result
    }

    /// Процессы ME3, запущенные с этим профилем. Нужны, если PID не успел попасть в журнал, и при
    /// закрытии игры. С `engine` (папка ME3 и prefix) ищутся и его программы внутри Wine: профиля
    /// в их аргументах нет, поэтому prefix должен совпасть точно.
    pub(crate) fn find_launchers(
        source: &dyn ProcessSource,
        profile_path: &Path,
        engine: Option<(&Path, &Path)>,
    ) -> Vec<ProcessStamp> {
        let linux = |arg: &str| PathBuf::from(arg.trim_start_matches("Z:").replace('\\', "/"));
        let ours = |pid: u32, args: &[String]| {
            let paths: Vec<PathBuf> = args.iter().map(|a| linux(a)).collect();
            let with_profile = args.iter().any(|a| a == "launch")
                && args
                    .iter()
                    .zip(&paths)
                    .any(|(raw, path)| Path::new(raw) == profile_path || path == profile_path);
            with_profile
                || engine.is_some_and(|(dir, prefix)| {
                    paths.iter().any(|path| {
                        path.starts_with(dir)
                            && path
                                .file_name()
                                .is_some_and(|name| name.to_string_lossy().starts_with("me3"))
                    }) && in_prefix(pid, prefix) == Some(true)
                })
        };
        processes(source)
            .unwrap_or_default()
            .into_iter()
            .filter(|(pid, args)| ours(*pid, args))
            .filter_map(|(pid, _)| stamp(pid))
            .collect()
    }

    pub(crate) fn steam_is_running(source: &dyn ProcessSource) -> bool {
        processes(source).is_ok_and(|all| {
            all.iter().any(|(_, args)| {
                args.first()
                    .is_some_and(|a| a.rsplit('/').next() == Some("steam"))
            })
        })
    }
}

#[cfg(not(target_os = "linux"))]
mod imp {
    use super::*;

    pub(crate) fn stamp(_pid: u32) -> Option<ProcessStamp> {
        None
    }

    pub(crate) fn is_alive(_stamp: &ProcessStamp) -> bool {
        false
    }

    pub(crate) fn signal(_stamp: &ProcessStamp, _force: bool) -> bool {
        false
    }

    pub(crate) fn in_prefix(_pid: u32, _prefix: &Path) -> Option<bool> {
        None
    }

    pub(crate) fn scan(source: &dyn ProcessSource, _root: &Path, _exe: &Path) -> Scan {
        // Опознать процесс здесь нечем: «игра закрыта» только при пустом списке из подменённого
        // источника. `SystemProcesses` вне Linux отдаёт ошибку, то есть «неизвестно».
        Scan {
            uncertain: !source.pids().is_ok_and(|pids| pids.is_empty()),
            ..Scan::default()
        }
    }

    pub(crate) fn find_launchers(
        _source: &dyn ProcessSource,
        _profile_path: &Path,
        _engine: Option<(&Path, &Path)>,
    ) -> Vec<ProcessStamp> {
        Vec::new()
    }

    pub(crate) fn steam_is_running(_source: &dyn ProcessSource) -> bool {
        false
    }
}

#[cfg(target_os = "linux")]
pub(crate) use imp::env_of;
pub(crate) use imp::{find_launchers, in_prefix, is_alive, scan, signal, stamp, steam_is_running};

#[cfg(test)]
mod tests {
    use super::is_game_name;

    #[test]
    fn launcher_is_not_the_game() {
        for name in [
            r"Z:\mnt\Игры\Game\eldenring.exe",
            "/games/eldenring.exe",
            r"S:\common\ELDEN RING\Game\EldenRing.exe -arg",
            "eldenring.exe",
        ] {
            assert!(is_game_name(name), "{name}");
        }
        for name in [
            r"Z:\tools\me3-launcher.exe",
            "/tools/bin/me3",
            "start_protected_game.exe",
            "",
        ] {
            assert!(!is_game_name(name), "{name}");
        }
    }
}
