//! Закрытие игры и признак зависания при выходе.
use std::time::{Duration, Instant};

use er_core::{ProfileMode, now};
use er_storage::{CloseState, Closing};

use super::{
    process::{find_me3, signal},
    window::WindowWatch,
    *,
};

/// Итог сессии, которую закрыл лаунчер. Это не сбой.
pub const CLOSED: &str = "CLOSED_BY_LAUNCHER";

struct Sent {
    process: ProcessStamp,
    at: Instant,
    forced: Option<Instant>,
}

/// Кому и когда уже посланы сигналы. После перезапуска лаунчера начинается с мягкого.
#[derive(Default)]
pub(super) struct Closer(Vec<Sent>);

impl Closer {
    /// Сначала мягко, через `grace` принудительно. `true` — кто-то пережил и это.
    pub(super) fn press(&mut self, targets: &[ProcessStamp], grace: Duration) -> bool {
        let mut stuck = false;
        for target in targets {
            match self.0.iter_mut().find(|sent| sent.process == *target) {
                None => {
                    signal(target, false);
                    self.0.push(Sent {
                        process: target.clone(),
                        at: Instant::now(),
                        forced: None,
                    });
                }
                Some(sent) => match sent.forced {
                    None if sent.at.elapsed() >= grace => {
                        signal(target, true);
                        sent.forced = Some(Instant::now());
                    }
                    Some(at) => stuck |= at.elapsed() >= grace,
                    None => {}
                },
            }
        }
        stuck
    }

    pub(super) fn is_used(&self) -> bool {
        !self.0.is_empty()
    }
}

/// Наблюдение за окном игры и начатый отсчёт.
#[derive(Default)]
pub(super) struct Hang {
    watch: Option<WindowWatch>,
    /// Часы процесса рядом со временем в БД: сон компьютера не должен съесть видимый отсчёт.
    since: Option<Instant>,
    /// С какого времени рядом есть ещё один процесс игры.
    crowded: Option<Instant>,
}

impl Launcher {
    /// Окно открыто и покажет отсчёт. Без этого игра закрывается только по просьбе.
    pub fn allow_auto_close(&self) {
        self.auto_close.store(true, Ordering::Relaxed);
    }

    /// Просит закрыть игру этой сессии. Закрывает её тот процесс, который ведёт сессию, а у
    /// сессии, которой нужно восстановление, — следующий `recover`.
    pub async fn close_game(&self, id: Uuid) -> Result<()> {
        let record = self.db.session(id).await?;
        if self.is_vanilla(&record).await? {
            return Err(Error::new(
                "CLOSE_UNPROVEN",
                "Эту игру запускает Steam: доказать, что она относится к сессии, нельзя, поэтому Runekeeper её не закроет",
                id,
                "Закройте Elden Ring в самой игре или через Steam",
            ));
        }
        let lost = record.status == Status::RecoveryRequired;
        // Без ведущего просьба пролежала бы до восстановления и сработала неожиданно.
        if (lost || self.is_busy(record.installation_id)?) && self.db.request_close(id).await? {
            if lost || self.is_busy(record.installation_id)? {
                return Ok(());
            }
            // Ведущий пропал, пока писалась просьба.
            self.db
                .move_close(id, Some(CloseState::Requested), None)
                .await?;
        }
        Err(Error::new(
            "SESSION_NOT_RUNNING",
            "Закрывать нечего: эта сессия сейчас не ведёт игру",
            id,
            "Обновите список. Если сессия требует восстановления, сначала выполните его",
        ))
    }

    /// Останавливает отсчёт. Дальше игру можно закрыть только по просьбе.
    pub async fn keep_game(&self, id: Uuid) -> Result<()> {
        let kept = Closing {
            state: CloseState::Kept,
            at: now(),
        };
        // Отсчёт мог только что сняться сам. Просьба человека остаётся в силе и тогда.
        let done = self
            .db
            .move_close(id, Some(CloseState::Hung), Some(kept))
            .await?
            || self.db.move_close(id, None, Some(kept)).await?;
        if !done
            && let Some(Closing {
                state: CloseState::Requested,
                ..
            }) = self.db.session(id).await?.closing
        {
            return Err(Error::new(
                "CLOSE_STARTED",
                "Игра уже закрывается",
                id,
                "Дождитесь завершения сессии",
            ));
        }
        Ok(())
    }
}

