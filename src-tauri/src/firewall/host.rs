//! Сервер глазами модуля файрвола: трейт `Host`, настоящий сервер по SSH и
//! подставные серверы для тестов.

use super::enable::ENABLE_SCRIPT;
use super::SCRIPT_TIMEOUT;
use crate::firewall::FirewallGap;
use crate::models::ServerProfile;
use crate::ssh::{ensure_login_secrets, ExecOutput, SshClient};
use crate::storage::Store;
use crate::sudo::{execute_privileged_posix_script_bounded, root_gap, run_root_script, RootGap};
use crate::AppError;
use std::time::{Duration, Instant};

/// Скрипт, который читает состояние файрвола; тот же файл проверяют сценарии
/// в `scripts/firewall/`.
pub(super) const STATE_SCRIPT: &str = include_str!("../scripts/firewall_state.sh");

/// Больше этого скрипт состояния не печатает: правила и профили приложений.
const STATE_LIMIT: usize = 512 * 1024;

/// Сервер глазами этого модуля. Отделяет решения от SSH, чтобы исходы
/// включения проверялись на подставном сервере.
pub(crate) trait Host {
    /// Выполняет команду от имени подключённого пользователя.
    fn exec(&mut self, command: &str) -> Result<ExecOutput, AppError>;
    /// Выполняет от root команду, которая меняет файрвол, и возвращает её
    /// вывод и код как есть: по ним вызывающий отличает отказ файрвола от
    /// сбоя связи. Доводится до конца: отмена операции её не прерывает,
    /// иначе интерфейс сообщил бы «ничего не изменено» о команде, которая
    /// уже сработала.
    fn run(&mut self, command: &str) -> Result<ExecOutput, AppError>;
    /// Запускает скрипт изменения от root по текущему соединению. Скрипт
    /// доводится до конца, отмена операции его не прерывает.
    fn script(&mut self, arguments: &[&str]) -> Result<ExecOutput, AppError>;
    /// Можно ли будет войти на сервер заново. Спрашивают до взвода отката:
    /// при запертом хранилище паролей проверка не удалась бы уже после изменения.
    fn ensure_can_enter(&mut self) -> Result<(), AppError>;
    /// Открывает новое SSH-соединение со случайного порта, входит и закрывает
    /// его, ничего не выполняя. Ошибка, если войти не вышло.
    fn enter_anew(&mut self) -> Result<(), AppError>;
    /// Открывает ещё одно такое соединение и подтверждает по нему изменение с
    /// каталогом отката `dir`. Ошибка, если соединение не открылось.
    fn confirm_anew(&mut self, dir: &str) -> Result<ExecOutput, AppError>;
    /// Почему команды от root недоступны; `None`, если доступны. Ничего не
    /// выполняет от root и не считается сбоем: так узнаётся, что состояние
    /// файрвола неизвестно.
    fn root_gap(&mut self) -> Result<Option<(FirewallGap, String)>, AppError>;
    /// Запускает от root скрипт состояния. Он только читает; отмена
    /// операции его прерывает.
    fn state(&mut self, arguments: &[&str]) -> Result<String, AppError>;
    /// Порт из профиля сервера: запасной ответ на вопрос о порте SSH.
    fn profile_port(&self) -> u16;
    /// Отмечает, что дальше идёт изменение, исход которого надо сообщить
    /// даже после отмены операции. С этого места отмена не прерывает и
    /// чтений: по ним исход и узнаётся.
    fn begin_commit(&mut self);
    /// Ждёт перед следующей попыткой соединения.
    fn pause(&mut self, duration: Duration);
    /// Текущее время: по нему видно, сколько заняли попытки соединения.
    fn now(&self) -> Instant {
        Instant::now()
    }
}

