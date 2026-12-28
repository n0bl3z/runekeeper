//! Управление через ИИ со стороны окна: доступ, строки подключения, журнал и запросы согласия.
use er_core::Result;
use er_storage::{AgentEntry, AgentRequest};
use serde::Serialize;

use crate::{core::Core, settings::AgentAccess};

const SHOWN_LOG: u32 = 50;

#[derive(Serialize)]
pub struct AgentView {
    pub access: AgentAccess,
    /// Готовые команды для терминала.
    pub claude: String,
    pub codex: String,
    pub log: Vec<AgentEntry>,
}

#[derive(Debug, Serialize)]
pub struct AgentState {
    /// Меняется, когда агент изменил данные или сменилось состояние его сессии.
    pub token: String,
    pub requests: Vec<AgentRequest>,
}

/// Путь для терминала: внутри AppImage исполняемый файл лежит во временной папке.
fn program() -> String {
    let path = std::env::var_os("APPIMAGE")
        .map(Into::into)
        .or_else(|| std::env::current_exe().ok());
    path.map_or_else(
        || "runekeeper".into(),
        |p: std::path::PathBuf| p.display().to_string(),
    )
}

fn quoted(path: &str) -> String {
    if cfg!(windows) {
        format!("\"{path}\"")
    } else {
        format!("'{}'", path.replace('\'', r"'\''"))
    }
}

impl Core {
    pub async fn agent_access(&self) -> Result<AgentView> {
        let program = quoted(&program());
        Ok(AgentView {
            access: self.settings_now().agent,
            claude: format!("claude mcp add --scope user runekeeper -- {program} mcp"),
            codex: format!("codex mcp add runekeeper -- {program} mcp"),
            log: self.db.agent_log(SHOWN_LOG).await?,
        })
    }

    pub fn set_agent_access(&self, access: AgentAccess) -> Result<()> {
        self.change_settings(|s| s.agent = access)
    }

    pub async fn agent_state(&self) -> Result<AgentState> {
        let mut token = self.db.last_agent_change().await?.to_string();
        for session in self.db.unfinished_sessions().await? {
            // О своих сессиях окно узнаёт из событий.
            if !self.is_watched(session.id) {
                let busy = self.launcher.is_busy(session.installation_id)?;
                let closing = session.closing.map(|c| (c.state, c.at));
                token += &format!(
                    " {} {} {busy} {closing:?}",
                    session.id,
                    session.status.as_str()
                );
            }
        }
        Ok(AgentState {
            token,
            requests: self.db.agent_requests().await?,
        })
    }
}

#[cfg(all(test, unix))]
mod tests {
    #[test]
    fn path_is_safe_for_the_shell() {
        assert_eq!(super::quoted("/a b/it's"), r"'/a b/it'\''s'");
    }
}
