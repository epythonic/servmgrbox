//! Файрвол сервера: UFW и firewalld.
//!
//! Включение файрвола может отрезать доступ по SSH, поэтому оно идёт в три
//! шага. Сначала строится план: порт текущего SSH-соединения и правило,
//! которое надо добавить. Затем скрипт `scripts/firewall_enable.sh` взводит
//! на сервере откат по сроку и включает файрвол. Наконец приложение открывает
//! новое SSH-соединение и по нему отменяет откат; если соединение не прошло,
//! файрвол выключается снова.
//!
//! Разбор вывода сервера написан чистыми функциями от строки, общение с
//! сервером спрятано за трейтом `Host`, чтобы исходы проверялись без SSH.

use crate::models::{
    FirewallActionResult, FirewallEnablePlan, FirewallSnapshot, ServerProfile, SshPortSource,
};
use crate::ssh::{
    command_error, execute_privileged, quote_shell, run_root_script, with_client, ExecOutput,
    SshClient,
};
use crate::storage::Store;
use std::net::IpAddr;
use std::time::Duration;

/// Скрипт включения с откатом; тот же файл проверяют сценарии в
/// `scripts/firewall/`.
const ENABLE_SCRIPT: &str = include_str!("scripts/firewall_enable.sh");

/// Через сколько секунд сервер сам выключит файрвол, если приложение не
/// подтвердит доступ. Срок должен вмещать все попытки нового соединения.
const ROLLBACK_SECONDS: u32 = 90;

/// Сколько раз приложение пробует открыть новое соединение после включения.
const VERIFY_ATTEMPTS: u32 = 3;

/// Пауза между попытками нового соединения.
const VERIFY_PAUSE: Duration = Duration::from_secs(3);

/// Сколько ждать молчащий скрипт включения: `systemctl enable --now` и
/// загрузка правил могут занять заметное время.
const SCRIPT_TIMEOUT: Duration = Duration::from_secs(60);

/// Определяет установленный файрвол. `sbin` добавлен в `PATH`: у обычного
/// пользователя его там может не быть, а `ufw` лежит именно в нём.
const DETECT: &str = "PATH=$PATH:/usr/sbin:/sbin; if command -v ufw >/dev/null 2>&1; then echo ufw; elif command -v firewall-cmd >/dev/null 2>&1; then echo firewalld; fi";

/// Поддерживаемый файрвол.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Provider {
    Ufw,
    Firewalld,
}

impl Provider {
    /// Имя, под которым файрвол знают скрипт и интерфейс.
    fn name(self) -> &'static str {
        match self {
            Self::Ufw => "ufw",
            Self::Firewalld => "firewalld",
        }
    }

    /// Разбирает ответ команды определения файрвола.
    fn parse(text: &str) -> Option<Self> {
        match text.trim() {
            "ufw" => Some(Self::Ufw),
            "firewalld" => Some(Self::Firewalld),
            _ => None,
        }
    }

    /// Команда, которой скрипт включения разрешит порт SSH. Показывается
    /// пользователю в плане и должна совпадать с `allow_ssh` в скрипте.
    fn allow_ssh_text(self, port: u16) -> String {
        match self {
            Self::Ufw => format!("ufw allow {port}/tcp"),
            Self::Firewalld => format!("firewall-offline-cmd --add-port={port}/tcp"),
        }
    }

    /// Команда выключения файрвола сейчас и при загрузке.
    fn disable_command(self) -> &'static str {
        match self {
            Self::Ufw => "ufw disable",
            Self::Firewalld => "systemctl disable --now firewalld",
        }
    }
}

/// Действие правила.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Effect {
    Allow,
    Deny,
}

/// Протокол правила.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Protocol {
    Tcp,
    Udp,
}

impl Protocol {
    /// Имя протокола в командах файрвола.
    fn name(self) -> &'static str {
        match self {
            Self::Tcp => "tcp",
            Self::Udp => "udp",
        }
    }
}

/// Адрес источника правила: один адрес или сеть с длиной префикса.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Source {
    address: IpAddr,
    prefix: Option<u8>,
}

impl Source {
    /// Разбирает `203.0.113.5`, `10.0.0.0/8`, `2001:db8::/32`. Адрес проходит
    /// настоящий разбор, а не проверку набора символов: в команду попадает
    /// только то, что получилось после разбора.
    fn parse(text: &str) -> Result<Self, String> {
        let invalid = || "Source must be an IP address or CIDR".to_string();
        let (address, prefix) = match text.trim().split_once('/') {
            Some((address, prefix)) => (address, Some(prefix)),
            None => (text.trim(), None),
        };
        let address: IpAddr = address.parse().map_err(|_| invalid())?;
        let limit = if address.is_ipv4() { 32 } else { 128 };
        let prefix = match prefix {
            Some(digits) if !digits.is_empty() && digits.bytes().all(|b| b.is_ascii_digit()) => {
                Some(
                    digits
                        .parse::<u8>()
                        .ok()
                        .filter(|bits| *bits <= limit)
                        .ok_or_else(invalid)?,
                )
            }
            Some(_) => return Err(invalid()),
            None => None,
        };
        Ok(Self { address, prefix })
    }

    /// Адрес в том виде, в каком он идёт в команду.
    fn text(&self) -> String {
        match self.prefix {
            Some(prefix) => format!("{}/{prefix}", self.address),
            None => self.address.to_string(),
        }
    }

    /// Семейство адреса для правила firewalld: без него правило с адресом
    /// источника отклоняется.
    fn family(&self) -> &'static str {
        if self.address.is_ipv4() {
            "ipv4"
        } else {
            "ipv6"
        }
    }
}

/// Правило для порта, которое просит поставить пользователь.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Rule {
    effect: Effect,
    port: u16,
    protocol: Protocol,
    source: Option<Source>,
    /// Пользователь отдельно подтвердил запрет на порт своего SSH-соединения.
    confirm_ssh_port: bool,
}

/// Разобранный запрос команды `firewall_action`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Request {
    /// Включить. `expected_ssh_port` — порт из плана, который видел
    /// пользователь: если порт соединения стал другим, включение отменяется.
    Enable {
        expected_ssh_port: Option<u16>,
    },
    Disable,
    Rule(Rule),
}

impl Request {
    /// Проверяет аргументы команды Tauri и собирает из них запрос. Ничего не
    /// выполняет: ошибка ввода возвращается до обращения к серверу.
    pub(crate) fn parse(
        action: &str,
        port: Option<u32>,
        protocol: Option<&str>,
        source: Option<&str>,
        expected_ssh_port: Option<u32>,
        confirm_ssh_port: bool,
    ) -> Result<Self, String> {
        let effect = match action {
            "enable" => {
                let expected_ssh_port = match expected_ssh_port {
                    Some(port) => Some(valid_port(port)?),
                    None => None,
                };
                return Ok(Self::Enable { expected_ssh_port });
            }
            "disable" => return Ok(Self::Disable),
            "allow" => Effect::Allow,
            "deny" => Effect::Deny,
            _ => return Err("Unsupported firewall action".to_string()),
        };
        let port = valid_port(port.unwrap_or(0))?;
        let protocol = match protocol.unwrap_or("tcp") {
            "tcp" => Protocol::Tcp,
            "udp" => Protocol::Udp,
            _ => return Err("Protocol must be TCP or UDP".to_string()),
        };
        let source = match source.map(str::trim).filter(|text| !text.is_empty()) {
            Some(text) => Some(Source::parse(text)?),
            None => None,
        };
        Ok(Self::Rule(Rule {
            effect,
            port,
            protocol,
            source,
            confirm_ssh_port,
        }))
    }
}

