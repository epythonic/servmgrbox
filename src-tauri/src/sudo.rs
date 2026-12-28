//! Выполнение команд от root: выбор способа, проверка пароля sudo и запуск.
//!
//! Решение о правах принимается до запуска и только по собственным проверкам
//! этого модуля. В выводе самой команды отказ sudo не ищется: туда попадают
//! слова чужих программ (`docs/AUDIT.md`, пункты 1.9 и 2.3).
//!
//! Команда запускается не больше одного раза. Если она завершилась ошибкой,
//! повторять её от root вызывающий не должен, кроме чтения.

use crate::credentials::SecretKind;
use crate::models::ServerProfile;
use crate::ssh::{
    command_error, posix_script_command, quote_all, quote_shell, validate_script_output,
    ExecOutput, SshClient, COMMAND_TIMEOUT, LONG_COMMAND_TIMEOUT,
};
use crate::storage::Store;
use crate::AppError;
use serde::Serialize;
use std::time::Duration;
use zeroize::Zeroizing;

/// Почему измерение шло с правами пользователя.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MeasureGap {
    pub reason: RightsGap,
    /// Слова sudo; пусто, если их нет.
    pub detail: String,
}

/// Почему от root ничего не прочитать: состояние входа пользователей, чужие
/// программы, открывшие порты.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum RightsGap {
    NeedsRoot,
    PasswordMissing,
    PasswordRejected,
}

/// Печатает, как получить root: `root`, `sudo` (без пароля) или `password`.
/// Проба запускает через sudo ту же программу, что и команды: `sudoers` может
/// разрешать без пароля только её, и тогда пароль отправлять нельзя.
const PROBE: &str = r#"if [ "$(id -u)" = 0 ]; then echo root; elif sudo -n sh -c : >/dev/null 2>&1; then echo sudo; else echo password; fi"#;

/// Как пользователь соединения получает root.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum RootMethod {
    /// Соединение уже открыто под root.
    AlreadyRoot,
    /// sudo не спрашивает пароль.
    Passwordless,
    /// Нужен пароль sudo; верен ли он, ещё не известно.
    NeedsPassword,
}

/// Проверенный способ запустить команду от root.
pub(crate) enum RootAccess {
    AlreadyRoot,
    Passwordless,
    /// Пароль, который sudo уже принял.
    Password(Zeroizing<String>),
}

impl RootAccess {
    /// Команда, которая выполнит `command` от root, и ввод для неё. Пароль
    /// стоит первой строкой ввода, его забирает sudo; `payload` достаётся
    /// команде. Ключ `-k` заставляет sudo прочитать пароль всегда: иначе при
    /// действующем билете он ушёл бы на ввод команды.
    pub(crate) fn wrap(
        &self,
        command: &str,
        payload: Option<&[u8]>,
    ) -> (String, Option<Zeroizing<Vec<u8>>>) {
        let payload_only = || payload.map(|bytes| Zeroizing::new(bytes.to_vec()));
        match self {
            Self::AlreadyRoot => (command.to_string(), payload_only()),
            Self::Passwordless => (
                format!("sudo -n sh -c {}", quote_shell(command)),
                payload_only(),
            ),
            Self::Password(password) => (
                format!("sudo -S -k -p '' sh -c {}", quote_shell(command)),
                Some(password_input(password, payload.unwrap_or_default())),
            ),
        }
    }
}

/// Ввод для `sudo -S`: пароль первой строкой, за ним данные команды. Собран
/// сразу целиком: выросший буфер оставил бы в памяти копию пароля.
fn password_input(password: &str, payload: &[u8]) -> Zeroizing<Vec<u8>> {
    Zeroizing::new([password.as_bytes(), b"\n", payload].concat())
}

/// Пределы одного запуска.
#[derive(Clone, Copy)]
struct Limits {
    /// Сколько байт вывода сохранить; `None` — предел соединения.
    output: Option<usize>,
    /// Сколько ждать команду, которая ничего не выводит.
    idle: Duration,
    /// Прерывает ли команду отмена операции.
    cancellable: bool,
}

/// Выполняет команду соединения и переводит её вывод в текст.
fn exec(
    client: &mut SshClient,
    command: &str,
    input: Option<&[u8]>,
    limits: Limits,
) -> Result<ExecOutput, AppError> {
    let raw = client.exec_raw(
        command,
        input,
        limits.output,
        limits.idle,
        limits.cancellable,
    )?;
    Ok(ExecOutput {
        stdout: String::from_utf8_lossy(&raw.stdout).to_string(),
        stderr: String::from_utf8_lossy(&raw.stderr).to_string(),
        exit_code: raw.exit_code,
    })
}

