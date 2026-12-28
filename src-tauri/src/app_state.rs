//! Состояние приложения: его данные и открытые сеансы.

use crate::log_stream::Followers;
use crate::storage::{StartupError, Store};
use crate::terminal::Terminals;
use crate::watch_pulse::WatchPulse;
use crate::{ssh, tunnels};
use std::path::Path;

/// То, с чем работают команды. Копии ведут к одному и тому же.
#[derive(Clone)]
pub(crate) struct AppState {
    pub store: Store,
    pub terminals: Terminals,
    pub log_streams: Followers,
    pub pulse: WatchPulse,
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
            terminals: Terminals::default(),
            log_streams: Followers::default(),
            pulse: WatchPulse::default(),
        })
    }

    /// Закрывает всё, что открыто на этих серверах: туннели, журналы, терминалы и
    /// соединения. Сохранённое остаётся.
    pub(crate) fn close_servers(&self, server_ids: &[String]) {
        for server_id in server_ids {
            tunnels::stop_server(server_id);
            self.log_streams.close_server(server_id);
            self.terminals.close_server(server_id);
            ssh::disconnect_server(server_id);
        }
    }
}