/// Проверяет, что число — номер порта.
fn valid_port(port: u32) -> Result<u16, String> {
    u16::try_from(port)
        .ok()
        .filter(|port| *port != 0)
        .ok_or_else(|| "Port must be between 1 and 65535".to_string())
}

/// Порт, на который сервер принял соединение: четвёртое поле переменной
/// `SSH_CONNECTION` («адрес клиента, порт клиента, адрес сервера, порт
/// сервера»). Любой другой вид строки порта не даёт.
fn ssh_port(ssh_connection: &str) -> Option<u16> {
    let fields: Vec<&str> = ssh_connection.split_whitespace().collect();
    let [_, _, _, port] = fields.as_slice() else {
        return None;
    };
    port.parse::<u16>().ok().filter(|port| *port != 0)
}

/// Разбирает `ufw status`: включён ли файрвол и строки его правил.
fn ufw_state(status: &str) -> (bool, Vec<String>) {
    let mut lines = status.lines();
    let enabled = lines
        .next()
        .is_some_and(|line| line.trim().eq_ignore_ascii_case("Status: active"));
    (enabled, rule_lines(lines))
}

/// Разбирает `firewall-cmd --state` и `--list-all`, напечатанные подряд.
fn firewalld_state(output: &str) -> (bool, Vec<String>) {
    let mut lines = output.lines();
    let enabled = lines.next().is_some_and(|line| line.trim() == "running");
    (enabled, rule_lines(lines))
}

/// Непустые строки вывода без пробелов по краям.
fn rule_lines<'a>(lines: impl Iterator<Item = &'a str>) -> Vec<String> {
    lines
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .map(str::to_string)
        .collect()
}

/// Называет ли запись портов (`22`, `22,80`, `1000:2000`) нужный порт.
/// Разделитель диапазона у UFW — двоеточие, у firewalld — дефис.
fn names_port(spec: &str, port: u16, range_separator: char) -> bool {
    spec.split(',')
        .any(|item| match item.split_once(range_separator) {
            Some((from, to)) => match (from.parse::<u16>(), to.parse::<u16>()) {
                (Ok(from), Ok(to)) => (from..=to).contains(&port),
                _ => false,
            },
            None => item.parse::<u16>() == Ok(port),
        })
}

/// Есть ли среди правил `ufw show added` разрешающее входящие соединения на
/// порт по TCP. Считаются только правила, которые называют порт: правило
/// «разрешить всё с адреса» порт не называет и за правило для SSH не
/// принимается. Адрес источника не сопоставляется с адресом клиента: хватает
/// ли правила нам, покажет проверка новым соединением.
fn ufw_allows_port(show_added: &str, port: u16) -> bool {
    show_added.lines().any(|line| {
        let mut tokens: Vec<&str> = line.split_whitespace().collect();
        if tokens.first() != Some(&"ufw") {
            return false;
        }
        // Текст комментария к правилу в разбор не идёт.
        if let Some(comment) = tokens.iter().position(|token| *token == "comment") {
            tokens.truncate(comment);
        }
        if !matches!(tokens.get(1), Some(&"allow") | Some(&"limit")) {
            return false;
        }
        let rest = &tokens[2..];
        if rest.first() == Some(&"out") {
            return false;
        }
        let keyword = |name: &str| rest.iter().position(|token| *token == name);
        let value_after = |index: usize| rest.get(index + 1).copied();
        if keyword("from").is_none() && keyword("to").is_none() && keyword("proto").is_none() {
            // Короткая запись: `allow 22/tcp`, `allow in 22`, `limit OpenSSH`.
            let Some(spec) = rest.iter().find(|token| **token != "in") else {
                return false;
            };
            let (ports, protocol) = match spec.split_once('/') {
                Some((ports, protocol)) => (ports, Some(protocol)),
                None => (*spec, None),
            };
            return protocol != Some("udp")
                && (names_port(ports, port, ':') || is_ssh_profile(ports, port));
        }
        // Полная запись: порт назначения стоит после `to`.
        if keyword("proto").and_then(value_after) == Some("udp") {
            return false;
        }
        let Some(to) = keyword("to") else {
            return false;
        };
        let destination = &rest[to + 1..];
        let after = |name: &str| {
            destination
                .iter()
                .position(|token| *token == name)
                .and_then(|index| destination.get(index + 1))
                .copied()
        };
        after("port").is_some_and(|ports| names_port(ports, port, ':'))
            || after("app").is_some_and(|app| is_ssh_profile(app, port))
    })
}

/// Профиль приложения UFW для sshd: он открывает порт 22.
fn is_ssh_profile(name: &str, port: u16) -> bool {
    port == 22 && name.eq_ignore_ascii_case("OpenSSH")
}

/// Разрешает ли зона firewalld входящие соединения на порт по TCP: через
/// службу `ssh` (порт 22) или через список портов. Вход — вывод `--list-all`.
fn firewalld_allows_port(list_all: &str, port: u16) -> bool {
    list_all.lines().any(|line| {
        let Some((name, values)) = line.trim().split_once(':') else {
            return false;
        };
        match name {
            "services" => port == 22 && values.split_whitespace().any(|item| item == "ssh"),
            "ports" => values.split_whitespace().any(|item| {
                item.split_once('/').is_some_and(|(ports, protocol)| {
                    protocol == "tcp" && names_port(ports, port, '-')
                })
            }),
            _ => false,
        }
    })
}

/// Строит команду, которая ставит правило. Все значения к этому моменту
/// разобраны в числа и адреса; адрес всё равно идёт через `quote_shell`.
fn rule_command(provider: Provider, rule: &Rule) -> String {
    let port = rule.port;
    let protocol = rule.protocol.name();
    match (provider, &rule.source) {
        (Provider::Ufw, source) => {
            let effect = match rule.effect {
                Effect::Allow => "allow",
                Effect::Deny => "deny",
            };
            match source {
                Some(source) => format!(
                    "ufw {effect} from {} to any port {port} proto {protocol}",
                    quote_shell(&source.text())
                ),
                None => format!("ufw {effect} {port}/{protocol}"),
            }
        }
        (Provider::Firewalld, Some(source)) => {
            let verdict = match rule.effect {
                Effect::Allow => "accept",
                Effect::Deny => "drop",
            };
            let rich = format!(
                "rule family=\"{}\" source address=\"{}\" port port=\"{port}\" protocol=\"{protocol}\" {verdict}",
                source.family(),
                source.text()
            );
            format!(
                "firewall-cmd --permanent --add-rich-rule={} && firewall-cmd --reload",
                quote_shell(&rich)
            )
        }
        (Provider::Firewalld, None) => {
            // Без адреса источника firewalld не запрещает порт, а перестаёт
            // его разрешать: зона по умолчанию отклоняет всё неразрешённое.
            let verb = match rule.effect {
                Effect::Allow => "add",
                Effect::Deny => "remove",
            };
            format!(
                "firewall-cmd --permanent --{verb}-port={port}/{protocol} && firewall-cmd --reload"
            )
        }
    }
}