/// Читает ответ `PROBE`. Перед ним в выводе могут стоять строки из файлов
/// запуска оболочки, поэтому берётся последняя.
fn parse_method(stdout: &str) -> Option<RootMethod> {
    match stdout.lines().last()?.trim() {
        "root" => Some(RootMethod::AlreadyRoot),
        "sudo" => Some(RootMethod::Passwordless),
        "password" => Some(RootMethod::NeedsPassword),
        _ => None,
    }
}

/// Выясняет, как получить root. Пароль не нужен и не отправляется.
fn method(client: &mut SshClient, cancellable: bool) -> Result<RootMethod, AppError> {
    let limits = Limits {
        output: None,
        idle: COMMAND_TIMEOUT,
        cancellable,
    };
    let output = exec(
        client,
        &format!("sh -c {}", quote_shell(PROBE)),
        None,
        limits,
    )?;
    parse_method(&output.stdout).ok_or_else(|| command_error(&output).into())
}

/// То же для вызывающих, которым пароль sudo не подходит: терминал контейнера
/// не может ввести его за пользователя.
pub(crate) fn root_method(client: &mut SshClient) -> Result<RootMethod, AppError> {
    method(client, true)
}

/// Почему команды от root сейчас недоступны.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum RootGap {
    /// Прав нет; ответ sudo.
    NeedsRoot(String),
    /// sudo просит пароль, а в подключении он не сохранён.
    PasswordMissing,
    /// sudo не принял сохранённый пароль.
    PasswordRejected,
}

impl From<RootGap> for AppError {
    /// Причина словами: для действий, у которых нет своего отказа на этот случай.
    fn from(gap: RootGap) -> Self {
        match gap {
            RootGap::NeedsRoot(said) => said.into(),
            RootGap::PasswordMissing => "This action needs sudo. Add a sudo password to the server connection, or use the terminal to authenticate interactively.".into(),
            RootGap::PasswordRejected => "The stored sudo password was rejected. Update it in the server connection settings.".into(),
        }
    }
}

/// Способ запускать команды от root или причина, по которой его нет.
type RootAnswer = Result<RootAccess, RootGap>;

/// Объясняет, почему sudo не принял пароль. Вывод принадлежит только sudo и
/// всегда на английском (`LC_ALL=C`), поэтому текст здесь можно разбирать.
/// Последние две фразы — из sudo-rs, который стоит в новых версиях Ubuntu.
fn password_refusal(output: &ExecOutput) -> RootGap {
    const REJECTIONS: [&str; 5] = [
        "sorry, try again",
        "no password was provided",
        "incorrect password",
        "authentication failed, try again",
        "incorrect authentication attempt",
    ];
    let said = format!("{}\n{}", output.stderr, output.stdout).to_ascii_lowercase();
    if REJECTIONS.iter().any(|phrase| said.contains(phrase)) {
        RootGap::PasswordRejected
    } else {
        RootGap::NeedsRoot(command_error(output))
    }
}

/// Находит способ запускать команды от root и проверяет пароль, если он нужен.
fn access(
    client: &mut SshClient,
    profile: &ServerProfile,
    store: &Store,
    cancellable: bool,
) -> Result<RootAnswer, AppError> {
    Ok(match method(client, cancellable)? {
        RootMethod::AlreadyRoot => Ok(RootAccess::AlreadyRoot),
        RootMethod::Passwordless => Ok(RootAccess::Passwordless),
        RootMethod::NeedsPassword => check_password(client, profile, store, cancellable)?,
    })
}

/// Проверяет сохранённый пароль sudo.
///
/// Это делает отдельная команда, во вводе которой больше ничего нет: неверный
/// пароль тратит одну попытку, а не три (sudo-rs тратит три и на пустой ввод),
/// и sudo не принимает за пароли строки скрипта. Билет sudo не нужен, поэтому
/// способ работает и при `timestamp_timeout=0`.
fn check_password(
    client: &mut SshClient,
    profile: &ServerProfile,
    store: &Store,
    cancellable: bool,
) -> Result<RootAnswer, AppError> {
    let Some(password) = store.get_secret(&profile.id, SecretKind::SudoPassword)? else {
        return Ok(Err(RootGap::PasswordMissing));
    };
    let limits = Limits {
        output: Some(64 * 1024),
        idle: COMMAND_TIMEOUT,
        cancellable,
    };
    let command = "env LC_ALL=C sudo -S -k -p '' -v";
    let checked = exec(
        client,
        command,
        Some(&password_input(&password, &[])),
        limits,
    )?;
    Ok(match checked.exit_code {
        0 => Ok(RootAccess::Password(password)),
        _ => Err(password_refusal(&checked)),
    })
}

