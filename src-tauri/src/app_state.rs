//! Состояние приложения: его данные и открытые сеансы.

use crate::log_stream::{self, LogSessions};
use crate::storage::{StartupError, Store};
use crate::terminal::{self, TerminalSessions};
use crate::{ssh, tunnels, AppError};
use std::path::Path;

/// То, с чем работают команды. Копии ведут к одному и тому же.
#[derive(Clone)]
pub(crate) struct AppState {
    pub store: Store,
    pub terminals: TerminalSessions,
    pub log_streams: LogSessions,
}

/// Ошибка, с которой приложение запустилось; `None`, если данные открылись.
pub(crate) struct StartupStatus(pub Option<StartupError>);

impl AppState {
    /// Открывает данные приложения из его папки.
    pub(crate) fn open(folder: &Path) -> Result<Self, StartupError> {
        let store = Store::open(
            &folder.join("servmgrbox.sqlite3"),
            &folder.join("servmgrbox.credentials"),
        )?;
        Ok(Self {
            store,
            terminals: TerminalSessions::default(),
            log_streams: LogSessions::default(),
        })
    }

    /// Закрывает всё, что открыто на этих серверах: туннели, журналы, терминалы и
    /// соединения. Сохранённое остаётся.
    pub(crate) fn close_servers(&self, server_ids: &[String]) -> Result<(), AppError> {
        for server_id in server_ids {
            tunnels::stop_server(server_id);
            log_stream::close_server(&self.log_streams, server_id);
            terminal::close_server(&self.terminals, server_id);
            ssh::disconnect_server(server_id)?;
        }
        Ok(())
    }
}