/// Проверяет, что путь из ответа скрипта похож на каталог отката. Вывод
/// сервера — недоверенные данные, а путь вернётся в команду от root.
fn valid_rollback_dir(path: &str) -> bool {
    ["/run/servmgrbox-firewall-", "/tmp/servmgrbox-firewall-"]
        .iter()
        .filter_map(|prefix| path.strip_prefix(prefix))
        .any(|suffix| suffix.len() == 6 && suffix.bytes().all(|b| b.is_ascii_alphanumeric()))
}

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
    /// Запускает скрипт включения от root по текущему соединению. Скрипт
    /// доводится до конца, отмена операции его не прерывает.
    fn script(&mut self, arguments: &[&str]) -> Result<ExecOutput, String>;
    /// Открывает новое SSH-соединение тем же путём, что и обычное
    /// подключение, и запускает скрипт включения по нему. Ошибка, если
    /// соединение не открылось.
    fn script_on_new_connection(&mut self, arguments: &[&str]) -> Result<ExecOutput, String>;
    /// Порт из профиля сервера: запасной ответ на вопрос о порте SSH.
    fn profile_port(&self) -> u16;
    /// Отмечает, что дальше идёт изменение, исход которого надо сообщить
    /// даже после отмены операции.
    fn begin_commit(&mut self);
    /// Ждёт перед следующей попыткой соединения.
    fn pause(&mut self, duration: Duration);
}

/// Настоящий сервер: текущее соединение, профиль и хранилище секретов.
struct SshHost<'a> {
    client: &'a mut SshClient,
    profile: &'a ServerProfile,
    store: &'a Store,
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

/// Узнаёт, какой файрвол установлен. Команда обёрнута в `sh -c`: оболочка
/// входа пользователя может не понимать синтаксис POSIX.
fn detect(host: &mut dyn Host) -> Result<Option<Provider>, String> {
    let output = host.exec(&format!("sh -c {}", quote_shell(DETECT)))?;
    if output.exit_code != 0 {
        return Err(command_error(&output));
    }
    Ok(Provider::parse(&output.stdout))
}

/// Как `detect`, но отсутствие файрвола — ошибка.
fn require_provider(host: &mut dyn Host) -> Result<Provider, String> {
    detect(host)?.ok_or_else(|| "Neither UFW nor firewalld is installed".to_string())
}

/// Порт текущего SSH-соединения на стороне сервера. Он может отличаться от
/// порта в профиле, если перед сервером стоит проброс. `printenv` выбран
/// потому, что работает одинаково в любой оболочке входа.
fn current_ssh_port(host: &mut dyn Host) -> Result<(u16, SshPortSource), String> {
    let output = host.exec("printenv SSH_CONNECTION")?;
    Ok(match ssh_port(&output.stdout) {
        Some(port) => (port, SshPortSource::Connection),
        None => (host.profile_port(), SshPortSource::Profile),
    })
}

/// Читает состояние файрвола для экрана.
fn read_snapshot(host: &mut dyn Host) -> Result<FirewallSnapshot, String> {
    let Some(provider) = detect(host)? else {
        return Ok(FirewallSnapshot {
            provider: None,
            enabled: false,
            rules: vec![],
        });
    };
    let (enabled, rules) =
        match provider {
            Provider::Ufw => ufw_state(&host.root("LC_ALL=C ufw status numbered")?),
            // От имени обычного пользователя firewalld может не ответить вовсе, и
            // работающий файрвол выглядел бы выключенным. `true` в конце нужен
            // потому, что у остановленного firewalld код выхода ненулевой.
            Provider::Firewalld => firewalld_state(&host.root(
                "firewall-cmd --state 2>/dev/null; firewall-cmd --list-all 2>/dev/null; true",
            )?),
        };
    Ok(FirewallSnapshot {
        provider: Some(provider.name().to_string()),
        enabled,
        rules,
    })
}

/// Строит план включения: порт SSH и правило, которого не хватает. На
/// сервере ничего не меняет.
fn plan(host: &mut dyn Host) -> Result<(Provider, FirewallEnablePlan), String> {
    let provider = require_provider(host)?;
    let (ssh_port, ssh_port_source) = current_ssh_port(host)?;
    let rule_exists = match provider {
        Provider::Ufw => ufw_allows_port(&host.root("LC_ALL=C ufw show added")?, ssh_port),
        // firewalld до включения не запущен, поэтому читается его постоянная
        // конфигурация. Если её не прочитать, включение не начинается: иначе
        // пришлось бы добавлять правило вслепую.
        Provider::Firewalld => firewalld_allows_port(
            &host.root("LC_ALL=C firewall-offline-cmd --list-all")?,
            ssh_port,
        ),
    };
    Ok((
        provider,
        FirewallEnablePlan {
            provider: provider.name().to_string(),
            ssh_port,
            ssh_port_source,
            rule_exists,
            rule_to_add: (!rule_exists).then(|| provider.allow_ssh_text(ssh_port)),
            rollback_seconds: ROLLBACK_SECONDS,
        },
    ))
}

/// Включает файрвол и проверяет, что доступ по SSH сохранился.
fn enable(
    host: &mut dyn Host,
    expected_ssh_port: Option<u16>,
) -> Result<FirewallActionResult, String> {
    // План строится заново: между показом и подтверждением правила и само
    // соединение могли измениться.
    let (provider, plan) = plan(host)?;
    if let Some(expected) = expected_ssh_port.filter(|expected| *expected != plan.ssh_port) {
        return Err(format!(
            "The SSH port of this connection is {} now, not {expected}. Nothing was changed: review the plan again.",
            plan.ssh_port
        ));
    }
    let port = plan.ssh_port.to_string();
    let seconds = ROLLBACK_SECONDS.to_string();
    let add = if plan.rule_exists { "no" } else { "yes" };
    host.begin_commit();
    let output = match host.script(&["enable", provider.name(), &port, add, &seconds]) {
        Ok(output) => output,
        // Связь оборвалась, пока скрипт работал. Включился ли файрвол,
        // неизвестно; если включился, откат взведён.
        Err(error) => {
            return Ok(FirewallActionResult::Unverified {
                reason: error,
                rollback_seconds: ROLLBACK_SECONDS,
            });
        }
    };
    let answer = output.stdout.trim();
    match output.exit_code {
        0 if answer == "already" => Ok(FirewallActionResult::AlreadyEnabled),
        0 => match answer
            .strip_prefix("armed ")
            .filter(|dir| valid_rollback_dir(dir))
        {
            Some(dir) => Ok(verify(host, provider, dir)),
            None => Ok(FirewallActionResult::Unverified {
                reason: "The server gave an unexpected answer after enabling the firewall"
                    .to_string(),
                rollback_seconds: ROLLBACK_SECONDS,
            }),
        },
        12 | 16 => Err(format!(
            "The firewall was not enabled. {}",
            output.stderr.trim()
        )),
        // Так завершаются sudo и оболочка, когда скрипт не запустился; сам
        // скрипт этих кодов не возвращает.
        1 | 126 | 127 => Err(format!(
            "The firewall script could not be started, nothing was changed. {}",
            output.stderr.trim()
        )),
        status => Ok(FirewallActionResult::Unverified {
            reason: format!("The enabling script stopped with status {status}"),
            rollback_seconds: ROLLBACK_SECONDS,
        }),
    }
}

