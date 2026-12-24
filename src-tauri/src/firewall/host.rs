//! Сервер глазами модуля файрвола: трейт `Host`, настоящий сервер по SSH и
//! подставные серверы для тестов.

use super::enable::ENABLE_SCRIPT;
use super::SCRIPT_TIMEOUT;
use crate::models::{FirewallGap, ServerProfile};
use crate::ssh::{command_error, is_control_error, ExecOutput, SshClient};
use crate::storage::Store;
use crate::sudo::{
    execute_privileged, execute_privileged_posix_script_bounded, root_access, root_method,
    run_root_script, RootMethod, PASSWORD_MISSING, PASSWORD_REJECTED,
};
use std::time::Duration;

/// Скрипт, который читает состояние файрвола; тот же файл проверяют сценарии
/// в `scripts/firewall/`.
pub(super) const STATE_SCRIPT: &str = include_str!("../scripts/firewall_state.sh");

/// Больше этого скрипт состояния не печатает: правила и профили приложений.
const STATE_LIMIT: usize = 512 * 1024;

/// Сервер глазами этого модуля. Отделяет решения от SSH, чтобы исходы
/// включения проверялись на подставном сервере.
pub(crate) trait Host {
    /// Выполняет команду от имени подключённого пользователя.
    fn exec(&mut self, command: &str) -> Result<ExecOutput, String>;
    /// Выполняет от root команду, которая только читает состояние;
    /// ненулевой код выхода — ошибка. Отмена операции её прерывает.
    fn root(&mut self, command: &str) -> Result<String, String>;
    /// Выполняет от root команду, которая меняет файрвол. Доводится до
    /// конца: отмена операции её не прерывает, иначе интерфейс сообщил бы
    /// «ничего не изменено» о команде, которая уже сработала.
    fn change(&mut self, command: &str) -> Result<(), String>;
    /// Выполняет от root команду, которая меняет файрвол, и возвращает её
    /// вывод и код как есть: по ним вызывающий отличает отказ файрвола от
    /// сбоя связи. Как и `change`, доводится до конца.
    fn run(&mut self, command: &str) -> Result<ExecOutput, String>;
    /// Запускает скрипт изменения от root по текущему соединению. Скрипт
    /// доводится до конца, отмена операции его не прерывает.
    fn script(&mut self, arguments: &[&str]) -> Result<ExecOutput, String>;
    /// Открывает новое SSH-соединение тем же путём, что и обычное
    /// подключение, и запускает скрипт включения по нему. Ошибка, если
    /// соединение не открылось.
    fn script_on_new_connection(&mut self, arguments: &[&str]) -> Result<ExecOutput, String>;
    /// Почему команды от root недоступны; `None`, если доступны. Ничего не
    /// выполняет от root и не считается сбоем: так узнаётся, что состояние
    /// файрвола неизвестно.
    fn root_gap(&mut self) -> Result<Option<(FirewallGap, String)>, String>;
    /// Запускает от root скрипт состояния. Он только читает; отмена
    /// операции его прерывает.
    fn state(&mut self, arguments: &[&str]) -> Result<String, String>;
    /// Порт из профиля сервера: запасной ответ на вопрос о порте SSH.
    fn profile_port(&self) -> u16;
    /// Отмечает, что дальше идёт изменение, исход которого надо сообщить
    /// даже после отмены операции.
    fn begin_commit(&mut self);
    /// Ждёт перед следующей попыткой соединения.
    fn pause(&mut self, duration: Duration);
}

/// Настоящий сервер: текущее соединение, профиль и хранилище секретов.
pub(super) struct SshHost<'a> {
    pub(super) client: &'a mut SshClient,
    pub(super) profile: &'a ServerProfile,
    pub(super) store: &'a Store,
}

