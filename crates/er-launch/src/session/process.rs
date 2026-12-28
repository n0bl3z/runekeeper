//! Поиск процесса игры и его принадлежности установке (раздел 6.2, п. 5).
//! Поддержан Linux: под Proton игра видна в `/proc` с именем `eldenring.exe`. В других системах
//! ответ всегда «неизвестно», поэтому запуск и подмена сейвов там не разрешаются.
use std::{io, path::Path, sync::Arc};

use er_core::{GameInstallation, Result};
use er_storage::{ProcessStamp, Workspace};
use uuid::Uuid;

use crate::saves::{GameProcessChecker, GameProcessState};

/// Переменная с номером сессии у всего, что запустил лаунчер. По ней отличаем свою игру от той же
/// игры, открытой из Steam: папка и prefix у них общие.
pub(crate) const SESSION_ENV: &str = "RUNEKEEPER_SESSION";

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
    /// Из них доказанно запущены этой сессией. Сигналы получают только они.
    pub ours: Vec<ProcessStamp>,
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
            None,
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
    use std::{ffi::OsString, fs, io, os::unix::ffi::OsStringExt};

    use rustix::process::{Pid, PidfdFlags, Signal, pidfd_open, pidfd_send_signal};

    use super::*;

    fn boot_id() -> String {
        fs::read_to_string("/proc/sys/kernel/random/boot_id")
            .unwrap_or_default()
            .trim()
            .to_owned()
    }

    /// Поле `/proc/PID/stat` после имени и состояния. `None`, если процесса нет или он уже
    /// завершился (зомби).
    fn stat_field(pid: u32, index: usize) -> Option<u64> {
        let stat = fs::read_to_string(format!("/proc/{pid}/stat")).ok()?;
        // Имя процесса в скобках само может содержать пробелы и скобки.
        let mut fields = stat.rsplit_once(')')?.1.split_whitespace();
        if matches!(fields.next()?, "Z" | "X") {
            return None;
        }
        fields.nth(index)?.parse().ok()
    }

    /// Время старта в тактах.
    fn start_of(pid: u32) -> Option<u64> {
        stat_field(pid, 18)
    }

    fn parent_of(pid: u32) -> Option<u32> {
        stat_field(pid, 0)?.try_into().ok()
    }

    pub(crate) fn stamp(pid: u32) -> Option<ProcessStamp> {
        Some(ProcessStamp {
            pid,
            start: start_of(pid)?,
            boot_id: boot_id(),
        })
    }

    pub(crate) fn is_alive(stamp: &ProcessStamp) -> bool {
        // Пустой номер загрузки значит, что его не прочитали: совпадение ничего не доказывает.
        start_of(stamp.pid) == Some(stamp.start)
            && !stamp.boot_id.is_empty()
            && boot_id() == stamp.boot_id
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

    fn argv0(pid: u32) -> String {
        let raw = fs::read(format!("/proc/{pid}/cmdline")).unwrap_or_default();
        let first = raw.split(|byte| *byte == 0).next().unwrap_or_default();
        String::from_utf8_lossy(first).into_owned()
    }

    fn is_steam(argv0: &str) -> bool {
        argv0.rsplit('/').next() == Some("steam")
    }

    /// Процесс доказанно запущен этой сессией. Метку наследуют все потомки, в том числе после
    /// отрыва от родителя в Proton, Wine и контейнере Steam. Среда не прочиталась — не доказано.
    fn in_session(pid: u32, session: Uuid) -> bool {
        let marked = |pid| env_of(pid, SESSION_ENV).is_some_and(|v| *v == *session.to_string());
        if !marked(pid) {
            return false;
        }
        // ME3 мог сам запустить Steam. Игру, которую человек потом открыл из него, метка не касается.
        let mut parent = parent_of(pid);
        while let Some(pid) = parent.filter(|pid| *pid > 1) {
            if is_steam(&argv0(pid)) && marked(pid) {
                return false;
            }
            parent = parent_of(pid);
        }
        true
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

    pub(crate) fn scan(
        source: &dyn ProcessSource,
        root: &Path,
        exe: &Path,
        session: Option<Uuid>,
    ) -> Scan {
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
            let ours = session.is_some_and(|id| in_session(pid, id));
            let owner = if ours {
                Owner::Ours
            } else {
                owner(pid, argv0, &real, exe)
            };
            // Процесс мог завершиться, пока читались его файлы.
            let Some(stamp) = stamp(pid) else { continue };
            match owner {
                Owner::Ours => {
                    if ours {
                        result.ours.push(stamp.clone());
                    }
                    result.owned.push(stamp);
                }
                Owner::Other => result.foreign = true,
                Owner::Unknown => result.uncertain = true,
            }
        }
        result
    }

    /// Процессы ME3 этой сессии: сам лаунчер, Proton с ним в аргументах и его программы в Wine.
    pub(crate) fn find_me3(source: &dyn ProcessSource, session: Uuid) -> Vec<ProcessStamp> {
        let is_me3 = |arg: &String| {
            let name = arg.rsplit(['/', '\\']).next().unwrap_or_default();
            name.to_lowercase().starts_with("me3")
        };
        processes(source)
            .unwrap_or_default()
            .into_iter()
            .filter(|(pid, args)| {
                !args.first().is_some_and(|a| is_game_name(a))
                    && args.iter().any(is_me3)
                    && in_session(*pid, session)
            })
            .filter_map(|(pid, _)| stamp(pid))
            .collect()
    }

    pub(crate) fn steam_is_running(source: &dyn ProcessSource) -> bool {
        processes(source).is_ok_and(|all| {
            all.iter()
                .any(|(_, args)| args.first().is_some_and(|a| is_steam(a)))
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

    pub(crate) fn scan(
        source: &dyn ProcessSource,
        _root: &Path,
        _exe: &Path,
        _session: Option<Uuid>,
    ) -> Scan {
        // Опознать процесс здесь нечем: «игра закрыта» только при пустом списке из подменённого
        // источника. `SystemProcesses` вне Linux отдаёт ошибку, то есть «неизвестно».
        Scan {
            uncertain: !source.pids().is_ok_and(|pids| pids.is_empty()),
            ..Scan::default()
        }
    }

    pub(crate) fn find_me3(_source: &dyn ProcessSource, _session: Uuid) -> Vec<ProcessStamp> {
        Vec::new()
    }

    pub(crate) fn steam_is_running(_source: &dyn ProcessSource) -> bool {
        false
    }
}

#[cfg(target_os = "linux")]
pub(crate) use imp::env_of;
pub(crate) use imp::{find_me3, is_alive, scan, signal, stamp, steam_is_running};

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

    /// ME3 сам запустил Steam, и тот унаследовал метку. Игра, открытая из такого Steam, не наша.
    #[cfg(target_os = "linux")]
    #[test]
    fn game_under_a_marked_steam_is_not_ours() {
        use super::*;
        use std::{os::unix::process::CommandExt, process::Command};
        let id = Uuid::new_v4();
        for (parent, expected) in [("/opt/steam", false), ("/opt/me3", true)] {
            let mut tree = Command::new("/bin/bash")
                .arg0(parent)
                .args(["-c", "(exec -a eldenring.exe sleep 30) & wait"])
                .env(SESSION_ENV, id.to_string())
                .spawn()
                .unwrap();
            std::thread::sleep(std::time::Duration::from_millis(200));
            let children = format!("/proc/{0}/task/{0}/children", tree.id());
            let children = std::fs::read_to_string(children).unwrap();
            let child: u32 = children.trim().parse().unwrap();
            #[derive(Debug)]
            struct One(u32);
            impl ProcessSource for One {
                fn pids(&self) -> io::Result<Vec<u32>> {
                    Ok(vec![self.0])
                }
            }
            let root = Path::new("/нет");
            let found = scan(&One(child), root, root, Some(id));
            let ours = stamp(child).unwrap();
            assert!(signal(&ours, true));
            tree.wait().unwrap();
            assert_eq!(!found.ours.is_empty(), expected, "{parent}");
        }
    }
}