/// Подтверждает включение по новому соединению; если оно не проходит,
/// выключает файрвол по прежнему.
fn verify(host: &mut dyn Host, provider: Provider, dir: &str) -> FirewallActionResult {
    let mut reason = String::new();
    for attempt in 0..VERIFY_ATTEMPTS {
        if attempt > 0 {
            host.pause(VERIFY_PAUSE);
        }
        match host.script_on_new_connection(&["confirm", dir]) {
            Ok(output) if output.exit_code == 0 && output.stdout.trim() == "confirmed" => {
                return FirewallActionResult::Done;
            }
            // Срок вышел раньше подтверждения: сервер уже выключил файрвол.
            Ok(output) if output.exit_code == 10 => {
                return FirewallActionResult::RolledBack {
                    reason: "Access could not be confirmed before the deadline".to_string(),
                };
            }
            // Соединение прошло, но скрипт ответил непонятно. Повтор ничего
            // не даст; файрвол выключается ниже.
            Ok(output) => {
                reason = format!(
                    "The confirmation stopped with status {}: {}",
                    output.exit_code,
                    output.stderr.trim()
                );
                break;
            }
            Err(error) => reason = error,
        }
    }
    match host.script(&["rollback", dir, provider.name()]) {
        Ok(output) if output.exit_code == 0 && output.stdout.trim() == "rolled-back" => {
            FirewallActionResult::RolledBack { reason }
        }
        _ => FirewallActionResult::Unverified {
            reason,
            rollback_seconds: ROLLBACK_SECONDS,
        },
    }
}

/// Ставит правило для порта. Запрет на порт текущего SSH-соединения без
/// отдельного подтверждения не выполняется.
fn apply_rule(host: &mut dyn Host, rule: &Rule) -> Result<FirewallActionResult, String> {
    let provider = require_provider(host)?;
    if rule.effect == Effect::Deny && rule.protocol == Protocol::Tcp && !rule.confirm_ssh_port {
        let (ssh_port, _) = current_ssh_port(host)?;
        if rule.port == ssh_port {
            return Ok(FirewallActionResult::SshPortAtRisk { port: ssh_port });
        }
    }
    host.begin_commit();
    host.change(&rule_command(provider, rule))?;
    Ok(FirewallActionResult::Done)
}

/// Выполняет разобранный запрос.
fn act(host: &mut dyn Host, request: &Request) -> Result<FirewallActionResult, String> {
    match request {
        Request::Enable { expected_ssh_port } => enable(host, *expected_ssh_port),
        Request::Disable => {
            let provider = require_provider(host)?;
            host.begin_commit();
            host.change(provider.disable_command())?;
            Ok(FirewallActionResult::Done)
        }
        Request::Rule(rule) => apply_rule(host, rule),
    }
}

/// Состояние файрвола сервера: какой установлен, включён ли, его правила.
/// Для UFW нужен root.
pub fn snapshot(
    store: &Store,
    server_id: &str,
    operation_id: Option<&str>,
) -> Result<FirewallSnapshot, String> {
    with_client(store, server_id, operation_id, |client, profile| {
        read_snapshot(&mut SshHost {
            client,
            profile,
            store,
        })
    })
}

/// План включения файрвола для показа пользователю. Нужен root, на сервере
/// ничего не меняет.
pub fn enable_plan(
    store: &Store,
    server_id: &str,
    operation_id: Option<&str>,
) -> Result<FirewallEnablePlan, String> {
    with_client(store, server_id, operation_id, |client, profile| {
        plan(&mut SshHost {
            client,
            profile,
            store,
        })
        .map(|(_, plan)| plan)
    })
}