impl Host for SshHost<'_> {
    fn exec(&mut self, command: &str) -> Result<ExecOutput, String> {
        self.client.exec(command)
    }

    fn root(&mut self, command: &str) -> Result<String, String> {
        execute_privileged(self.client, self.profile, self.store, command)
    }

    fn change(&mut self, command: &str) -> Result<(), String> {
        // Команда идёт как скрипт из одной строки: у запуска скриптов от
        // root уже есть режим без отмены.
        let output = run_root_script(
            self.client,
            self.profile,
            self.store,
            command,
            &[],
            SCRIPT_TIMEOUT,
        )?;
        if output.exit_code == 0 {
            Ok(())
        } else {
            Err(command_error(&output))
        }
    }

    fn run(&mut self, command: &str) -> Result<ExecOutput, String> {
        run_root_script(
            self.client,
            self.profile,
            self.store,
            command,
            &[],
            SCRIPT_TIMEOUT,
        )
    }

    fn script(&mut self, arguments: &[&str]) -> Result<ExecOutput, String> {
        run_root_script(
            self.client,
            self.profile,
            self.store,
            ENABLE_SCRIPT,
            arguments,
            SCRIPT_TIMEOUT,
        )
    }

    fn script_on_new_connection(&mut self, arguments: &[&str]) -> Result<ExecOutput, String> {
        // Соединение не берётся из кэша: проверяется именно то, что сервер
        // принимает новые подключения после включения файрвола.
        let mut fresh = SshClient::connect_with_cancellation(self.profile, None, self.store)?;
        let output = run_root_script(
            &mut fresh,
            self.profile,
            self.store,
            ENABLE_SCRIPT,
            arguments,
            SCRIPT_TIMEOUT,
        );
        let _ = fresh.disconnect();
        output
    }

    fn root_gap(&mut self) -> Result<Option<(FirewallGap, String)>, String> {
        if root_method(self.client)? != RootMethod::NeedsPassword {
            return Ok(None);
        }
        match root_access(self.client, self.profile, self.store) {
            Ok(_) => Ok(None),
            Err(error) if is_control_error(&error) => Err(error),
            // Эти слова пишет само приложение: интерфейс скажет их на своём языке.
            Err(error) if error == PASSWORD_MISSING => {
                Ok(Some((FirewallGap::PasswordMissing, String::new())))
            }
            Err(error) if error == PASSWORD_REJECTED => {
                Ok(Some((FirewallGap::PasswordRejected, String::new())))
            }
            Err(error) => Ok(Some((FirewallGap::NeedsRoot, error))),
        }
    }

    fn state(&mut self, arguments: &[&str]) -> Result<String, String> {
        execute_privileged_posix_script_bounded(
            self.client,
            self.profile,
            self.store,
            STATE_SCRIPT,
            arguments,
            STATE_LIMIT,
        )
    }

    fn profile_port(&self) -> u16 {
        self.profile.port
    }

    fn begin_commit(&mut self) {
        self.client.mark_committed();
    }

    fn pause(&mut self, duration: Duration) {
        std::thread::sleep(duration);
    }
}

/// Подставной и настоящий тестовый серверы для тестов частей модуля.
#[cfg(test)]
pub(crate) mod testing {
    use super::*;
    use std::collections::VecDeque;

    /// Подставной сервер: отвечает заготовленным выводом и записывает, что у
    /// него просили.
    #[derive(Default)]
    pub(crate) struct Fake {
        pub(crate) calls: Vec<String>,
        pub(crate) provider: &'static str,
        pub(crate) ssh_connection: &'static str,
        pub(crate) show_added: &'static str,
        /// Ответы скрипта по текущему соединению, по порядку.
        pub(crate) scripts: VecDeque<Result<ExecOutput, String>>,
        /// Ответы скрипта по новому соединению, по порядку.
        pub(crate) fresh: VecDeque<Result<ExecOutput, String>>,
        /// Ошибка, которой отвечает любая команда от root.
        pub(crate) root_error: Option<&'static str>,
        /// Почему root недоступен.
        pub(crate) gap: Option<(FirewallGap, String)>,
        /// Ответ скрипта состояния; слово `MARK` заменяется меткой запуска.
        /// Если пусто, ответ собирается из `provider` и `show_added`.
        pub(crate) state: String,
        /// Ответы скрипта состояния по порядку чтения: до изменения и после
        /// него. Последний остаётся для следующих чтений.
        pub(crate) states: VecDeque<String>,
        /// Ответы на команды от root, по порядку; без заготовки — успех.
        pub(crate) runs: VecDeque<Result<ExecOutput, String>>,
        pub(crate) committed: bool,
    }

    /// Отказ, которым закончилось действие; тест падает на любой другой ошибке.
    pub(crate) fn refusal<T: std::fmt::Debug>(
        result: Result<T, String>,
    ) -> crate::firewall_failure::FirewallFailure {
        let error = result.expect_err("the action was expected to be refused");
        crate::firewall_failure::FirewallFailure::parse(&error).expect(&error)
    }

