//! Команды, которые вызывает интерфейс, по разделам.
//!
//! Команда тонкая: переводит аргументы, вызывает функцию раздела и отдаёт её ответ.
//! Она никогда не `async`: такая прошла бы мимо `command_guard.rs`. Новая
//! дописывается в список в `lib.rs`; это проверяет тест.

pub(crate) mod accounts;
pub(crate) mod app;
pub(crate) mod authorized_keys;
pub(crate) mod cleanup;
pub(crate) mod compose;
pub(crate) mod connection;
pub(crate) mod containers;
pub(crate) mod credentials;
pub(crate) mod cron_jobs;
pub(crate) mod disk;
pub(crate) mod files;
pub(crate) mod firewall;
pub(crate) mod inventory;
pub(crate) mod logs;
pub(crate) mod overview;
pub(crate) mod packages;
pub(crate) mod power;
pub(crate) mod processes;
pub(crate) mod saved_commands;
pub(crate) mod security;
pub(crate) mod servers;
pub(crate) mod services;
pub(crate) mod sockets;
pub(crate) mod terminal;
pub(crate) mod tunnels;

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;
    use std::path::Path;

    /// Каждая команда из `commands/` внесена в список окна, и лишних там нет.
    #[test]
    fn every_command_is_registered() {
        let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("src/commands");
        let mut written = BTreeSet::new();
        for file in std::fs::read_dir(folder).unwrap() {
            let path = file.unwrap().path();
            let module = path.file_stem().unwrap().to_str().unwrap().to_string();
            let source = std::fs::read_to_string(&path).unwrap();
            for command in source.split("#[tauri::command]\n").skip(1) {
                let name = command
                    .strip_prefix("pub(crate) fn ")
                    .and_then(|rest| rest.split('(').next())
                    .unwrap_or_else(|| panic!("an unexpected command in {module}"));
                written.insert(format!("commands::{module}::{name}"));
            }
        }
        let list = include_str!("lib.rs")
            .split_once("generate_handler![")
            .and_then(|(_, rest)| rest.split_once(']'))
            .unwrap()
            .0;
        let registered: Vec<String> = list
            .split(',')
            .map(|name| name.trim().to_string())
            .filter(|name| !name.is_empty())
            .collect();
        assert_eq!(registered.iter().cloned().collect::<BTreeSet<_>>(), written);
        assert_eq!(registered.len(), written.len(), "a command is named twice");
    }
}