/// Включает или выключает файрвол либо ставит правило. Нужен root.
///
/// Включение взводит на сервере откат по сроку и подтверждает доступ новым
/// SSH-соединением; исход может быть «выключен снова» или «не подтверждён».
/// После начала изменения отмена операции результат не скрывает.
pub fn action(
    store: &Store,
    server_id: &str,
    request: &Request,
    operation_id: Option<&str>,
) -> Result<FirewallActionResult, String> {
    with_client(store, server_id, operation_id, |client, profile| {
        act(
            &mut SshHost {
                client,
                profile,
                store,
            },
            request,
        )
    })
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use std::collections::VecDeque;

    /// Подставной сервер: отвечает заготовленным выводом и записывает, что у
    /// него просили.
    #[derive(Default)]
    struct Fake {
        calls: Vec<String>,
        provider: &'static str,
        ssh_connection: &'static str,
        show_added: &'static str,
        /// Ответы скрипта по текущему соединению, по порядку.
        scripts: VecDeque<Result<ExecOutput, String>>,
        /// Ответы скрипта по новому соединению, по порядку.
        fresh: VecDeque<Result<ExecOutput, String>>,
        /// Ошибка, которой отвечает любая команда от root.
        root_error: Option<&'static str>,
        committed: bool,
    }

    /// Вывод команды с заданным кодом выхода.
    fn output(exit_code: i32, stdout: &str, stderr: &str) -> ExecOutput {
        ExecOutput {
            stdout: stdout.to_string(),
            stderr: stderr.to_string(),
            exit_code,
        }
    }

    impl Fake {
        /// Сервер с UFW, соединение принято на порту 2222, правил нет.
        fn ufw() -> Self {
            Self {
                provider: "ufw",
                ssh_connection: "198.51.100.7 51000 192.0.2.10 2222",
                show_added: "Added user rules (see 'ufw status' for running firewall):\n(None)\n",
                ..Self::default()
            }
        }

        /// Вызовы, начинающиеся с заданного слова.
        fn calls_of(&self, kind: &str) -> Vec<&str> {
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

    const DIR: &str = "/run/servmgrbox-firewall-Ab12Cd";

    /// Ответ скрипта «включён, откат взведён».
    fn armed() -> Result<ExecOutput, String> {
        Ok(output(0, &format!("armed {DIR}\n"), ""))
    }

    /// Порт берётся из четвёртого поля `SSH_CONNECTION`, и только из строки
    /// правильного вида.
    #[test]
    fn the_ssh_port_is_the_server_side_of_the_connection() {
        assert_eq!(ssh_port("198.51.100.7 51000 192.0.2.10 2222\n"), Some(2222));
        assert_eq!(ssh_port("2001:db8::7 51000 2001:db8::10 22"), Some(22));
        assert_eq!(ssh_port(""), None);
        assert_eq!(ssh_port("198.51.100.7 51000 192.0.2.10"), None);
        assert_eq!(ssh_port("a b c d e"), None);
        assert_eq!(ssh_port("a b c 0"), None);
        assert_eq!(ssh_port("a b c 70000"), None);
        assert_eq!(ssh_port("a b c ssh"), None);
    }

    /// Состояние UFW читается по первой строке, правила — по остальным.
    #[test]
    fn ufw_status_gives_the_state_and_the_rules() {
        let active = "Status: active\n\n     To                         Action      From\n     --                         ------      ----\n[ 1] 22/tcp                     ALLOW IN    Anywhere\n";
        let (enabled, rules) = ufw_state(active);
        assert!(enabled);
        assert_eq!(rules.len(), 3);
        assert_eq!(
            rules[2],
            "[ 1] 22/tcp                     ALLOW IN    Anywhere"
        );
        assert_eq!(ufw_state("Status: inactive\n"), (false, vec![]));
        assert_eq!(ufw_state(""), (false, vec![]));
        assert!(!ufw_state("ERROR: You need to be root\n").0);
    }

    /// firewalld включён, только если первая строка — `running`.
    #[test]
    fn firewalld_state_needs_the_word_running() {
        let (enabled, rules) = firewalld_state("running\npublic (active)\n  services: ssh\n");
        assert!(enabled);
        assert_eq!(rules, ["public (active)", "services: ssh"]);
        assert!(!firewalld_state("not running\n").0);
        assert!(!firewalld_state("").0);
    }

    /// Правило для порта SSH узнаётся в короткой и полной записи UFW.
    #[test]
    fn an_ufw_rule_that_names_the_port_counts_as_a_rule_for_ssh() {
        let allows =
            |rule: &str, port| ufw_allows_port(&format!("Added user rules:\n{rule}\n"), port);
        assert!(allows("ufw allow 22", 22));
        assert!(allows("ufw allow 22/tcp", 22));
        assert!(allows("ufw limit 22/tcp", 22));
        assert!(allows("ufw allow in 22/tcp", 22));
        assert!(allows("ufw allow 22,80/tcp", 22));
        assert!(allows("ufw allow 2000:3000/tcp", 2222));
        assert!(allows("ufw allow OpenSSH", 22));
        assert!(allows(
            "ufw allow from 203.0.113.5 to any port 2222 proto tcp",
            2222
        ));
        assert!(allows("ufw allow from 203.0.113.5 to any port 2222", 2222));
        assert!(allows("ufw limit in on eth0 to any port 22 proto tcp", 22));
        assert!(allows("ufw allow from 10.0.0.0/8 to any app OpenSSH", 22));
        assert!(allows("ufw allow 22/tcp comment 'deny everything'", 22));
    }

    /// Правила для другого порта, протокола или направления за правило для
    /// SSH не принимаются, как и текст комментария.
    #[test]
    fn other_ufw_rules_do_not_count_as_a_rule_for_ssh() {
        let allows =
            |rule: &str, port| ufw_allows_port(&format!("Added user rules:\n{rule}\n"), port);
        assert!(!allows("(None)", 22));
        assert!(!allows("ufw deny 22/tcp", 22));
        assert!(!allows("ufw reject 22", 22));
        assert!(!allows("ufw allow 22/udp", 22));
        assert!(!allows("ufw allow 80/tcp", 22));
        assert!(!allows("ufw allow 2222/tcp", 22));
        assert!(!allows("ufw allow OpenSSH", 2222));
        assert!(!allows("ufw allow out 22/tcp", 22));
        assert!(!allows("ufw allow from 203.0.113.5", 22));
        assert!(!allows("ufw allow from 203.0.113.5 port 22 to any", 22));
        assert!(!allows("ufw allow from any to any port 22 proto udp", 22));
        assert!(!allows("ufw allow proto udp to any port 22", 22));
        assert!(!allows("ufw allow 80/tcp comment 'to any port 22'", 22));
        assert!(!allows("ufw allow 20:21/tcp", 22));
        assert!(!allows("allow 22/tcp", 22));
    }

    /// firewalld: служба `ssh` открывает порт 22, список портов — названные.
    #[test]
    fn a_firewalld_zone_allows_ssh_by_service_or_by_port() {
        let zone = "public\n  target: default\n  services: dhcpv6-client ssh\n  ports: 8443/tcp 2222/tcp 6000-6010/tcp 53/udp\n  rich rules:\n";
        assert!(firewalld_allows_port(zone, 22));
        assert!(firewalld_allows_port(zone, 2222));
        assert!(firewalld_allows_port(zone, 6005));
        assert!(!firewalld_allows_port(zone, 53));
        assert!(!firewalld_allows_port(zone, 2022));
        assert!(!firewalld_allows_port(
            "public\n  services: http\n  ports: \n",
            22
        ));
        assert!(!firewalld_allows_port("", 22));
    }

    /// Адрес источника проходит настоящий разбор; всё остальное отклоняется.
    #[test]
    fn a_source_is_an_address_or_a_network() {
        assert_eq!(
            Source::parse(" 203.0.113.5 ").unwrap().text(),
            "203.0.113.5"
        );
        assert_eq!(Source::parse("10.0.0.0/8").unwrap().text(), "10.0.0.0/8");
        assert_eq!(
            Source::parse("2001:DB8::/32").unwrap().text(),
            "2001:db8::/32"
        );
        assert_eq!(Source::parse("2001:db8::1").unwrap().family(), "ipv6");
        assert_eq!(Source::parse("10.0.0.1").unwrap().family(), "ipv4");
        for bad in [
            "",
            "10.0.0.0/33",
            "2001:db8::/129",
            "10.0.0.0/",
            "10.0.0.0/8/8",
            "10.0.0/8",
            "abc",
            "10.0.0.1; reboot",
            "10.0.0.1/+8",
            "1.2.3.4' accept",
        ] {
            assert!(Source::parse(bad).is_err(), "{bad}");
        }
    }

    /// Правило для порта без адреса источника.
    fn rule(effect: Effect, port: u16, protocol: Protocol) -> Rule {
        Rule {
            effect,
            port,
            protocol,
            source: None,
            confirm_ssh_port: false,
        }
    }

    /// Команды правил для UFW и firewalld; правило firewalld с адресом
    /// источника называет семейство адреса.
    #[test]
    fn rule_commands_are_built_from_parsed_values() {
        let plain = rule(Effect::Allow, 8080, Protocol::Tcp);
        let v4 = Rule {
            source: Some(Source::parse("203.0.113.0/24").unwrap()),
            ..rule(Effect::Deny, 53, Protocol::Udp)
        };
        let v6 = Rule {
            source: Some(Source::parse("2001:db8::1").unwrap()),
            ..rule(Effect::Allow, 443, Protocol::Tcp)
        };
        assert_eq!(rule_command(Provider::Ufw, &plain), "ufw allow 8080/tcp");
        assert_eq!(
            rule_command(Provider::Ufw, &v4),
            "ufw deny from '203.0.113.0/24' to any port 53 proto udp"
        );
        assert_eq!(
            rule_command(Provider::Firewalld, &plain),
            "firewall-cmd --permanent --add-port=8080/tcp && firewall-cmd --reload"
        );
        assert_eq!(
            rule_command(
                Provider::Firewalld,
                &rule(Effect::Deny, 8080, Protocol::Tcp)
            ),
            "firewall-cmd --permanent --remove-port=8080/tcp && firewall-cmd --reload"
        );
        assert_eq!(
            rule_command(Provider::Firewalld, &v4),
            "firewall-cmd --permanent --add-rich-rule='rule family=\"ipv4\" source address=\"203.0.113.0/24\" port port=\"53\" protocol=\"udp\" drop' && firewall-cmd --reload"
        );
        assert_eq!(
            rule_command(Provider::Firewalld, &v6),
            "firewall-cmd --permanent --add-rich-rule='rule family=\"ipv6\" source address=\"2001:db8::1\" port port=\"443\" protocol=\"tcp\" accept' && firewall-cmd --reload"
        );
    }

    /// Аргументы команды проверяются до обращения к серверу.
    #[test]
    fn a_request_is_checked_before_anything_is_sent() {
        let parse = |action, port, protocol, source| {
            Request::parse(action, port, protocol, source, None, false)
        };
        assert_eq!(parse("disable", None, None, None), Ok(Request::Disable));
        assert_eq!(
            Request::parse("enable", None, None, None, Some(2222), false),
            Ok(Request::Enable {
                expected_ssh_port: Some(2222)
            })
        );
        assert_eq!(
            parse("allow", Some(80), None, Some("  ")),
            Ok(Request::Rule(rule(Effect::Allow, 80, Protocol::Tcp)))
        );
        assert_eq!(
            parse("deny", Some(53), Some("udp"), None),
            Ok(Request::Rule(rule(Effect::Deny, 53, Protocol::Udp)))
        );
        assert!(parse("reload", None, None, None).is_err());
        assert!(parse("allow", None, None, None).is_err());
        assert!(parse("allow", Some(0), None, None).is_err());
        assert!(parse("allow", Some(65536), None, None).is_err());
        assert!(parse("allow", Some(80), Some("icmp"), None).is_err());
        assert!(parse("allow", Some(80), None, Some("example.com")).is_err());
        assert!(Request::parse("enable", None, None, None, Some(0), false).is_err());
    }

    /// Каталог отката принимается только того вида, какой создаёт скрипт.
    #[test]
    fn only_a_rollback_directory_of_the_script_is_accepted() {
        assert!(valid_rollback_dir("/run/servmgrbox-firewall-Ab12Cd"));
        assert!(valid_rollback_dir("/tmp/servmgrbox-firewall-zzzzzz"));
        for bad in [
            "/etc",
            "/run/servmgrbox-firewall-",
            "/run/servmgrbox-firewall-Ab12C",
            "/run/servmgrbox-firewall-Ab12Cd/..",
            "/run/servmgrbox-firewall-Ab 2Cd",
            "/var/servmgrbox-firewall-Ab12Cd",
            "/run/servmgrbox-firewall-Ab12C;",
        ] {
            assert!(!valid_rollback_dir(bad), "{bad}");
        }
    }

    /// План называет порт соединения и правило, которого не хватает.
    #[test]
    fn the_plan_names_the_port_of_the_connection_and_the_missing_rule() {
        let mut host = Fake::ufw();
        let (provider, plan) = plan(&mut host).unwrap();
        assert_eq!(provider, Provider::Ufw);
        assert_eq!(plan.ssh_port, 2222);
        assert_eq!(plan.ssh_port_source, SshPortSource::Connection);
        assert!(!plan.rule_exists);
        assert_eq!(plan.rule_to_add.as_deref(), Some("ufw allow 2222/tcp"));
        assert!(host.calls_of("script").is_empty());
        assert!(!host.committed);
    }

    /// Существующее правило для порта в плане отмечено, новое не предлагается.
    #[test]
    fn the_plan_adds_nothing_when_a_rule_for_the_port_exists() {
        let mut host = Fake {
            show_added:
                "Added user rules:\nufw allow from 203.0.113.5 to any port 2222 proto tcp\n",
            ..Fake::ufw()
        };
        let (_, plan) = plan(&mut host).unwrap();
        assert!(plan.rule_exists);
        assert_eq!(plan.rule_to_add, None);
    }

    /// Если сервер не сообщил порт соединения, берётся порт из профиля, и
    /// план говорит, что это предположение.
    #[test]
    fn the_plan_falls_back_to_the_profile_port() {
        let mut host = Fake {
            ssh_connection: "",
            ..Fake::ufw()
        };
        let (_, plan) = plan(&mut host).unwrap();
        assert_eq!(plan.ssh_port, 22);
        assert_eq!(plan.ssh_port_source, SshPortSource::Profile);
    }

    /// Без файрвола плана нет.
    #[test]
    fn there_is_no_plan_without_a_firewall() {
        let mut host = Fake {
            provider: "",
            ..Fake::ufw()
        };
        assert!(plan(&mut host)
            .unwrap_err()
            .contains("Neither UFW nor firewalld"));
    }

    /// Включение: скрипт взводит откат, новое соединение его отменяет.
    #[test]
    fn enabling_is_done_once_a_new_connection_confirms_it() {
        let mut host = Fake::ufw();
        host.scripts.push_back(armed());
        host.fresh.push_back(Ok(output(0, "confirmed\n", "")));
        let result = enable(&mut host, Some(2222)).unwrap();
        assert_eq!(result, FirewallActionResult::Done);
        assert_eq!(host.calls_of("script"), ["script enable ufw 2222 yes 90"]);
        assert_eq!(host.calls_of("fresh"), [format!("fresh confirm {DIR}")]);
        assert!(host.committed);
    }

    /// Существующее правило не расширяется: скрипту сказано ничего не добавлять.
    #[test]
    fn enabling_does_not_add_a_rule_next_to_an_existing_one() {
        let mut host = Fake {
            show_added: "Added user rules:\nufw limit 2222/tcp\n",
            ..Fake::ufw()
        };
        host.scripts.push_back(armed());
        host.fresh.push_back(Ok(output(0, "confirmed\n", "")));
        enable(&mut host, None).unwrap();
        assert_eq!(host.calls_of("script"), ["script enable ufw 2222 no 90"]);
    }

    /// Файрвол, который уже включён, не трогается и не проверяется.
    #[test]
    fn a_firewall_that_is_already_on_needs_no_confirmation() {
        let mut host = Fake::ufw();
        host.scripts.push_back(Ok(output(0, "already\n", "")));
        assert_eq!(
            enable(&mut host, None).unwrap(),
            FirewallActionResult::AlreadyEnabled
        );
        assert!(host.calls_of("fresh").is_empty());
    }

    /// Порт соединения изменился после показа плана: включение не начинается.
    #[test]
    fn enabling_stops_when_the_ssh_port_is_not_the_one_in_the_plan() {
        let mut host = Fake::ufw();
        let error = enable(&mut host, Some(22)).unwrap_err();
        assert!(
            error.contains("2222") && error.contains("Nothing was changed"),
            "{error}"
        );
        assert!(host.calls_of("script").is_empty());
        assert!(!host.committed);
    }

    /// Новое соединение не проходит: после трёх попыток файрвол выключается
    /// по прежнему соединению, причина названа.
    #[test]
    fn enabling_is_rolled_back_when_no_new_connection_gets_through() {
        let mut host = Fake::ufw();
        host.scripts.push_back(armed());
        host.scripts.push_back(Ok(output(0, "rolled-back\n", "")));
        let result = enable(&mut host, None).unwrap();
        assert_eq!(
            result,
            FirewallActionResult::RolledBack {
                reason: "connection refused".to_string()
            }
        );
        assert_eq!(host.calls_of("fresh").len(), 3);
        assert_eq!(host.calls_of("pause").len(), 2);
        assert_eq!(
            host.calls_of("script")[1],
            format!("script rollback {DIR} ufw")
        );
    }

    /// Вторая попытка соединения удалась: отката нет.
    #[test]
    fn a_later_attempt_can_still_confirm() {
        let mut host = Fake::ufw();
        host.scripts.push_back(armed());
        host.fresh.push_back(Err("timed out".to_string()));
        host.fresh.push_back(Ok(output(0, "confirmed\n", "")));
        assert_eq!(enable(&mut host, None).unwrap(), FirewallActionResult::Done);
        assert_eq!(host.calls_of("script").len(), 1);
    }

    /// Не работает ни новое, ни прежнее соединение: исход не подтверждён,
    /// сервер выключит файрвол сам.
    #[test]
    fn enabling_is_unverified_when_the_server_cannot_be_reached_at_all() {
        let mut host = Fake::ufw();
        host.scripts.push_back(armed());
        host.scripts.push_back(Err("connection lost".to_string()));
        let result = enable(&mut host, None).unwrap();
        assert_eq!(
            result,
            FirewallActionResult::Unverified {
                reason: "connection refused".to_string(),
                rollback_seconds: 90,
            }
        );
    }

    /// Подтверждение опоздало: сервер уже выключил файрвол сам.
    #[test]
    fn a_confirmation_after_the_deadline_is_reported_as_rolled_back() {
        let mut host = Fake::ufw();
        host.scripts.push_back(armed());
        host.fresh.push_back(Ok(output(10, "expired\n", "")));
        let result = enable(&mut host, None).unwrap();
        assert!(matches!(result, FirewallActionResult::RolledBack { .. }));
        assert_eq!(host.calls_of("script").len(), 1);
    }

    /// Скрипт не смог включить файрвол: это ошибка с причиной, а не успех.
    #[test]
    fn a_firewall_that_could_not_be_enabled_is_an_error_with_the_reason() {
        let mut host = Fake::ufw();
        host.scripts.push_back(Ok(output(
            16,
            "",
            "The firewall could not be enabled\nERROR: problem running ufw-init\n",
        )));
        let error = enable(&mut host, None).unwrap_err();
        assert!(
            error.contains("was not enabled") && error.contains("ufw-init"),
            "{error}"
        );
        assert!(host.calls_of("fresh").is_empty());
    }

    /// Скрипт не запустился (отказ sudo, нет оболочки): это ошибка «ничего
    /// не изменено», а не «возможно, включён».
    #[test]
    fn a_script_that_did_not_start_is_an_error_not_an_unknown_outcome() {
        for status in [1, 126, 127] {
            let mut host = Fake::ufw();
            host.scripts
                .push_back(Ok(output(status, "", "sudo: a password is required")));
            let error = enable(&mut host, None).unwrap_err();
            assert!(
                error.contains("nothing was changed") && error.contains("a password is required"),
                "{error}"
            );
            assert!(host.calls_of("fresh").is_empty());
        }
    }

    /// Связь оборвалась во время включения, или ответ скрипта непонятен:
    /// успех не сообщается.
    #[test]
    fn an_unclear_answer_of_the_script_is_never_a_success() {
        for answer in [
            Err("connection lost".to_string()),
            Ok(output(0, "armed /etc\n", "")),
            Ok(output(0, "", "")),
            Ok(output(0, "enabled\n", "")),
            Ok(output(3, "", "unexpected")),
        ] {
            let mut host = Fake::ufw();
            host.scripts.push_back(answer);
            let result = enable(&mut host, None).unwrap();
            assert!(
                matches!(result, FirewallActionResult::Unverified { .. }),
                "{result:?}"
            );
            assert!(host.calls_of("fresh").is_empty());
        }
    }

    /// Запрет на порт текущего соединения без отдельного подтверждения не
    /// выполняется; с подтверждением и для других портов — выполняется.
    #[test]
    fn denying_the_ssh_port_needs_its_own_confirmation() {
        let mut host = Fake::ufw();
        let at_risk = rule(Effect::Deny, 2222, Protocol::Tcp);
        assert_eq!(
            apply_rule(&mut host, &at_risk).unwrap(),
            FirewallActionResult::SshPortAtRisk { port: 2222 }
        );
        assert!(host.calls_of("change").is_empty());
        assert!(!host.committed);

        let confirmed = Rule {
            confirm_ssh_port: true,
            ..at_risk.clone()
        };
        assert_eq!(
            apply_rule(&mut host, &confirmed).unwrap(),
            FirewallActionResult::Done
        );
        assert_eq!(host.calls_of("change"), ["change ufw deny 2222/tcp"]);

        for other in [
            rule(Effect::Deny, 22, Protocol::Tcp),
            rule(Effect::Deny, 2222, Protocol::Udp),
            rule(Effect::Allow, 2222, Protocol::Tcp),
        ] {
            let mut host = Fake::ufw();
            assert_eq!(
                apply_rule(&mut host, &other).unwrap(),
                FirewallActionResult::Done
            );
        }
    }

    /// Отказ сервера выполнить команду — ошибка, а не успех.
    #[test]
    fn a_command_the_server_refuses_is_an_error() {
        let mut host = Fake {
            root_error: Some("ERROR: Bad port"),
            ..Fake::ufw()
        };
        let allow = Request::Rule(rule(Effect::Allow, 80, Protocol::Tcp));
        assert_eq!(act(&mut host, &allow).unwrap_err(), "ERROR: Bad port");
        assert_eq!(
            act(&mut host, &Request::Disable).unwrap_err(),
            "ERROR: Bad port"
        );
    }

    /// Выключение выполняет команду своего файрвола.
    #[test]
    fn disabling_runs_the_command_of_the_installed_firewall() {
        let mut host = Fake::ufw();
        assert_eq!(
            act(&mut host, &Request::Disable).unwrap(),
            FirewallActionResult::Done
        );
        assert_eq!(host.calls_of("change"), ["change ufw disable"]);
        let mut host = Fake {
            provider: "firewalld",
            ..Fake::ufw()
        };
        act(&mut host, &Request::Disable).unwrap();
        assert_eq!(
            host.calls_of("change"),
            ["change systemctl disable --now firewalld"]
        );
    }

    /// Настоящий тестовый сервер с UFW (`sbx-alpine-fw`, порт 2224). Скрипт
    /// идёт через ту же `run_root_script`, что и в приложении.
    struct LiveHost {
        client: SshClient,
        profile: ServerProfile,
        store: Store,
        dir: std::path::PathBuf,
    }

    const LIVE_ADDRESS: &str = "127.0.0.1:2224";

    /// Живые тесты меняют один и тот же файрвол, поэтому идут по очереди. В той
    /// же очереди стоят тесты других разделов на этом сервере: файрвол временно
    /// закрывает SSH.
    static LIVE_FIREWALL: std::sync::Mutex<()> = std::sync::Mutex::new(());

    /// Ждёт своей очереди на тестовый файрвол. Упавший тест очередь не ломает.
    pub(crate) fn live_turn() -> std::sync::MutexGuard<'static, ()> {
        LIVE_FIREWALL
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    impl LiveHost {
        /// Подключается к серверу и готовит хранилище во временной папке.
        fn connect() -> Self {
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
        fn sh(&mut self, command: &str) -> String {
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

        fn profile_port(&self) -> u16 {
            self.profile.port
        }

        fn begin_commit(&mut self) {}

        fn pause(&mut self, duration: Duration) {
            std::thread::sleep(duration);
        }
    }

    /// На сервере: включение UFW оставляет SSH доступным и подтверждается
    /// новым соединением; если новое соединение файрвол не пропускает,
    /// включение откатывается; запрет на порт SSH требует подтверждения.
    /// Всё в одном тесте: шаги меняют один и тот же файрвол.
    #[test]
    #[ignore = "needs the SSH test servers"]
    fn live_ufw_is_enabled_only_while_ssh_stays_reachable() {
        let _turn = live_turn();
        let mut host = LiveHost::connect();
        let leftovers =
            "ls -d /run/servmgrbox-firewall-* /tmp/servmgrbox-firewall-* 2>/dev/null | wc -l";
        host.sh("ufw --force reset >/dev/null 2>&1; rm -rf /run/servmgrbox-firewall-* /tmp/servmgrbox-firewall-*");

        // Снаружи сервер слушает 2224, но sshd принял соединение на 22:
        // разрешать надо порт, который видит сервер.
        let (_, first) = plan(&mut host).unwrap();
        assert_eq!(first.provider, "ufw");
        assert_eq!(first.ssh_port, 22);
        assert_eq!(first.ssh_port_source, SshPortSource::Connection);
        assert_eq!(first.rule_to_add.as_deref(), Some("ufw allow 22/tcp"));
        assert!(!read_snapshot(&mut host).unwrap().enabled);

        let enabled = act(
            &mut host,
            &Request::Enable {
                expected_ssh_port: Some(22),
            },
        )
        .unwrap();
        assert_eq!(enabled, FirewallActionResult::Done);
        assert!(read_snapshot(&mut host).unwrap().enabled);
        assert!(host.sh("ufw show added").contains("ufw allow 22/tcp"));
        assert_eq!(host.sh(leftovers), "0");
        SshClient::connect_for_tests(LIVE_ADDRESS, "root", "servmgrbox123")
            .expect("a new connection works while the firewall is on");

        // Запрет на порт соединения без подтверждения не ставится.
        let deny = Request::parse("deny", Some(22), Some("tcp"), None, None, false).unwrap();
        assert_eq!(
            act(&mut host, &deny).unwrap(),
            FirewallActionResult::SshPortAtRisk { port: 22 }
        );
        assert!(!host.sh("ufw show added").contains("deny"));

        // Правило с адресом источника доходит до сервера.
        let allow = Request::parse(
            "allow",
            Some(8080),
            Some("tcp"),
            Some("203.0.113.0/24"),
            None,
            false,
        )
        .unwrap();
        assert_eq!(act(&mut host, &allow).unwrap(), FirewallActionResult::Done);
        assert!(host
            .sh("ufw show added")
            .contains("ufw allow from 203.0.113.0/24 to any port 8080 proto tcp"));

        assert_eq!(
            act(&mut host, &Request::Disable).unwrap(),
            FirewallActionResult::Done
        );
        assert!(!read_snapshot(&mut host).unwrap().enabled);

        // SSH разрешён только чужому адресу: правило для порта есть, поэтому
        // общее не добавляется, а новое соединение файрвол не пропустит.
        host.sh("ufw --force reset >/dev/null 2>&1; ufw allow from 203.0.113.5 to any port 22 proto tcp");
        let (_, second) = plan(&mut host).unwrap();
        assert!(second.rule_exists);
        let blocked = act(
            &mut host,
            &Request::Enable {
                expected_ssh_port: Some(22),
            },
        )
        .unwrap();
        assert!(
            matches!(blocked, FirewallActionResult::RolledBack { .. }),
            "{blocked:?}"
        );
        assert!(!read_snapshot(&mut host).unwrap().enabled);
        assert!(!host.sh("ufw show added").contains("ufw allow 22/tcp"));
        assert_eq!(host.sh(leftovers), "0");
        SshClient::connect_for_tests(LIVE_ADDRESS, "root", "servmgrbox123")
            .expect("a new connection works again after the rollback");

        host.sh("ufw --force reset >/dev/null 2>&1");
    }

    /// Хранилище и профиль пользователя тестового сервера. Пароль sudo
    /// кладётся в хранилище секретов, как это делает приложение.
    fn live_account(
        user: &str,
        sudo_password: Option<&str>,
    ) -> (Store, ServerProfile, std::path::PathBuf) {
        let dir = std::env::temp_dir().join(format!("servmgrbox-test-{}", uuid::Uuid::new_v4()));
        let store = Store::open(&dir.join("servmgrbox.db"), &dir.join("vault.bin")).unwrap();
        let mut draft = serde_json::json!({
            "name": user, "host": "127.0.0.1", "username": user, "port": 2224,
        });
        if let Some(password) = sudo_password {
            store
                .unlock_credentials("master-password-for-tests")
                .unwrap();
            draft["sudoPassword"] = password.into();
        }
        let profile = store
            .save_server(&serde_json::from_value(draft).unwrap())
            .unwrap();
        (store, profile, dir)
    }

    /// На сервере: скрипт включения работает через sudo без пароля и с
    /// паролем, а откат по сроку переживает завершение sudo, запущенного с
    /// псевдотерминалом (`use_pty`): именно тогда sudo рассылает SIGHUP.
    #[test]
    #[ignore = "needs the SSH test servers"]
    fn live_the_rollback_survives_sudo_and_fires_without_the_app() {
        let _turn = live_turn();
        let mut root = LiveHost::connect();
        assert!(root
            .sh("cat /etc/sudoers.d/servmgrbox-test")
            .contains("use_pty"));
        let state = "ufw status | head -n 1";
        let leftovers =
            "ls -d /run/servmgrbox-firewall-* /tmp/servmgrbox-firewall-* 2>/dev/null | wc -l";

        for (user, sudo_password) in [("fwadmin", None), ("fwpass", Some("servmgrbox123"))] {
            root.sh("ufw --force reset >/dev/null 2>&1");
            let (store, profile, dir) = live_account(user, sudo_password);
            let mut client =
                SshClient::connect_for_tests(LIVE_ADDRESS, user, "servmgrbox123").unwrap();
            let mut run = |arguments: &[&str]| {
                run_root_script(
                    &mut client,
                    &profile,
                    &store,
                    ENABLE_SCRIPT,
                    arguments,
                    SCRIPT_TIMEOUT,
                )
                .unwrap()
            };

            // Без подтверждения: сервер выключает файрвол сам, хотя sudo и
            // скрипт давно завершились.
            let armed = run(&["enable", "ufw", "22", "yes", "4"]);
            assert_eq!(armed.exit_code, 0, "{user}: {}", armed.stderr);
            assert!(
                armed.stdout.starts_with("armed "),
                "{user}: {}",
                armed.stdout
            );
            assert_eq!(root.sh(state), "Status: active", "{user}");
            std::thread::sleep(Duration::from_secs(8));
            assert_eq!(root.sh(state), "Status: inactive", "{user}");
            assert_eq!(root.sh(leftovers), "0", "{user}");

            // С подтверждением файрвол остаётся включённым и после срока.
            let armed = run(&["enable", "ufw", "22", "yes", "4"]);
            let rollback_dir = armed
                .stdout
                .trim()
                .strip_prefix("armed ")
                .unwrap()
                .to_string();
            assert!(valid_rollback_dir(&rollback_dir), "{rollback_dir}");
            let confirmed = run(&["confirm", &rollback_dir]);
            assert_eq!(
                (confirmed.exit_code, confirmed.stdout.trim()),
                (0, "confirmed"),
                "{user}"
            );
            std::thread::sleep(Duration::from_secs(6));
            assert_eq!(root.sh(state), "Status: active", "{user}");
            let _ = std::fs::remove_dir_all(&dir);
        }

        // Неверный пароль sudo — ошибка, а не молчаливый отказ.
        let (store, profile, dir) = live_account("fwpass", Some("not-the-password"));
        let mut client =
            SshClient::connect_for_tests(LIVE_ADDRESS, "fwpass", "servmgrbox123").unwrap();
        let refused = run_root_script(
            &mut client,
            &profile,
            &store,
            ENABLE_SCRIPT,
            &["enable", "ufw", "22", "yes", "4"],
            SCRIPT_TIMEOUT,
        );
        assert!(
            refused
                .err()
                .is_some_and(|error| error.contains("sudo password was rejected")),
            "a wrong sudo password is reported"
        );
        let _ = std::fs::remove_dir_all(&dir);

        root.sh("ufw --force reset >/dev/null 2>&1");
    }
}