/// sudo, который не ответил, — тоже причина, а не сбой чтения: раздел покажет
/// то, что видно без root. Отмена и вопросы приложения остаются ошибками.
fn answered(answer: Result<RootAnswer, AppError>) -> Result<RootAnswer, AppError> {
    match answer {
        Err(AppError::Message { message }) => Ok(Err(RootGap::NeedsRoot(message))),
        answer => answer,
    }
}

/// Способ запускать команды от root или причина, по которой его нет.
pub(crate) fn root_or_gap(
    client: &mut SshClient,
    profile: &ServerProfile,
    store: &Store,
) -> Result<RootAnswer, AppError> {
    answered(access(client, profile, store, true))
}

/// Выясняет, доступен ли root; `None` — доступен. Ошибка — сбой связи и
/// служебные вопросы приложения (мастер-пароль, отмена).
pub(crate) fn root_gap(
    client: &mut SshClient,
    profile: &ServerProfile,
    store: &Store,
) -> Result<Option<RootGap>, AppError> {
    match root_method(client)? {
        RootMethod::NeedsPassword => {
            Ok(answered(check_password(client, profile, store, true))?.err())
        }
        _ => Ok(None),
    }
}

/// Запускает команду от root один раз и возвращает её вывод и код как есть.
fn execute(
    client: &mut SshClient,
    profile: &ServerProfile,
    store: &Store,
    command: &str,
    payload: Option<&[u8]>,
    limits: Limits,
) -> Result<ExecOutput, AppError> {
    let access = access(client, profile, store, limits.cancellable)??;
    let (command, input) = access.wrap(command, payload);
    exec(
        client,
        &command,
        input.as_ref().map(|input| input.as_slice()),
        limits,
    )
}

/// Выполняет команду один раз: от root или от пользователя соединения. Чьи
/// права нужны, вызывающий выясняет заранее. Код выхода не считается ошибкой.
pub(crate) fn run_as(
    client: &mut SshClient,
    profile: &ServerProfile,
    store: &Store,
    as_root: bool,
    command: &str,
    max_output_bytes: Option<usize>,
    idle: Duration,
) -> Result<ExecOutput, AppError> {
    let limits = Limits {
        output: max_output_bytes.map(|limit| limit.saturating_add(1)),
        idle,
        cancellable: true,
    };
    if as_root {
        execute(client, profile, store, command, None, limits)
    } else {
        exec(client, command, None, limits)
    }
}

/// Возвращает stdout успешной команды, иначе — её ошибку.
pub(crate) fn successful(output: ExecOutput) -> Result<String, AppError> {
    match output.exit_code {
        0 => Ok(output.stdout),
        _ => Err(command_error(&output).into()),
    }
}

/// Выполняет команду от root и возвращает её stdout.
pub(crate) fn execute_privileged(
    client: &mut SshClient,
    profile: &ServerProfile,
    store: &Store,
    command: &str,
) -> Result<String, AppError> {
    run_as(client, profile, store, true, command, None, COMMAND_TIMEOUT).and_then(successful)
}

/// Команда, которая выполняет POSIX-скрипт из stdin.
fn script_command(arguments: &[&str]) -> String {
    posix_script_command("env LC_ALL=C sh -s", arguments)
}

/// Выполняет POSIX-скрипт от root и возвращает его stdout. Вывод сверх
/// `max_output_bytes` — ошибка.
pub(crate) fn execute_privileged_posix_script_bounded(
    client: &mut SshClient,
    profile: &ServerProfile,
    store: &Store,
    script: &str,
    arguments: &[&str],
    max_output_bytes: usize,
) -> Result<String, AppError> {
    let limits = Limits {
        output: Some(max_output_bytes.saturating_add(1)),
        idle: COMMAND_TIMEOUT,
        cancellable: true,
    };
    let output = execute(
        client,
        profile,
        store,
        &script_command(arguments),
        Some(script.as_bytes()),
        limits,
    )?;
    validate_script_output(output, max_output_bytes)
}