impl Launcher {
    /// Обычную игру запускает Steam, метки сессии у неё нет.
    pub(super) async fn is_vanilla(&self, record: &SessionRecord) -> Result<bool> {
        Ok(self.db.profile(record.profile_id).await?.mode == ProfileMode::Vanilla)
    }

    /// Живые процессы ME3 этой сессии: наш дочерний процесс и всё с её меткой.
    pub(super) async fn me3_left(&self, record: &SessionRecord) -> Result<Vec<ProcessStamp>> {
        // Там дочерний процесс — сам Steam.
        if self.is_vanilla(record).await? {
            return Ok(Vec::new());
        }
        let (processes, id) = (self.processes.clone(), record.id);
        let child = record.launcher.clone();
        blocking(move || {
            let mut found = find_me3(processes.as_ref(), id);
            found.extend(child.filter(|c| is_alive(c) && !found.contains(c)));
            Ok(found)
        })
        .await
    }
}

impl Session {
    pub(super) fn is_closing(&self) -> bool {
        (self.record.closing).is_some_and(|c| c.state == CloseState::Requested)
    }

    /// Читает решение, которое мог записать другой процесс.
    pub(super) async fn read_closing(&mut self, observe: Observer<'_>) -> Result<()> {
        let closing = self.launcher.db.session(self.record.id).await?.closing;
        if closing != self.record.closing {
            self.record.closing = closing;
            log::state(&self.launcher.workspace, &self.record);
            observe(&self.record);
        }
        Ok(())
    }

    pub(super) async fn me3_left(&self) -> Result<Vec<ProcessStamp>> {
        self.launcher.me3_left(&self.record).await
    }

    /// Окно игры было и исчезло, а процесс жив: отсчёт, затем закрытие.
    pub(super) async fn watch_hang(&mut self, hang: &mut Hang, seen: &Scan) -> Result<()> {
        let Some(game) = &self.record.game else {
            return Ok(());
        };
        // Игра не доказанно наша, или процессов несколько и окно может принадлежать другому.
        // Мелькнувший не считается: копия игры между fork и exec недолго видна под её именем.
        let alone = seen.ours.iter().eq([game]) && seen.owned.len() == 1;
        let crowded = if seen.uncertain || !alone {
            hang.crowded.get_or_insert_with(Instant::now).elapsed() >= self.launcher.timing.settle
        } else {
            hang.crowded = None;
            false
        };
        if crowded || !self.launcher.auto_close.load(Ordering::Relaxed) {
            hang.watch = None;
        } else if hang.watch.is_none() {
            hang.watch = Some(WindowWatch::start(game.clone()));
        }
        let timing = self.launcher.timing;
        let gone = hang.watch.as_ref().and_then(WindowWatch::gone_for);
        let hung = gone.is_some_and(|gone| gone >= timing.hang_after);
        let (db, id) = (&self.launcher.db, self.record.id);
        match self.record.closing {
            None if hung => {
                let at = now() + timing.hang_countdown.as_secs() as i64;
                let state = CloseState::Hung;
                hang.since = Some(Instant::now());
                db.move_close(id, None, Some(Closing { state, at })).await?;
            }
            Some(old) if old.state == CloseState::Hung => {
                let shown = hang.since.map_or(Duration::ZERO, |at| at.elapsed());
                if !hung {
                    db.move_close(id, Some(old.state), None).await?;
                } else if shown >= timing.hang_countdown {
                    let state = CloseState::Requested;
                    let next = Closing { state, at: now() };
                    db.move_close(id, Some(old.state), Some(next)).await?;
                }
            }
            _ => {}
        }
        Ok(())
    }
}

#[cfg(all(test, target_os = "linux"))]
mod tests {
    use std::process::Command;

    use super::*;

    /// Номер достался другому процессу: сигнал не уходит ни мягкий, ни принудительный.
    #[test]
    fn reused_pid_is_left_alone() {
        let mut other = Command::new("sleep").arg("30").spawn().unwrap();
        let real = stamp(other.id()).unwrap();
        let old = [
            ProcessStamp {
                start: real.start - 1,
                ..real.clone()
            },
            ProcessStamp {
                boot_id: "прошлая загрузка".into(),
                ..real.clone()
            },
        ];
        let mut closer = Closer::default();
        closer.press(&old, Duration::ZERO);
        closer.press(&old, Duration::ZERO);
        std::thread::sleep(Duration::from_millis(50));
        assert!(other.try_wait().unwrap().is_none());
        closer.press(&[real], Duration::ZERO);
        assert!(!other.wait().unwrap().success());
    }
}