/// Порты клиента и сервера из `SSH_CONNECTION`: «адрес порт адрес порт».
fn ports_of(connection: &str) -> Option<(u16, u16)> {
    let words: Vec<&str> = connection.split_whitespace().collect();
    let [_, client, _, server] = words.as_slice() else {
        return None;
    };
    Some((client.parse().ok()?, server.parse().ok()?))
}

/// Подтверждает изменение по этому соединению. Скрипту называются его порты:
/// по ним сервер узнаёт соединение, о котором ядро помнило и до изменения.
fn confirm_through(
    fresh: &mut SshClient,
    profile: &ServerProfile,
    store: &Store,
    dir: &str,
) -> Result<ExecOutput, AppError> {
    // Запись понимает и csh. Сервер, который портов не назвал, проверить их
    // не сможет; на само подтверждение это не влияет.
    let connection = fresh.exec("echo $SSH_CONNECTION")?;
    let mut arguments = vec!["confirm".to_string(), dir.to_string()];
    if let Some((client, server)) = ports_of(&connection.stdout) {
        arguments.extend([client.to_string(), server.to_string()]);
    }
    let arguments: Vec<&str> = arguments.iter().map(String::as_str).collect();
    run_root_script(
        fresh,
        profile,
        store,
        ENABLE_SCRIPT,
        &arguments,
        SCRIPT_TIMEOUT,
    )
}

/// Настоящий сервер: текущее соединение, профиль и хранилище секретов.
pub(super) struct SshHost<'a> {
    pub(super) client: &'a mut SshClient,
    pub(super) profile: &'a ServerProfile,
    pub(super) store: &'a Store,
}

impl Host for SshHost<'_> {
    fn exec(&mut self, command: &str) -> Result<ExecOutput, AppError> {
        self.client.exec(command)
    }

    fn run(&mut self, command: &str) -> Result<ExecOutput, AppError> {
        run_root_script(
            self.client,
            self.profile,
            self.store,
            command,
            &[],
            SCRIPT_TIMEOUT,
        )
    }

    fn script(&mut self, arguments: &[&str]) -> Result<ExecOutput, AppError> {
        run_root_script(
            self.client,
            self.profile,
            self.store,
            ENABLE_SCRIPT,
            arguments,
            SCRIPT_TIMEOUT,
        )
    }

    fn ensure_can_enter(&mut self) -> Result<(), AppError> {
        ensure_login_secrets(self.profile, self.store)
    }

    fn enter_anew(&mut self) -> Result<(), AppError> {
        let fresh = self.client.connect_again(self.profile, self.store)?;
        let _ = fresh.disconnect();
        Ok(())
    }

    fn confirm_anew(&mut self, dir: &str) -> Result<ExecOutput, AppError> {
        // Соединение не берётся из кэша: проверяется именно то, что сервер
        // принимает новые подключения после включения файрвола.
        let mut fresh = self.client.connect_again(self.profile, self.store)?;
        let output = confirm_through(&mut fresh, self.profile, self.store, dir);
        let _ = fresh.disconnect();
        output
    }

    fn root_gap(&mut self) -> Result<Option<(FirewallGap, String)>, AppError> {
        Ok(
            root_gap(self.client, self.profile, self.store)?.map(|gap| match gap {
                RootGap::NeedsRoot(detail) => (FirewallGap::NeedsRoot, detail),
                RootGap::PasswordMissing => (FirewallGap::PasswordMissing, String::new()),
                RootGap::PasswordRejected => (FirewallGap::PasswordRejected, String::new()),
            }),
        )
    }

    fn state(&mut self, arguments: &[&str]) -> Result<String, AppError> {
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
        self.client.clear_cancellation();
    }

    fn pause(&mut self, duration: Duration) {
        std::thread::sleep(duration);
    }
}

#[cfg(test)]
mod tests {
    use super::ports_of;