/// Выполняет POSIX-скрипт от root до конца, не обращая внимания на отмену:
/// так запускают шаг, который нельзя бросать на середине. Скрипт передаётся
/// через stdin.
///
/// Код выхода скрипта не считается ошибкой и возвращается вызывающему: по
/// нему скрипт сообщает исход. Ошибка — только отказ sudo и сбой связи.
pub(crate) fn run_root_script(
    client: &mut SshClient,
    profile: &ServerProfile,
    store: &Store,
    script: &str,
    arguments: &[&str],
    idle: Duration,
) -> Result<ExecOutput, AppError> {
    let limits = Limits {
        output: None,
        idle,
        cancellable: false,
    };
    execute(
        client,
        profile,
        store,
        &script_command(arguments),
        Some(script.as_bytes()),
        limits,
    )
}

/// Как `run_root_script`, но на stdin скрипту достаются `data`: так передают
/// то, чему нельзя быть среди аргументов.
pub(crate) fn run_root_script_with_data(
    client: &mut SshClient,
    profile: &ServerProfile,
    store: &Store,
    script: &str,
    arguments: &[&str],
    data: &[u8],
    idle: Duration,
) -> Result<ExecOutput, AppError> {
    let limits = Limits {
        output: None,
        idle,
        cancellable: false,
    };
    execute_script_with_data(client, profile, store, script, arguments, data, limits)
}

/// То же для работы, которая на сервере дойдёт до конца и без приложения:
/// отмена операции прекращает ожидание, но не скрипт. Терпит долгие паузы в
/// выводе.
pub(crate) fn await_root_script_with_data(
    client: &mut SshClient,
    profile: &ServerProfile,
    store: &Store,
    script: &str,
    arguments: &[&str],
    data: &[u8],
) -> Result<ExecOutput, AppError> {
    let limits = Limits {
        output: None,
        idle: LONG_COMMAND_TIMEOUT,
        cancellable: true,
    };
    execute_script_with_data(client, profile, store, script, arguments, data, limits)
}

/// Запускает скрипт от root и отдаёт ему `data` на stdin.
///
/// Скрипт стоит во вводе первым. `dd` забирает его побайтно: оболочка или
/// `head` прочли бы ввод блоками и съели бы начало данных. Текст скрипта в
/// команду не ставится: оболочка пользователя бывает csh, а она не понимает
/// перевод строки в кавычках.
fn execute_script_with_data(
    client: &mut SshClient,
    profile: &ServerProfile,
    store: &Store,
    script: &str,
    arguments: &[&str],
    data: &[u8],
    limits: Limits,
) -> Result<ExecOutput, AppError> {
    let loader = format!(
        "script=$(dd bs=1 count={} 2>/dev/null); eval \"$script\"",
        script.len()
    );
    let command = format!(
        "env LC_ALL=C sh -c {} script {}",
        quote_shell(&loader),
        quote_all(arguments)
    );
    let input = Zeroizing::new([script.as_bytes(), data].concat());
    execute(client, profile, store, &command, Some(&input), limits)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Ответ sudo с кодом 1.
    fn refused(stderr: &str) -> ExecOutput {
        ExecOutput {
            stdout: String::new(),
            stderr: stderr.to_string(),
            exit_code: 1,
        }
    }

    /// Строки, которые печатает профиль оболочки, ответу не мешают.
    #[test]
    fn the_probe_answer_is_the_last_line() {
        assert_eq!(parse_method("root\n"), Some(RootMethod::AlreadyRoot));
        assert_eq!(
            parse_method("Welcome\nsudo\n"),
            Some(RootMethod::Passwordless)
        );
        assert_eq!(parse_method("password"), Some(RootMethod::NeedsPassword));
        for junk in ["", "0\n", "root\nbye\n"] {
            assert_eq!(parse_method(junk), None, "{junk:?}");
        }
    }

    /// Неверный пароль отличается от запрета пользоваться sudo.
    #[test]
    fn a_wrong_password_is_told_from_a_missing_permission() {
        for text in [
            "Sorry, try again.\nsudo: no password was provided\nsudo: 1 incorrect password attempt",
            "sudo: 3 incorrect password attempts",
            "sudo: Authentication failed, try again.\n\nsudo-rs: Maximum 3 incorrect authentication attempts",
        ] {
            assert_eq!(password_refusal(&refused(text)), RootGap::PasswordRejected);
        }
        let denied = "Sorry, user bob may not run sudo on web.";
        assert_eq!(
            password_refusal(&refused(denied)),
            RootGap::NeedsRoot(denied.to_string())
        );
        let denied = "sudo-rs: I'm sorry bob. I'm afraid I can't do that";
        assert_eq!(
            password_refusal(&refused(denied)),
            RootGap::NeedsRoot(denied.to_string())
        );
    }

    /// sudo, который не ответил, становится причиной, а отмена — нет.
    #[test]
    fn a_silent_sudo_is_a_reason_and_a_cancellation_is_not() {
        let gap = answered(Err("no answer".into())).unwrap().err();
        assert_eq!(gap, Some(RootGap::NeedsRoot("no answer".to_string())));
        for decided in [AppError::CANCELLED, AppError::VAULT_LOCKED] {
            assert_eq!(answered(Err(decided.clone())).err(), Some(decided));
        }
        let missing = answered(Ok(Err(RootGap::PasswordMissing))).unwrap().err();
        assert_eq!(missing, Some(RootGap::PasswordMissing));
    }

    /// Пароль есть только в первой строке ввода; без пароля sudo его не
    /// получает вовсе.
    #[test]
    fn the_password_goes_only_to_sudo() {
        let access = RootAccess::Password(Zeroizing::new("s3cret".to_string()));
        let (command, input) = access.wrap("cat 'a b'", Some(b"data\n"));
        assert_eq!(command, "sudo -S -k -p '' sh -c 'cat '\\''a b'\\'''");
        assert_eq!(input.unwrap().as_slice(), b"s3cret\ndata\n");

        let (command, input) = RootAccess::Passwordless.wrap("id", None);
        assert_eq!(
            (command.as_str(), input.is_none()),
            ("sudo -n sh -c 'id'", true)
        );
        let (command, input) = RootAccess::AlreadyRoot.wrap("id", Some(b"x"));
        assert_eq!(
            (command.as_str(), input.unwrap().as_slice()),
            ("id", &b"x"[..])
        );
    }
}