    /// Вывод команды с заданным кодом выхода.
    pub(crate) fn output(exit_code: i32, stdout: &str, stderr: &str) -> ExecOutput {
        ExecOutput {
            stdout: stdout.to_string(),
            stderr: stderr.to_string(),
            exit_code,
        }
    }

    impl Fake {
        /// Сервер с UFW, соединение принято на порту 2222, правил нет.
        pub(crate) fn ufw() -> Self {
            Self {
                provider: "ufw",
                ssh_connection: "198.51.100.7 51000 192.0.2.10 2222",
                show_added: "Added user rules (see 'ufw status' for running firewall):\n(None)\n",
                ..Self::default()
            }
        }

        /// Ответ скрипта состояния для выключенного файрвола с правилами из
        /// `show_added`: у UFW это вывод `ufw show added`, у firewalld —
        /// `--list-all` его зоны.
        fn assembled(&self) -> String {
            match self.provider {
                "ufw" => format!(
                    "MARK ufw\nversion 0.36.2\nactive no\nincoming deny\nMARK ufw-rules\n{}\nMARK ufw-apps\n[OpenSSH]\nports=22/tcp\n",
                    self.show_added.lines().skip(1).collect::<Vec<_>>().join("\n")
                ),
                "firewalld" => format!(
                    "MARK firewalld\nrunning no\nzone public\nzones\nMARK firewalld-permanent\n{}\nMARK firewalld-services\nservice ssh\n<port protocol=\"tcp\" port=\"22\"/>\n",
                    self.show_added
                ),
                _ => String::new(),
            }
        }

        /// Вызовы, начинающиеся с заданного слова.
        pub(crate) fn calls_of(&self, kind: &str) -> Vec<&str> {
            self.calls
                .iter()
                .filter(|call| call.starts_with(kind))
                .map(String::as_str)
                .collect()
        }
    }

    impl Host for Fake {
        fn exec(&mut self, command: &str) -> Result<ExecOutput, String> {
            self.calls.push(format!("exec {command}"));
            if command == "printenv SSH_CONNECTION" {
                let code = if self.ssh_connection.is_empty() { 1 } else { 0 };
                return Ok(output(code, self.ssh_connection, ""));
            }
            if command.contains("connection $SSH_CONNECTION") {
                let look = format!("{}\nconnection {}\n", self.provider, self.ssh_connection);
                return Ok(output(0, &look, ""));
            }
            Ok(output(0, self.provider, ""))
        }

        fn root(&mut self, command: &str) -> Result<String, String> {
            self.calls.push(format!("root {command}"));
            if let Some(error) = self.root_error {
                return Err(error.to_string());
            }
            Ok(self.show_added.to_string())
        }

        fn change(&mut self, command: &str) -> Result<(), String> {
            self.calls.push(format!("change {command}"));
            match self.root_error {
                Some(error) => Err(error.to_string()),
                None => Ok(()),
            }
        }

        fn run(&mut self, command: &str) -> Result<ExecOutput, String> {
            self.calls.push(format!("run {command}"));
            if let Some(error) = self.root_error {
                return Err(error.to_string());
            }
            self.runs
                .pop_front()
                .unwrap_or_else(|| Ok(output(0, "", "")))
        }

        fn script(&mut self, arguments: &[&str]) -> Result<ExecOutput, String> {
            self.calls.push(format!("script {}", arguments.join(" ")));
            self.scripts
                .pop_front()
                .unwrap_or_else(|| Err("no answer prepared".to_string()))
        }

        fn script_on_new_connection(&mut self, arguments: &[&str]) -> Result<ExecOutput, String> {
            self.calls.push(format!("fresh {}", arguments.join(" ")));
            self.fresh
                .pop_front()
                .unwrap_or_else(|| Err("connection refused".to_string()))
        }

        fn root_gap(&mut self) -> Result<Option<(FirewallGap, String)>, String> {
            self.calls.push("gap".to_string());
            Ok(self.gap.clone())
        }

