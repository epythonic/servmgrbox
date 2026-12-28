//! Что есть на сервере из того, от чего зависят разделы приложения.

use super::SshClient;
use crate::ssh::Limits;
use crate::AppError;
use serde::Serialize;

/// Скрипт, который выясняет, что есть на сервере.
const SCRIPT: &str = include_str!("../scripts/capabilities.sh");
/// Предел его вывода: в нём десяток коротких строк.
const OUTPUT_LIMIT: usize = 16 * 1024;

/// Что есть на сервере. Невыясненное считается отсутствующим, заглушек вместо
/// него нет.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct ServerCapabilities {
    /// Название системы, как она сама себя называет.
    pub distro: Option<String>,
    /// Первый найденный менеджер пакетов: `apt-get`, `apk`, `dnf`…
    pub package_manager: Option<String>,
    /// systemd запущен, а не только установлен.
    pub systemd: bool,
    pub docker: bool,
    pub podman: bool,
    pub sudo: bool,
    pub journalctl: bool,
    /// Память `syslogd` есть и читается.
    pub logread: bool,
    pub cron: bool,
    /// Архитектура по `uname -m`.
    pub architecture: Option<String>,
    /// Пользователь соединения — root.
    pub root: bool,
}

impl ServerCapabilities {
    /// Разбирает вывод `SCRIPT`: строки «ключ, табуляция, значение». Незнакомые
    /// строки пропускаются.
    fn parse(output: &str) -> Self {
        let mut found = Self::default();
        for (key, value) in output.lines().filter_map(|line| line.split_once('\t')) {
            let value = value.trim();
            if value.is_empty() {
                continue;
            }
            match key {
                "distro" => found.distro = Some(value.to_string()),
                "architecture" => found.architecture = Some(value.to_string()),
                "packageManager" => found.package_manager = Some(value.to_string()),
                "root" => found.root = value == "true",
                "logread" => found.logread = value == "true",
                "command" => found.add_program(value),
                _ => {}
            }
        }
        found
    }

    /// Отмечает программу, найденную на сервере.
    fn add_program(&mut self, name: &str) {
        let known = match name {
            // Скрипт называет systemctl, только если systemd работает.
            "systemctl" => &mut self.systemd,
            "docker" => &mut self.docker,
            "podman" => &mut self.podman,
            "sudo" => &mut self.sudo,
            "journalctl" => &mut self.journalctl,
            "crontab" => &mut self.cron,
            _ => return,
        };
        *known = true;
    }
}

/// Выясняет, что есть на сервере, и запоминает ответ у соединения: второй раз
/// сервер не спрашивается. Ничего на сервере не меняет. Код выхода пробы
/// подключению не мешает: чего она не выяснила, то считается отсутствующим, а
/// терминал нужен и на сервере с испорченным окружением.
pub(crate) fn detect_capabilities(client: &mut SshClient) -> Result<ServerCapabilities, AppError> {
    if let Some(known) = &client.capabilities {
        return Ok(known.clone());
    }
    let output = client.survey(SCRIPT, Limits::of_output(OUTPUT_LIMIT))?;
    let found = ServerCapabilities::parse(&output.stdout);
    client.capabilities = Some(found.clone());
    Ok(found)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Вывод на Debian с systemd и Docker.
    #[test]
    fn capabilities_are_read_from_the_probe() {
        let found = ServerCapabilities::parse("distro\tDebian GNU/Linux 12 (bookworm)\narchitecture\tx86_64\ncommand\tsystemctl\ncommand\tdocker\ncommand\tsudo\ncommand\tjournalctl\ncommand\tcrontab\nroot\tfalse\nlogread\tfalse\npackageManager\tapt-get\n");
        let expected = ServerCapabilities {
            distro: Some("Debian GNU/Linux 12 (bookworm)".into()),
            architecture: Some("x86_64".into()),
            package_manager: Some("apt-get".into()),
            systemd: true,
            docker: true,
            sudo: true,
            journalctl: true,
            cron: true,
            ..ServerCapabilities::default()
        };
        assert_eq!(found, expected);
    }

    /// Чего сервер не назвал, то остаётся неизвестным, без слов-заглушек.
    #[test]
    fn capabilities_the_server_did_not_name_stay_unknown() {
        assert_eq!(ServerCapabilities::parse(""), ServerCapabilities::default());
        let found = ServerCapabilities::parse(
            "distro\t\narchitecture\t \nroot\ttrue\nlogread\ttrue\npackageManager\t\n",
        );
        let expected = ServerCapabilities {
            root: true,
            logread: true,
            ..ServerCapabilities::default()
        };
        assert_eq!(found, expected);
    }

    /// Строка без табуляции, незнакомый ключ и незнакомая программа не мешают
    /// разбору остального.
    #[test]
    fn capabilities_survive_lines_they_do_not_know() {
        let found = ServerCapabilities::parse(
            "motd: welcome\nfuture\tvalue\ncommand\tpodman\ncommand\tunknown-tool\narchitecture\taarch64\r\n",
        );
        let expected = ServerCapabilities {
            podman: true,
            architecture: Some("aarch64".into()),
            ..ServerCapabilities::default()
        };
        assert_eq!(found, expected);
    }
}