/// Сквозные тесты через sudo на `sbx-alpine-fw`; серверы и запуск описаны в
/// `remote_write::live_tests`. Пользователи: `fwadmin` — sudo без пароля,
/// `fwpass` — с паролем и без билета (`timestamp_timeout=0`), `fwshell` — без
/// пароля разрешена только оболочка.
#[cfg(test)]
pub(crate) mod live_tests {
    use super::*;
    use crate::remote_write::live_tests::{firewall_server_turn, sh};

    pub(crate) const ADDRESS: &str = "127.0.0.1:2224";
    pub(crate) const PASSWORD: &str = "servmgrbox123";

    /// Соединение под пользователем с sudo и его профиль в хранилище.
    pub(crate) struct LiveAccount {
        pub client: SshClient,
        pub store: Store,
        pub profile: ServerProfile,
        dir: std::path::PathBuf,
    }

    impl LiveAccount {
        /// Входит под `user` и кладёт `sudo_password` в хранилище секретов.
        pub(crate) fn connect(user: &str, sudo_password: &str) -> Self {
            let client = SshClient::connect_for_tests(ADDRESS, user, PASSWORD)
                .expect("start the test servers: ./scripts/alpine-ssh-test-servers.sh up");
            let dir =
                std::env::temp_dir().join(format!("servmgrbox-test-{}", uuid::Uuid::new_v4()));
            let store = Store::open(&dir.join("servmgrbox.db"), &dir.join("vault.bin")).unwrap();
            store
                .unlock_credentials("master-password-for-tests")
                .unwrap();
            let draft = crate::storage::tests::server(serde_json::json!({
                "name": user, "host": "127.0.0.1", "username": user, "port": 2224,
                "sudoPassword": sudo_password,
            }));
            let profile = crate::storage::tests::save(&store, &draft);
            Self {
                client,
                store,
                profile,
                dir,
            }
        }

        /// Выполняет команду от root так же, как разделы приложения.
        fn root(&mut self, command: &str) -> Result<String, AppError> {
            execute_privileged(&mut self.client, &self.profile, &self.store, command)
        }

        /// Выполняет скрипт от root и возвращает исход.
        fn script(&mut self, script: &str) -> Result<ExecOutput, AppError> {
            run_root_script(
                &mut self.client,
                &self.profile,
                &self.store,
                script,
                &["a b"],
                COMMAND_TIMEOUT,
            )
        }
    }

