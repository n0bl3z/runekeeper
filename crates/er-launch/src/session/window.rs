//! Есть ли у процесса игры окно. Wine рисует через X11, на Wayland — через Xwayland, и сам
//! записывает PID в `_NET_WM_PID`. Свёрнутое окно и окно на другом рабочем столе остаются на
//! сервере X, исчезает только уничтоженное, поэтому композитор спрашивать не нужно.
//! Игра без окон X11 (драйвер Wayland, виртуальный рабочий стол Wine) признака не даёт.
use std::time::Duration;
#[cfg(target_os = "linux")]
use std::time::Instant;

/// Что известно об окнах процесса.
#[cfg(target_os = "linux")]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
enum Track {
    /// Видимого окна ещё не было, или связь с X прервалась.
    #[default]
    Unknown,
    Open,
    Gone(Instant),
}

#[cfg(target_os = "linux")]
impl Track {
    /// `windows` — видно ли каждое из окон процесса. `None`, если узнать не удалось.
    fn next(self, windows: Option<&[bool]>, now: Instant) -> Self {
        match (self, windows) {
            (_, None) => Self::Unknown,
            (_, Some(all)) if all.contains(&true) => Self::Open,
            (Self::Unknown, _) => Self::Unknown,
            (Self::Open, Some([])) => Self::Gone(now),
            (Self::Gone(since), Some([])) => Self::Gone(since),
            // Осталось скрытое окно: игра ещё не закрыла его сама.
            (_, Some(_)) => Self::Open,
        }
    }
}

#[cfg(target_os = "linux")]
mod imp {
    use std::{
        ffi::OsString,
        sync::{Arc, Mutex, PoisonError, Weak},
    };

    use er_storage::ProcessStamp;
    use x11rb::{
        connection::Connection,
        errors::{ConnectionError, ReplyError},
        protocol::xproto::{AtomEnum, ConnectionExt, MapState, Window, WindowClass},
        rust_connection::RustConnection,
    };

    use super::*;
    use crate::session::process::{env_of, is_alive};

    const PERIOD: Duration = Duration::from_secs(1);
    /// Старше этого ответ не годится: сервер X завис или поток закончился.
    const FRESH: Duration = Duration::from_secs(5);
    /// Меньшие окна — заставки и служебные.
    const MIN_SIZE: (u16, u16) = (320, 200);

    type Shared = Mutex<(Track, Instant)>;

    /// Опрос идёт в своём потоке: зависший сервер X не должен остановить сессию.
    #[derive(Debug)]
    pub(crate) struct WindowWatch(Arc<Shared>);

    impl WindowWatch {
        pub(crate) fn start(game: ProcessStamp) -> Self {
            let shared = Arc::new(Mutex::new((Track::Unknown, Instant::now())));
            let weak = Arc::downgrade(&shared);
            std::thread::spawn(move || watch(&weak, &game));
            Self(shared)
        }

        /// Сколько у живой игры нет ни одного окна после того, как оно было.
        pub(crate) fn gone_for(&self) -> Option<Duration> {
            let (track, checked) = *self.0.lock().unwrap_or_else(PoisonError::into_inner);
            match track {
                Track::Gone(since) if checked.elapsed() < FRESH => Some(since.elapsed()),
                _ => None,
            }
        }
    }

    fn watch(shared: &Weak<Shared>, game: &ProcessStamp) {
        // Контейнер Steam может дать игре свой номер дисплея, поэтому пробуем и наш.
        let mut displays: Vec<OsString> = env_of(game.pid, "DISPLAY").into_iter().collect();
        displays.extend(std::env::var_os("DISPLAY").filter(|own| !displays.contains(own)));
        let mut screens: Vec<Option<Screen>> = displays.iter().map(|_| None).collect();
        let mut track = Track::Unknown;
        while let Some(shared) = shared.upgrade()
            && is_alive(game)
        {
            // Дисплей игры (gamescope, контейнер) может подняться позже нашего.
            for (screen, name) in screens.iter_mut().zip(&displays) {
                if screen.is_none() {
                    *screen = name.to_str().and_then(Screen::connect);
                }
            }
            let live = screens.iter().flatten();
            let found: Option<Vec<Vec<bool>>> = live.map(|s| s.windows(game.pid).ok()).collect();
            if found.is_none() {
                screens.fill_with(|| None);
            }
            let found = found.filter(|_| screens.iter().any(Option::is_some));
            let now = Instant::now();
            track = track.next(found.map(|all| all.concat()).as_deref(), now);
            *shared.lock().unwrap_or_else(PoisonError::into_inner) = (track, now);
            drop(shared);
            std::thread::sleep(PERIOD);
        }
    }