        fn state(&mut self, arguments: &[&str]) -> Result<String, String> {
            self.calls
                .push(format!("state {}", arguments[1..].join(" ")));
            if let Some(error) = self.root_error {
                return Err(error.to_string());
            }
            let text = if self.states.len() > 1 {
                self.states.pop_front().unwrap_or_default()
            } else if let Some(last) = self.states.front() {
                last.clone()
            } else if self.state.is_empty() {
                self.assembled()
            } else {
                self.state.clone()
            };
            Ok(text.replace("MARK", arguments[0]))
        }

        fn profile_port(&self) -> u16 {
            22
        }

        fn begin_commit(&mut self) {
            self.committed = true;
        }

        fn pause(&mut self, _: Duration) {
            self.calls.push("pause".to_string());
        }
    }

    /// Настоящий тестовый сервер с UFW (`sbx-alpine-fw`, порт 2224). Скрипт
    /// идёт через ту же `run_root_script`, что и в приложении.
    pub(crate) struct LiveHost {
        pub(crate) client: SshClient,
        pub(crate) profile: ServerProfile,
        pub(crate) store: Store,
        pub(crate) dir: std::path::PathBuf,
    }

    pub(crate) const LIVE_ADDRESS: &str = "127.0.0.1:2224";

    impl LiveHost {
        /// Подключается к серверу и готовит хранилище во временной папке.
        pub(crate) fn connect() -> Self {
            let client = SshClient::connect_for_tests(LIVE_ADDRESS, "root", "servmgrbox123")
                .expect("start the test servers: ./scripts/alpine-ssh-test-servers.sh up");
            let dir =
                std::env::temp_dir().join(format!("servmgrbox-test-{}", uuid::Uuid::new_v4()));
            let store = Store::open(&dir.join("servmgrbox.db"), &dir.join("vault.bin")).unwrap();
            let draft = serde_json::from_value(serde_json::json!({
                "name": "firewall", "host": "127.0.0.1", "username": "root", "port": 2224,
            }))
            .unwrap();
            let profile = store.save_server(&draft).unwrap();
            Self {
                client,
                profile,
                store,
                dir,
            }
        }

        /// Выполняет команду и возвращает её вывод без пробелов по краям.
        pub(crate) fn sh(&mut self, command: &str) -> String {
            self.client.exec(command).unwrap().stdout.trim().to_string()
        }
    }

    impl Drop for LiveHost {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.dir);
        }
    }

    impl Host for LiveHost {
        fn exec(&mut self, command: &str) -> Result<ExecOutput, String> {
            self.client.exec(command)
        }

        fn root(&mut self, command: &str) -> Result<String, String> {
            self.client.exec_ok(command)
        }

        fn change(&mut self, command: &str) -> Result<(), String> {
            // Тем же путём, что и в приложении: команда идёт скриптом из
            // одной строки.
            let output = run_root_script(
                &mut self.client,
                &self.profile,
                &self.store,
                command,
                &[],
                SCRIPT_TIMEOUT,
            )?;
            if output.exit_code == 0 {
                Ok(())
            } else {
                Err(command_error(&output))
            }
        }

        fn run(&mut self, command: &str) -> Result<ExecOutput, String> {
            run_root_script(
                &mut self.client,
                &self.profile,
                &self.store,
                command,
                &[],
                SCRIPT_TIMEOUT,
            )
        }

        fn script(&mut self, arguments: &[&str]) -> Result<ExecOutput, String> {
            run_root_script(
                &mut self.client,
                &self.profile,
                &self.store,
                ENABLE_SCRIPT,
                arguments,
                SCRIPT_TIMEOUT,
            )
        }

        fn script_on_new_connection(&mut self, arguments: &[&str]) -> Result<ExecOutput, String> {
            let mut fresh = SshClient::connect_for_tests(LIVE_ADDRESS, "root", "servmgrbox123")?;
            run_root_script(
                &mut fresh,
                &self.profile,
                &self.store,
                ENABLE_SCRIPT,
                arguments,
                SCRIPT_TIMEOUT,
            )
        }

        fn root_gap(&mut self) -> Result<Option<(FirewallGap, String)>, String> {
            Ok(None)
        }

        fn state(&mut self, arguments: &[&str]) -> Result<String, String> {
            self.client
                .exec_posix_script_bounded(STATE_SCRIPT, arguments, STATE_LIMIT)
        }

        fn profile_port(&self) -> u16 {
            self.profile.port
        }

        fn begin_commit(&mut self) {}

        fn pause(&mut self, duration: Duration) {
            std::thread::sleep(duration);
        }
    }
}