    /// Порты берутся по местам; непонятный ответ их не даёт.
    #[test]
    fn the_ports_of_a_connection_are_read() {
        assert_eq!(
            ports_of("2001:db8::7 51000 2001:db8::1 22\n"),
            Some((51000, 22))
        );
        for odd in [
            "",
            "SSH_CONNECTION: Undefined variable.",
            "a 1 b x",
            "a 1 b 2 c",
        ] {
            assert_eq!(ports_of(odd), None, "{odd:?}");
        }
    }
}

/// Подставной и настоящий тестовый серверы для тестов частей модуля.
#[cfg(test)]
pub(crate) mod testing {
    use super::*;
    use crate::app_error::Refusal;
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
        pub(crate) scripts: VecDeque<Result<ExecOutput, AppError>>,
        /// Чем кончаются первые соединения попыток, по порядку; без заготовки
        /// они проходят.
        pub(crate) entries: VecDeque<Result<(), AppError>>,
        /// Ответы скрипта по новому соединению, по порядку.
        pub(crate) fresh: VecDeque<Result<ExecOutput, AppError>>,
        /// Ошибка, которой отвечает любая команда от root.
        pub(crate) root_error: Option<&'static str>,
        /// Почему root недоступен.
        pub(crate) gap: Option<(FirewallGap, String)>,
        /// Ответ скрипта состояния; слово `MARK` заменяется меткой запуска.
        /// Если пусто, ответ собирается из `provider` и `show_added`.
        pub(crate) state: String,
        /// Ответы скрипта состояния по порядку чтения: до изменения и после
        /// него. Последний остаётся для следующих чтений. `BROKEN` — чтение
        /// не удалось.
        pub(crate) states: VecDeque<String>,
        /// Ответы на команды от root, по порядку; без заготовки — успех.
        pub(crate) runs: VecDeque<Result<ExecOutput, AppError>>,
        pub(crate) committed: bool,
        /// Хранилище паролей заперто: войти заново нечем.
        pub(crate) locked: bool,
        /// Сколько длится второе соединение попытки.
        pub(crate) slow: Duration,
        /// Сколько времени «прошло» на подставных часах.
        pub(crate) spent: Duration,
    }

    /// Отказ, которым закончилось действие; тест падает на любой другой ошибке.
    pub(crate) fn refusal<T: std::fmt::Debug>(
        result: Result<T, AppError>,
    ) -> crate::firewall_failure::FirewallFailure {
        let error = result.expect_err("the action was expected to be refused");
        crate::firewall_failure::FirewallFailure::of(&error)
            .cloned()
            .unwrap_or_else(|| panic!("{error}"))
    }

    /// Вывод команды с заданным кодом выхода.
    pub(crate) fn output(exit_code: i32, stdout: &str, stderr: &str) -> ExecOutput {
        ExecOutput {
            stdout: stdout.to_string(),
            stderr: stderr.to_string(),
            exit_code,
            truncated: false,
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
        fn exec(&mut self, command: &str) -> Result<ExecOutput, AppError> {
            self.calls.push(format!("exec {command}"));
            if command.contains("connection $SSH_CONNECTION") {
                let look = format!("{}\nconnection {}\n", self.provider, self.ssh_connection);
                return Ok(output(0, &look, ""));
            }
            Ok(output(0, self.provider, ""))
        }

        fn run(&mut self, command: &str) -> Result<ExecOutput, AppError> {
            self.calls.push(format!("run {command}"));
            if let Some(error) = self.root_error {
                return Err(error.to_string().into());
            }
            self.runs
                .pop_front()
                .unwrap_or_else(|| Ok(output(0, "", "")))
        }

        fn script(&mut self, arguments: &[&str]) -> Result<ExecOutput, AppError> {
            self.calls.push(format!("script {}", arguments.join(" ")));
            self.scripts
                .pop_front()
                .unwrap_or_else(|| Err("no answer prepared".into()))
        }

        fn ensure_can_enter(&mut self) -> Result<(), AppError> {
            match self.locked {
                true => Err(AppError::VAULT_LOCKED),
                false => Ok(()),
            }
        }

        fn enter_anew(&mut self) -> Result<(), AppError> {
            self.calls.push("enter".to_string());
            self.entries.pop_front().unwrap_or(Ok(()))
        }

        fn confirm_anew(&mut self, dir: &str) -> Result<ExecOutput, AppError> {
            self.calls.push(format!("fresh confirm {dir}"));
            self.spent += self.slow;
            self.fresh
                .pop_front()
                .unwrap_or_else(|| Err("connection refused".into()))
        }

        fn root_gap(&mut self) -> Result<Option<(FirewallGap, String)>, AppError> {
            self.calls.push("gap".to_string());
            Ok(self.gap.clone())
        }

        fn state(&mut self, arguments: &[&str]) -> Result<String, AppError> {
            self.calls
                .push(format!("state {}", arguments[1..].join(" ")));
            if let Some(error) = self.root_error {
                return Err(error.to_string().into());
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
            if text == "BROKEN" {
                return Err("connection lost".into());
            }
            Ok(text.replace("MARK", arguments[0]))
        }

        fn profile_port(&self) -> u16 {
            22
        }

        fn begin_commit(&mut self) {
            self.committed = true;
        }

        fn pause(&mut self, duration: Duration) {
            self.calls.push(format!("pause {}", duration.as_secs()));
            self.spent += duration;
        }

        fn now(&self) -> Instant {
            static START: std::sync::OnceLock<Instant> = std::sync::OnceLock::new();
            *START.get_or_init(Instant::now) + self.spent
        }
    }

    /// Настоящий тестовый сервер с UFW (`sbx-alpine-fw`, порт 2224). Скрипт
    /// идёт через ту же `run_root_script`, что и в приложении.
    pub(crate) struct LiveHost {
        pub(crate) client: SshClient,
        pub(crate) profile: ServerProfile,
        pub(crate) store: Store,
        pub(crate) dir: std::path::PathBuf,
        /// Сколько ответов по новому соединению «потерять»: скрипт на
        /// сервере выполняется, а вызывающий видит обрыв связи.
        pub(crate) lost: u32,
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
            let draft = crate::storage::tests::server(serde_json::json!({
                "name": "firewall", "host": "127.0.0.1", "username": "root", "port": 2224,
            }));
            let profile = crate::storage::tests::save(&store, &draft);
            Self {
                client,
                profile,
                store,
                dir,
                lost: 0,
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
        fn exec(&mut self, command: &str) -> Result<ExecOutput, AppError> {
            self.client.exec(command)
        }

        fn run(&mut self, command: &str) -> Result<ExecOutput, AppError> {
            run_root_script(
                &mut self.client,
                &self.profile,
                &self.store,
                command,
                &[],
                SCRIPT_TIMEOUT,
            )
        }

        fn script(&mut self, arguments: &[&str]) -> Result<ExecOutput, AppError> {
            run_root_script(
                &mut self.client,
                &self.profile,
                &self.store,
                ENABLE_SCRIPT,
                arguments,
                SCRIPT_TIMEOUT,
            )
        }

        fn ensure_can_enter(&mut self) -> Result<(), AppError> {
            Ok(())
        }

        fn enter_anew(&mut self) -> Result<(), AppError> {
            SshClient::connect_for_tests(LIVE_ADDRESS, "root", "servmgrbox123").map(|_| ())
        }

        fn confirm_anew(&mut self, dir: &str) -> Result<ExecOutput, AppError> {
            let mut fresh = SshClient::connect_for_tests(LIVE_ADDRESS, "root", "servmgrbox123")?;
            let output = confirm_through(&mut fresh, &self.profile, &self.store, dir);
            if self.lost > 0 {
                self.lost -= 1;
                return Err("connection lost".into());
            }
            output
        }

        fn root_gap(&mut self) -> Result<Option<(FirewallGap, String)>, AppError> {
            Ok(None)
        }

        fn state(&mut self, arguments: &[&str]) -> Result<String, AppError> {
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