    impl Drop for LiveAccount {
        /// Удаляет временное хранилище секретов.
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.dir);
        }
    }

    /// Соединение root с тем же сервером: готовит и проверяет его состояние.
    pub(crate) fn root_client() -> SshClient {
        SshClient::connect_for_tests(ADDRESS, "root", PASSWORD)
            .expect("start the test servers: ./scripts/alpine-ssh-test-servers.sh up")
    }

    /// Слова об отказе в выводе самой команды ничего не решают: ни при успехе,
    /// ни при ошибке с кодом 1.
    #[test]
    #[ignore = "needs the SSH test servers"]
    fn live_command_output_is_not_taken_for_a_sudo_refusal() {
        let _turn = firewall_server_turn();
        for user in ["fwadmin", "fwpass", "fwshell"] {
            let mut live = LiveAccount::connect(user, PASSWORD);
            let text = "3 incorrect password attempts";
            assert_eq!(live.root(&format!("echo '{text}'")).unwrap().trim(), text);
            let error = live
                .root(&format!("echo '{text}' >&2; exit 1"))
                .unwrap_err();
            assert_eq!(error, text.into(), "{user}");
            let ran = live.script(&format!("echo '{text}' >&2; exit 1")).unwrap();
            assert_eq!((ran.exit_code, ran.stderr.trim()), (1, text), "{user}");
            assert_eq!(live.root("id -u").unwrap().trim(), "0", "{user}");
        }
    }

    /// Данные доходят до команды целиком и без пароля, в том числе когда
    /// оболочка разрешена без пароля, а остальное с паролем.
    #[test]
    #[ignore = "needs the SSH test servers"]
    fn live_the_payload_arrives_without_the_password() {
        let _turn = firewall_server_turn();
        for user in ["fwadmin", "fwpass", "fwshell"] {
            let mut live = LiveAccount::connect(user, PASSWORD);
            // Скрипт длиннее блока, которым читают `head` и оболочка: иначе они
            // забрали бы с ним и начало данных.
            let script = format!("# {}\necho \"$1\"; cat", "x".repeat(20_000));
            let received = run_root_script_with_data(
                &mut live.client,
                &live.profile,
                &live.store,
                &script,
                &["a b"],
                b"one\ntwo\n",
                COMMAND_TIMEOUT,
            );
            assert_eq!(received.unwrap().stdout, "a b\none\ntwo\n", "{user}");
            let ran = live.script("id -u; printf '%s\\n' \"$1\"").unwrap();
            assert_eq!(ran.stdout, "0\na b\n", "{user}");
            assert_eq!(ran.stderr, "", "{user}");
        }
    }

    /// Пароль другого пользователя меняется и там, где sudo не запоминает ввод
    /// пароля: с новым паролем этот пользователь входит на сервер.
    #[test]
    #[ignore = "needs the SSH test servers"]
    fn live_a_user_password_is_changed_without_a_sudo_ticket() {
        let _turn = firewall_server_turn();
        let mut root = root_client();
        sh(
            &mut root,
            "deluser acct-pass 2>/dev/null; adduser -D acct-pass",
        );
        let mut live = LiveAccount::connect("fwpass", PASSWORD);
        let ran = run_root_script_with_data(
            &mut live.client,
            &live.profile,
            &live.store,
            "chpasswd",
            &[],
            b"acct-pass:new-password-1\n",
            COMMAND_TIMEOUT,
        );
        assert_eq!(ran.unwrap().exit_code, 0);
        let signed_in = SshClient::connect_for_tests(ADDRESS, "acct-pass", "new-password-1");
        sh(&mut root, "deluser --remove-home acct-pass");
        assert!(signed_in.is_ok());
    }

    /// Неверный пароль останавливает действие, и sudo записывает одну
    /// неудачную попытку, а не три.
    #[test]
    #[ignore = "needs the SSH test servers"]
    fn live_a_wrong_password_costs_one_attempt() {
        let _turn = firewall_server_turn();
        let mut root = root_client();
        sh(&mut root, "rm -f /tmp/sudo-ran; : > /var/log/sudo.log");
        let mut live = LiveAccount::connect("fwpass", "not-the-password");
        let error = live
            .script("touch /tmp/sudo-ran\ntrue\ntrue\ntrue\n")
            .err()
            .map(|error| error.to_string())
            .unwrap_or_default();
        assert!(error.contains("was rejected"), "{error:?}");
        let log = sh(&mut root, "tr -d '\\n' < /var/log/sudo.log");
        assert_eq!(log.matches("incorrect password").count(), 1, "{log}");
        assert!(log.contains("1 incorrect password attempt "), "{log}");
        assert_eq!(
            sh(&mut root, "ls /tmp/sudo-ran 2>/dev/null || echo no"),
            "no"
        );
    }
}