    struct Screen {
        x: RustConnection,
        pid: u32,
    }

    /// Окно могло закрыться во время обхода, это не ошибка связи.
    fn known<T>(reply: Result<T, ReplyError>) -> Result<Option<T>, ConnectionError> {
        match reply {
            Ok(value) => Ok(Some(value)),
            Err(ReplyError::X11Error(_)) => Ok(None),
            Err(ReplyError::ConnectionError(e)) => Err(e),
        }
    }

    impl Screen {
        fn connect(display: &str) -> Option<Self> {
            let (x, _) = RustConnection::connect(Some(display)).ok()?;
            let pid = x.intern_atom(false, b"_NET_WM_PID").ok()?.reply().ok()?;
            Some(Self { x, pid: pid.atom })
        }

        /// Видно ли каждое окно процесса. Обходится всё дерево: оконный менеджер X11
        /// вкладывает окна в свои рамки.
        fn windows(&self, pid: u32) -> Result<Vec<bool>, ConnectionError> {
            let x = &self.x;
            let mut found = Vec::new();
            let mut level: Vec<Window> = x.setup().roots.iter().map(|s| s.root).collect();
            while !level.is_empty() {
                let asked: Vec<_> = level
                    .iter()
                    .map(|&w| {
                        let kind = AtomEnum::CARDINAL;
                        let owner = x.get_property(false, w, self.pid, kind, 0, 1)?;
                        Ok((w, owner, x.query_tree(w)?))
                    })
                    .collect::<Result<_, ConnectionError>>()?;
                level = Vec::new();
                for (w, owner, tree) in asked {
                    let owner = known(owner.reply())?.and_then(|p| p.value32()?.next());
                    let tree = known(tree.reply())?;
                    if owner == Some(pid) {
                        found.extend(self.is_shown(w)?);
                    } else if let Some(tree) = tree {
                        level.extend(tree.children);
                    }
                }
            }
            Ok(found)
        }

        fn is_shown(&self, w: Window) -> Result<Option<bool>, ConnectionError> {
            let state = self.x.get_window_attributes(w)?;
            let size = self.x.get_geometry(w)?;
            let (state, size) = (known(state.reply())?, known(size.reply())?);
            Ok(state.zip(size).map(|(state, size)| {
                state.map_state == MapState::VIEWABLE
                    && state.class == WindowClass::INPUT_OUTPUT
                    && size.width >= MIN_SIZE.0
                    && size.height >= MIN_SIZE.1
            }))
        }
    }
}

#[cfg(not(target_os = "linux"))]
mod imp {
    use super::*;

    /// Процесс игры здесь не опознаётся, поэтому и об окне сказать нечего.
    #[derive(Debug)]
    pub(crate) struct WindowWatch;

    impl WindowWatch {
        pub(crate) fn start(_game: er_storage::ProcessStamp) -> Self {
            Self
        }

        pub(crate) fn gone_for(&self) -> Option<Duration> {
            None
        }
    }
}

pub(crate) use imp::WindowWatch;

#[cfg(all(test, target_os = "linux"))]
mod tests {
    use super::*;

    #[test]
    fn only_a_destroyed_window_counts_as_gone() {
        let start = Instant::now();
        let later = start + Duration::from_secs(1);
        let run = |steps: &[Option<&[bool]>]| {
            steps
                .iter()
                .fold(Track::Unknown, |track, step| track.next(*step, start))
        };
        // Загрузка: окна ещё не было, или есть только скрытые.
        assert_eq!(run(&[Some(&[])]), Track::Unknown);
        assert_eq!(run(&[Some(&[false]), Some(&[])]), Track::Unknown);
        // Свёрнуто или скрыто.
        assert_eq!(run(&[Some(&[true]), Some(&[false])]), Track::Open);
        let gone = run(&[Some(&[true, false]), Some(&[])]);
        assert_eq!(gone, Track::Gone(start));
        // Отсчёт идёт с первого раза.
        assert_eq!(gone.next(Some(&[]), later), Track::Gone(start));
        // Окно создано заново, связь с X потеряна.
        assert_eq!(gone.next(Some(&[true]), later), Track::Open);
        assert_eq!(gone.next(None, later), Track::Unknown);
        assert_eq!(
            gone.next(None, later).next(Some(&[]), later),
            Track::Unknown
        );
    }
}
