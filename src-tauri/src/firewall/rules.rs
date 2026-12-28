//! Правила файрвола в модели приложения: разбор того, что печатают UFW и
//! firewalld, и вывод о том, открыт ли порт SSH-соединения.
//!
//! Всё здесь — чистые функции от строк. Образцы для тестов взяты из вывода
//! настоящих UFW 0.36 и firewalld 1.3. Правило, которое разобрать не удалось,
//! не теряется: оно остаётся в списке своим текстом, а вывод о порте SSH
//! становится «неизвестно».

use crate::firewall::{
    FirewallProvider, FirewallRule, RuleAction, RuleDirection, RuleScope, RuleService, SshAccess,
    UnlistedPorts,
};
use std::collections::HashMap;
use std::net::IpAddr;

/// Делит строку на слова; слово в одинарных кавычках остаётся целым. Так UFW
/// печатает имена профилей с пробелом. `None`, если кавычка не закрыта.
pub(super) fn words(text: &str) -> Option<Vec<String>> {
    let mut found = Vec::new();
    let mut rest = text.trim_start();
    while !rest.is_empty() {
        if let Some(quoted) = rest.strip_prefix('\'') {
            let end = quoted.find('\'')?;
            found.push(quoted[..end].to_string());
            rest = quoted[end + 1..].trim_start();
        } else {
            let end = rest.find(char::is_whitespace).unwrap_or(rest.len());
            found.push(rest[..end].to_string());
            rest = rest[end..].trim_start();
        }
    }
    Some(found)
}

/// Называет ли запись портов (`22`, `22,80`, `1000:2000`) нужный порт.
/// Разделитель диапазона у UFW — двоеточие, у firewalld — дефис.
pub(super) fn names_port(spec: &str, port: u16, range_separator: char) -> bool {
    spec.split(',')
        .any(|item| match item.split_once(range_separator) {
            Some((from, to)) => match (from.parse::<u16>(), to.parse::<u16>()) {
                (Ok(from), Ok(to)) => (from..=to).contains(&port),
                _ => false,
            },
            None => item.parse::<u16>() == Ok(port),
        })
}

/// Разделитель диапазона портов в записи файрвола.
pub(super) fn range_separator(provider: FirewallProvider) -> char {
    match provider {
        FirewallProvider::Ufw => ':',
        FirewallProvider::Firewalld => '-',
    }
}

/// Адрес источника правила: один адрес или сеть. Хранится так, как его
/// запишет файрвол: биты узла обнулены, а префикс на всю длину адреса опущен.
/// Поэтому два источника равны, когда равны их правила.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Network {
    address: IpAddr,
    prefix: u8,
}

impl Network {
    /// Разбирает `203.0.113.5`, `10.0.0.0/8`, `2001:db8::/32`. Адрес проходит
    /// настоящий разбор, а не проверку набора знаков: в команду попадает
    /// только то, что получилось после разбора.
    pub(super) fn parse(text: &str) -> Option<Self> {
        let (address, prefix) = match text.trim().split_once('/') {
            Some((address, prefix)) => (address, Some(prefix)),
            None => (text.trim(), None),
        };
        let address: IpAddr = address.parse().ok()?;
        let full: u8 = if address.is_ipv4() { 32 } else { 128 };
        let prefix = match prefix {
            Some(digits) if !digits.is_empty() && digits.bytes().all(|b| b.is_ascii_digit()) => {
                digits.parse::<u8>().ok().filter(|bits| *bits <= full)?
            }
            Some(_) => return None,
            None => full,
        };
        let address = match address {
            IpAddr::V4(address) => {
                let mask = u32::MAX.checked_shl(u32::from(32 - prefix)).unwrap_or(0);
                IpAddr::from((address.to_bits() & mask).to_be_bytes())
            }
            IpAddr::V6(address) => {
                let mask = u128::MAX.checked_shl(u32::from(128 - prefix)).unwrap_or(0);
                IpAddr::from((address.to_bits() & mask).to_be_bytes())
            }
        };
        Some(Self { address, prefix })
    }

    /// Все адреса: такой источник правилу не нужен.
    pub(super) fn is_everything(&self) -> bool {
        self.prefix == 0
    }

    /// Источник в том виде, в каком он идёт в команду и печатается файрволом.
    pub(super) fn text(&self) -> String {
        let full = if self.address.is_ipv4() { 32 } else { 128 };
        if self.prefix == full {
            self.address.to_string()
        } else {
            format!("{}/{}", self.address, self.prefix)
        }
    }

    /// Семейство адреса для rich rule firewalld: без него правило с адресом
    /// источника отклоняется.
    pub(super) fn family(&self) -> &'static str {
        if self.address.is_ipv4() {
            "ipv4"
        } else {
            "ipv6"
        }
    }
}

/// Похоже ли слово на запись портов, а не на имя профиля.
fn is_ports(spec: &str, range_separator: char) -> bool {
    spec.starts_with(|first: char| first.is_ascii_digit())
        && spec
            .chars()
            .all(|c| c.is_ascii_digit() || c == ',' || c == range_separator)
}

/// Имя протокола, каким его пишут файрволы.
fn is_protocol(name: &str) -> bool {
    !name.is_empty()
        && name
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
}

/// Правило, о котором известен только текст.
fn raw(id: &str, direction: RuleDirection) -> FirewallRule {
    FirewallRule {
        id: id.to_string(),
        comment: None,
        action: RuleAction::Other,
        direction,
        ports: None,
        protocol: "any".to_string(),
        service: None,
        source: None,
        destination: None,
        interface: None,
        scope: RuleScope::Both,
        parsed: false,
        removable: false,
        opens_ssh: false,
    }
}

/// Порты профилей приложений UFW по именам. Вход — содержимое файлов
/// `/etc/ufw/applications.d`: раздел `[Имя]` и строка `ports=22/tcp|80/udp`.
pub(super) fn app_ports(lines: &[&str]) -> HashMap<String, Vec<String>> {
    let mut apps = HashMap::new();
    let mut current: Option<&str> = None;
    for line in lines {
        let line = line.trim();
        if let Some(name) = line
            .strip_prefix('[')
            .and_then(|rest| rest.strip_suffix(']'))
        {
            current = Some(name);
        } else if let (Some(name), Some(ports)) = (current, line.strip_prefix("ports=")) {
            let ports = ports
                .split('|')
                .map(str::trim)
                .filter(|item| !item.is_empty())
                .map(str::to_string)
                .collect();
            apps.insert(name.to_string(), ports);
        }
    }
    apps
}

/// Можно ли вернуть слово файрволу аргументом команды удаления. Текст пришёл
/// с сервера, поэтому пропускается только то, из чего состоят правила.
fn is_safe_word(word: &str) -> bool {
    !word.is_empty()
        && word
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || "./:,_- ".contains(c))
}

/// Разбирает строку `ufw show added`. `None` — строка правилом не является:
/// пустая или «(None)».
pub(super) fn ufw_rule(line: &str, apps: &HashMap<String, Vec<String>>) -> Option<FirewallRule> {
    let line = line.trim();
    let Some(text) = line.strip_prefix("ufw ") else {
        // Незнакомая строка показывается как есть: это может быть ошибка UFW.
        return (!line.is_empty() && line != "(None)").then(|| raw(line, RuleDirection::In));
    };
    // Комментарий UFW печатает последним и в одинарных кавычках; самих
    // кавычек в нём быть не может.
    let (text, comment) = match text.split_once(" comment '") {
        Some((rule, comment)) => (
            rule.trim_end(),
            Some(comment.strip_suffix('\'').unwrap_or(comment).to_string()),
        ),
        None => (text, None),
    };
    let mut rule = raw(text, RuleDirection::In);
    rule.comment = comment;
    let Some(words) = words(text) else {
        return Some(rule);
    };
    let mut rest: Vec<&str> = words.iter().map(String::as_str).collect();
    if rest.first() == Some(&"route") {
        rule.direction = RuleDirection::Forward;
        rest.remove(0);
    }
    rule.action = match rest.first() {
        Some(&"allow") => RuleAction::Allow,
        Some(&"deny") => RuleAction::Deny,
        Some(&"reject") => RuleAction::Reject,
        Some(&"limit") => RuleAction::Limit,
        _ => return Some(rule),
    };
    rest.remove(0);
    // Направление, интерфейс и пометка журнала стоят перед самим правилом.
    loop {
        match rest.as_slice() {
            [way @ ("in" | "out"), "on", interface, ..] => {
                if *way == "out" && rule.direction == RuleDirection::In {
                    rule.direction = RuleDirection::Out;
                }
                rule.interface.get_or_insert_with(|| interface.to_string());
                rest.drain(..3);
            }
            ["in", ..] => {
                rest.remove(0);
            }
            ["out", ..] => {
                if rule.direction == RuleDirection::In {
                    rule.direction = RuleDirection::Out;
                }
                rest.remove(0);
            }
            ["log" | "log-all", ..] => {
                rest.remove(0);
            }
            _ => break,
        }
    }
    // Удалять приложение берётся только входящие правила.
    rule.removable =
        rule.direction == RuleDirection::In && words.iter().all(|word| is_safe_word(word));
    let full = rest
        .iter()
        .any(|word| matches!(*word, "from" | "to" | "proto"));
    let known = if full {
        ufw_full(&mut rule, &rest, apps)
    } else {
        match rest.as_slice() {
            [] => true,
            [spec] => {
                let (ports, protocol) = match spec.split_once('/') {
                    Some((ports, protocol)) => (ports, protocol),
                    None => (*spec, "any"),
                };
                if is_ports(ports, ':') && is_protocol(protocol) {
                    rule.ports = Some(ports.to_string());
                    rule.protocol = protocol.to_string();
                    true
                } else {
                    ufw_app(&mut rule, spec, apps)
                }
            }
            _ => false,
        }
    };
    rule.parsed = known;
    Some(rule)
}

/// Записывает в правило профиль приложения. `false`, если такого профиля
/// нет среди прочитанных: тогда неизвестно, какие порты он открывает.
fn ufw_app(rule: &mut FirewallRule, name: &str, apps: &HashMap<String, Vec<String>>) -> bool {
    let Some(ports) = apps.get(name) else {
        return false;
    };
    rule.service = Some(RuleService {
        name: name.to_string(),
        ports: ports.clone(),
    });
    true
}

/// Разбирает полную запись правила UFW: `from АДРЕС`, `to АДРЕС port ПОРТЫ`,
/// `proto ПРОТОКОЛ` в любом порядке. `false` — встретилось незнакомое.
fn ufw_full(rule: &mut FirewallRule, words: &[&str], apps: &HashMap<String, Vec<String>>) -> bool {
    let mut rest = words;
    while let Some((word, after)) = rest.split_first() {
        match (*word, after) {
            ("proto", [protocol, tail @ ..]) if is_protocol(protocol) => {
                rule.protocol = protocol.to_string();
                rest = tail;
            }
            ("from", [address, tail @ ..]) => {
                if *address != "any" {
                    rule.source = Some(address.to_string());
                }
                // Порт или профиль источника приложение не показывает.
                if matches!(tail.first(), Some(&"port") | Some(&"app")) {
                    return false;
                }
                rest = tail;
            }
            ("to", [address, tail @ ..]) => {
                if *address != "any" {
                    rule.destination = Some(address.to_string());
                }
                rest = match tail {
                    ["port", ports, tail @ ..] if is_ports(ports, ':') => {
                        rule.ports = Some(ports.to_string());
                        tail
                    }
                    ["app", name, tail @ ..] => {
                        if !ufw_app(rule, name, apps) {
                            return false;
                        }
                        tail
                    }
                    ["port" | "app", ..] => return false,
                    tail => tail,
                };
            }
            _ => return false,
        }
    }
    true
}

/// Зона firewalld, как её печатает `--list-all`.
#[derive(Debug, Default, PartialEq, Eq)]
pub(super) struct Zone {
    /// Что зона делает с неназванным: `default`, `ACCEPT`, `DROP`, `%%REJECT%%`.
    pub target: String,
    pub services: Vec<String>,
    pub ports: Vec<String>,
    pub rich: Vec<String>,
    /// Остальное, что пропускает или перенаправляет соединения: слово и значение.
    pub others: Vec<(&'static str, String)>,
}

/// Разбирает вывод `firewall-cmd --list-all` для одной зоны.
pub(super) fn zone(lines: &[&str]) -> Zone {
    let mut zone = Zone::default();
    let mut key = "";
    for line in lines {
        let text = line.trim();
        // Строка без отступа — имя зоны.
        if text.is_empty() || !line.starts_with(char::is_whitespace) {
            continue;
        }
        // Rich rules и перенаправления идут по одному на строку под своим
        // словом, с табуляцией в начале; двоеточия в них — часть значения.
        if line.starts_with('\t') {
            match key {
                "rich rules" => zone.rich.push(text.to_string()),
                "forward-ports" => zone.others.push(("forward-port", text.to_string())),
                _ => {}
            }
            continue;
        }
        let Some((name, value)) = text.split_once(':') else {
            continue;
        };
        key = name;
        let values = || value.split_whitespace().map(str::to_string);
        match name {
            "target" => zone.target = value.trim().to_string(),
            "services" => zone.services.extend(values()),
            "ports" => zone.ports.extend(values()),
            "protocols" => zone.others.extend(values().map(|item| ("protocol", item))),
            "source-ports" => zone
                .others
                .extend(values().map(|item| ("source-port", item))),
            "icmp-blocks" => zone
                .others
                .extend(values().map(|item| ("icmp-block", item))),
            _ => {}
        }
    }
    zone
}

/// Порты службы firewalld и то, все ли они известны.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub(super) struct ServicePorts {
    pub ports: Vec<String>,
    /// Описание службы найдено и не ссылается на другие службы.
    pub complete: bool,
}

/// Значение атрибута в строке XML: `port="22"`.
fn attribute<'a>(line: &'a str, name: &str) -> Option<&'a str> {
    let start = line.find(&format!(" {name}=\""))? + name.len() + 3;
    let end = line[start..].find('"')?;
    Some(&line[start..start + end])
}

/// Порты служб firewalld по именам. Вход — часть `firewalld-services` скрипта
/// состояния: строка `service ИМЯ`, затем строки `<port …/>` из описания
/// службы, `<include …/>` или слово `missing`, если описания нет.
pub(super) fn service_ports(lines: &[&str]) -> HashMap<String, ServicePorts> {
    let mut services: HashMap<String, ServicePorts> = HashMap::new();
    let mut current: Option<String> = None;
    for line in lines {
        let line = line.trim();
        if let Some(name) = line.strip_prefix("service ") {
            services.insert(
                name.to_string(),
                ServicePorts {
                    ports: vec![],
                    complete: true,
                },
            );
            current = Some(name.to_string());
            continue;
        }
        let Some(service) = current.as_ref().and_then(|name| services.get_mut(name)) else {
            continue;
        };
        if line.starts_with("<port ") {
            match (attribute(line, "port"), attribute(line, "protocol")) {
                (Some(port), Some(protocol)) => service.ports.push(format!("{port}/{protocol}")),
                _ => service.complete = false,
            }
        } else if !line.is_empty() {
            // `<include>` и `missing`: порты службы известны не все.
            service.complete = false;
        }
    }
    services
}

/// Делит rich rule на слова; значение в двойных кавычках остаётся целым
/// вместе со своим именем: `address="10.0.0.0/8"`.
fn rich_words(text: &str) -> Vec<&str> {
    let mut found = Vec::new();
    let mut start = None;
    let mut quoted = false;
    for (index, c) in text.char_indices() {
        match c {
            '"' => quoted = !quoted,
            c if c.is_whitespace() && !quoted => {
                if let Some(from) = start.take() {
                    found.push(&text[from..index]);
                }
                continue;
            }
            _ => {}
        }
        start.get_or_insert(index);
    }
    if let Some(from) = start {
        found.push(&text[from..]);
    }
    found
}

/// Значение слова вида `имя="значение"`.
fn rich_value<'a>(word: &'a str, name: &str) -> Option<&'a str> {
    word.strip_prefix(name)?
        .strip_prefix("=\"")?
        .strip_suffix('"')
}

/// Разбирает rich rule firewalld. Приложение знает правила вида «порт или
/// служба, при желании с адресом источника, и действие»; остальное остаётся
/// текстом.
fn rich_rule(text: &str, services: &HashMap<String, ServicePorts>) -> FirewallRule {
    let mut rule = raw(text, RuleDirection::In);
    // Текст уходит файрволу одним аргументом, поэтому годится любой.
    rule.removable = text.starts_with("rule") && text.len() < 1000;
    let words = rich_words(text);
    let mut rest = words.as_slice();
    if rest.first() != Some(&"rule") {
        return rule;
    }
    rest = &rest[1..];
    if let Some(tail) = rest
        .split_first()
        .filter(|(word, _)| rich_value(word, "family").is_some())
        .map(|(_, tail)| tail)
    {
        rest = tail;
    }
    if let ["source", address, tail @ ..] = rest {
        let Some(address) = rich_value(address, "address") else {
            return rule;
        };
        rule.source = Some(address.to_string());
        rest = tail;
    }
    rest = match rest {
        ["port", port, protocol, tail @ ..] => {
            let (Some(port), Some(protocol)) =
                (rich_value(port, "port"), rich_value(protocol, "protocol"))
            else {
                return rule;
            };
            if !is_ports(port, '-') || !is_protocol(protocol) {
                return rule;
            }
            rule.ports = Some(port.to_string());
            rule.protocol = protocol.to_string();
            tail
        }
        ["service", name, tail @ ..] => {
            let Some(name) = rich_value(name, "name") else {
                return rule;
            };
            let Some(known) = services.get(name).filter(|known| known.complete) else {
                return rule;
            };
            rule.service = Some(RuleService {
                name: name.to_string(),
                ports: known.ports.clone(),
            });
            tail
        }
        _ => return rule,
    };
    rule.action = match rest {
        ["accept"] => RuleAction::Allow,
        ["drop"] => RuleAction::Deny,
        ["reject"] => RuleAction::Reject,
        _ => return rule,
    };
    rule.parsed = true;
    rule
}

/// Правила зоны firewalld. `runtime` — работающие настройки, их нет у
/// остановленного файрвола; тогда расхождений с постоянными быть не может.
pub(super) fn firewalld_rules(
    runtime: Option<&Zone>,
    permanent: &Zone,
    services: &HashMap<String, ServicePorts>,
) -> Vec<FirewallRule> {
    let build = |zone: &Zone| {
        let mut rules = Vec::new();
        for name in &zone.services {
            let mut rule = raw(&format!("service {name}"), RuleDirection::In);
            rule.action = RuleAction::Allow;
            rule.removable = is_safe_word(name) && !name.contains(' ');
            let known = services.get(name).cloned().unwrap_or_default();
            rule.parsed = known.complete;
            rule.service = Some(RuleService {
                name: name.clone(),
                ports: known.ports,
            });
            rules.push(rule);
        }
        for port in &zone.ports {
            let mut rule = raw(&format!("port {port}"), RuleDirection::In);
            rule.action = RuleAction::Allow;
            if let Some((ports, protocol)) = port
                .split_once('/')
                .filter(|(ports, protocol)| is_ports(ports, '-') && is_protocol(protocol))
            {
                rule.ports = Some(ports.to_string());
                rule.protocol = protocol.to_string();
                rule.parsed = true;
                rule.removable = true;
            }
            rules.push(rule);
        }
        rules.extend(zone.rich.iter().map(|text| rich_rule(text, services)));
        for (kind, value) in &zone.others {
            let direction = if *kind == "forward-port" {
                RuleDirection::Forward
            } else {
                RuleDirection::In
            };
            rules.push(raw(&format!("{kind} {value}"), direction));
        }
        rules
    };
    let stored = build(permanent);
    let Some(runtime) = runtime else {
        return stored;
    };
    let mut rules = build(runtime);
    for rule in &mut rules {
        if !stored.iter().any(|other| other.id == rule.id) {
            rule.scope = RuleScope::Runtime;
        }
    }
    for mut rule in stored {
        if !rules.iter().any(|other| other.id == rule.id) {
            rule.scope = RuleScope::Permanent;
            rules.push(rule);
        }
    }
    rules
}

/// Как правило относится к TCP-порту.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Reach {
    /// Называет порт: своим списком или портами службы.
    Named,
    /// Портов не называет и действует для всех.
    Every,
    No,
}

/// Относится ли правило к входящим соединениям на порт по этому протоколу.
fn reach(rule: &FirewallRule, port: u16, protocol: &str, range_separator: char) -> Reach {
    if !rule.parsed || rule.direction != RuleDirection::In {
        return Reach::No;
    }
    let fits = |named: &str| named == protocol || named == "any";
    if !fits(&rule.protocol) {
        return Reach::No;
    }
    if let Some(service) = &rule.service {
        let named = service.ports.iter().any(|item| {
            let (ports, named) = item.split_once('/').unwrap_or((item, "any"));
            fits(named) && names_port(ports, port, range_separator)
        });
        return if named { Reach::Named } else { Reach::No };
    }
    match &rule.ports {
        Some(ports) if names_port(ports, port, range_separator) => Reach::Named,
        Some(_) => Reach::No,
        None => Reach::Every,
    }
}

/// Разрешающее входящее правило, которое называет порт. Правило «всё с
/// адреса» порт не называет и правилом для SSH не считается.
pub(super) fn opens(rule: &FirewallRule, port: u16, provider: FirewallProvider) -> bool {
    matches!(rule.action, RuleAction::Allow | RuleAction::Limit)
        && reach(rule, port, "tcp", range_separator(provider)) == Reach::Named
}

/// Запрещает ли правило порт всем: без адреса, интерфейса и адреса сервера.
fn closes(rule: &FirewallRule, port: u16, protocol: &str, range_separator: char) -> bool {
    matches!(rule.action, RuleAction::Deny | RuleAction::Reject)
        && rule.source.is_none()
        && rule.destination.is_none()
        && rule.interface.is_none()
        && reach(rule, port, protocol, range_separator) != Reach::No
}

/// Не действует ли разрешающее правило из-за запрета для всех: в UFW — если
/// запрет стоит выше, в firewalld — где бы он ни стоял. `rules` — правила,
/// которые действуют, по порядку.
pub(super) fn is_shadowed(
    provider: FirewallProvider,
    rules: &[&FirewallRule],
    id: &str,
    port: u16,
    protocol: &str,
) -> bool {
    let separator = range_separator(provider);
    let above = match provider {
        FirewallProvider::Ufw => rules.iter().position(|rule| rule.id == id).unwrap_or(0),
        FirewallProvider::Firewalld => rules.len(),
    };
    rules[..above]
        .iter()
        .any(|rule| rule.id != id && closes(rule, port, protocol, separator))
}

/// Открыт ли порт правилами файрвола. `rules` — правила, которые действуют
/// или начнут действовать при включении: у работающего firewalld это его
/// работающие настройки.
///
/// UFW берёт первое подошедшее правило, поэтому запрет для всех закрывает
/// разрешения, стоящие ниже. В firewalld запрещающее rich rule сильнее любых
/// разрешений зоны. Адрес источника с адресом клиента не сверяется: хватит
/// ли правила, покажет проверка новым соединением.
pub(super) fn ssh_access(
    provider: FirewallProvider,
    rules: &[&FirewallRule],
    unlisted: UnlistedPorts,
    port: u16,
) -> SshAccess {
    let separator = range_separator(provider);
    if rules
        .iter()
        .any(|rule| !rule.parsed && rule.direction == RuleDirection::In)
    {
        return SshAccess::Unknown;
    }
    let ordered = provider == FirewallProvider::Ufw;
    if !ordered
        && rules
            .iter()
            .any(|rule| closes(rule, port, "tcp", separator))
    {
        return SshAccess::Closed;
    }
    let mut ids = Vec::new();
    for rule in rules {
        if ordered && closes(rule, port, "tcp", separator) {
            return if ids.is_empty() {
                SshAccess::Closed
            } else {
                SshAccess::Rules { ids }
            };
        }
        if opens(rule, port, provider) {
            ids.push(rule.id.clone());
        }
    }
    if !ids.is_empty() {
        return SshAccess::Rules { ids };
    }
    match unlisted {
        UnlistedPorts::Allow => SshAccess::Policy,
        UnlistedPorts::Deny => SshAccess::Closed,
        UnlistedPorts::Unknown => SshAccess::Unknown,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Профили из пакета ufw в Debian.
    const APPS: &str = "[SSH]\ntitle=SSH server\ndescription=SSH server\nports=22/tcp\n\n[WWW Full]\ntitle=Web Server (HTTP,HTTPS)\nports=80,443/tcp\n\n[CIFS]\nports=137,138/udp|139,445/tcp\n[DNS]\nports=53\n";

    /// Профили приложений из образца.
    fn apps() -> HashMap<String, Vec<String>> {
        app_ports(&APPS.lines().collect::<Vec<_>>())
    }

    /// Разобранная строка `ufw show added`.
    fn ufw(line: &str) -> FirewallRule {
        ufw_rule(line, &apps()).unwrap()
    }

    /// Имена профилей с пробелом UFW печатает в кавычках.
    #[test]
    fn quoted_words_stay_whole() {
        assert_eq!(
            words("allow from 10.0.0.0/8 to any app 'WWW Full'").unwrap(),
            [
                "allow",
                "from",
                "10.0.0.0/8",
                "to",
                "any",
                "app",
                "WWW Full"
            ]
        );
        assert_eq!(words("  allow   22/tcp ").unwrap(), ["allow", "22/tcp"]);
        assert_eq!(words("allow 'WWW Full"), None);
    }

    /// Порты профиля берутся из его файла, протоколы разделены чертой.
    #[test]
    fn the_ports_of_a_profile_come_from_its_file() {
        let apps = apps();
        assert_eq!(apps["SSH"], ["22/tcp"]);
        assert_eq!(apps["WWW Full"], ["80,443/tcp"]);
        assert_eq!(apps["CIFS"], ["137,138/udp", "139,445/tcp"]);
        assert_eq!(apps["DNS"], ["53"]);
    }

    /// Каждая строка — из вывода настоящего `ufw show added` (UFW 0.36.2).
    #[test]
    fn the_rules_ufw_prints_are_read() {
        let rule = ufw("ufw allow 22/tcp");
        assert_eq!(
            (
                rule.id.as_str(),
                rule.action,
                rule.ports.as_deref(),
                rule.protocol.as_str()
            ),
            ("allow 22/tcp", RuleAction::Allow, Some("22"), "tcp")
        );
        assert!(rule.parsed && rule.removable);

        let rule = ufw("ufw deny 8080");
        assert_eq!(
            (rule.action, rule.ports.as_deref(), rule.protocol.as_str()),
            (RuleAction::Deny, Some("8080"), "any")
        );
        assert_eq!(ufw("ufw reject 25/tcp").action, RuleAction::Reject);
        assert_eq!(
            ufw("ufw allow 1000:2000/udp").ports.as_deref(),
            Some("1000:2000")
        );
        assert_eq!(ufw("ufw allow 80,443/tcp").ports.as_deref(), Some("80,443"));

        let rule = ufw("ufw limit 2222/tcp comment 'it is mine, really'");
        assert_eq!(rule.id, "limit 2222/tcp");
        assert_eq!(rule.comment.as_deref(), Some("it is mine, really"));
        assert_eq!(rule.action, RuleAction::Limit);
        let rule = ufw("ufw allow 9007 comment 'with \"quotes\" inside'");
        assert_eq!(rule.comment.as_deref(), Some("with \"quotes\" inside"));

        let rule = ufw("ufw allow from 10.0.0.0/8 to any port 5432 proto tcp");
        assert_eq!(
            (
                rule.source.as_deref(),
                rule.ports.as_deref(),
                rule.protocol.as_str()
            ),
            (Some("10.0.0.0/8"), Some("5432"), "tcp")
        );
        let rule = ufw("ufw allow from 2001:db8::/32 to any port 5432 proto tcp");
        assert_eq!(rule.source.as_deref(), Some("2001:db8::/32"));
        assert!(rule.parsed && rule.removable);

        let rule = ufw("ufw allow from 10.0.0.5");
        assert_eq!(
            (rule.source.as_deref(), rule.ports),
            (Some("10.0.0.5"), None)
        );
        assert!(rule.parsed);

        let rule = ufw("ufw allow in on eth0 from 192.0.2.0/24 to 192.0.2.10 port 9001 proto tcp");
        assert_eq!(
            (
                rule.interface.as_deref(),
                rule.source.as_deref(),
                rule.destination.as_deref(),
                rule.ports.as_deref()
            ),
            (
                Some("eth0"),
                Some("192.0.2.0/24"),
                Some("192.0.2.10"),
                Some("9001")
            )
        );
        let rule = ufw("ufw allow in on lo");
        assert_eq!((rule.interface.as_deref(), rule.ports), (Some("lo"), None));
        assert!(rule.parsed);
        assert!(ufw("ufw allow log 9003/tcp").parsed);
        assert_eq!(
            ufw("ufw allow log-all 9004/tcp").ports.as_deref(),
            Some("9004")
        );
        let rule = ufw("ufw allow to any proto esp");
        assert_eq!((rule.protocol.as_str(), rule.parsed), ("esp", true));
        let rule = ufw("ufw allow to 192.0.2.10 port 9005");
        assert_eq!(
            (rule.destination.as_deref(), rule.ports.as_deref()),
            (Some("192.0.2.10"), Some("9005"))
        );
    }

    /// Профиль показан именем и портами; незнакомый профиль не разобран.
    #[test]
    fn a_profile_brings_its_ports() {
        let rule = ufw("ufw allow SSH");
        assert_eq!(
            rule.service,
            Some(RuleService {
                name: "SSH".to_string(),
                ports: vec!["22/tcp".to_string()]
            })
        );
        assert!(rule.parsed && rule.removable);
        let rule = ufw("ufw allow from 10.0.0.0/8 to any app 'WWW Full'");
        assert_eq!(rule.service.unwrap().name, "WWW Full");
        assert_eq!(rule.id, "allow from 10.0.0.0/8 to any app 'WWW Full'");
        let rule = ufw("ufw allow OpenSSH");
        assert!(!rule.parsed && rule.removable);
        assert_eq!(rule.action, RuleAction::Allow);
    }

    /// Исходящие и пересылаемые правила показаны, но удалять их приложение
    /// не берётся.
    #[test]
    fn rules_for_other_directions_are_not_removable() {
        let rule = ufw("ufw allow out 53");
        assert_eq!(
            (rule.direction, rule.removable, rule.parsed),
            (RuleDirection::Out, false, true)
        );
        let rule = ufw("ufw deny out to 203.0.113.0/24");
        assert_eq!(rule.direction, RuleDirection::Out);
        let rule = ufw("ufw route allow in on eth0 out on eth1");
        assert_eq!(
            (rule.direction, rule.removable, rule.interface.as_deref()),
            (RuleDirection::Forward, false, Some("eth0"))
        );
        let rule = ufw("ufw route allow to 10.9.0.2 port 80 proto tcp");
        assert_eq!(rule.direction, RuleDirection::Forward);
    }

    /// Незнакомое правило остаётся в списке своим текстом.
    #[test]
    fn an_unknown_rule_is_kept_as_text() {
        let rule = ufw("ufw allow from 192.0.2.7 port 1234 to any port 9002 proto udp");
        assert!(!rule.parsed && rule.removable);
        assert_eq!(
            rule.id,
            "allow from 192.0.2.7 port 1234 to any port 9002 proto udp"
        );
        let rule = ufw("ufw frobnicate 22/tcp");
        assert_eq!((rule.parsed, rule.action), (false, RuleAction::Other));
        let rule = ufw("ERROR: problem running iptables");
        assert_eq!(
            (rule.id.as_str(), rule.parsed, rule.removable),
            ("ERROR: problem running iptables", false, false)
        );
        // Слово, которого в правилах не бывает, файрволу не возвращается.
        assert!(!ufw("ufw allow $(reboot)").removable);
        assert_eq!(ufw_rule("(None)", &apps()), None);
        assert_eq!(ufw_rule("", &apps()), None);
    }

    /// Источник хранится так, как его запишет файрвол.
    #[test]
    fn a_source_is_kept_as_the_firewall_writes_it() {
        for (typed, written) in [
            (" 203.0.113.5 ", "203.0.113.5"),
            ("203.0.113.5/32", "203.0.113.5"),
            ("10.0.0.0/8", "10.0.0.0/8"),
            ("10.1.2.3/8", "10.0.0.0/8"),
            ("192.0.2.77/26", "192.0.2.64/26"),
            ("2001:DB8::/32", "2001:db8::/32"),
            ("2001:db8:ffff::1/32", "2001:db8::/32"),
            ("2001:db8::1/128", "2001:db8::1"),
            ("0.0.0.0/0", "0.0.0.0/0"),
        ] {
            assert_eq!(Network::parse(typed).unwrap().text(), written, "{typed}");
        }
        assert_eq!(Network::parse("10.1.2.3/8"), Network::parse("10.0.0.0/8"));
        assert_eq!(Network::parse("2001:db8::1").unwrap().family(), "ipv6");
        assert_eq!(Network::parse("10.0.0.1").unwrap().family(), "ipv4");
        assert!(Network::parse("0.0.0.0/0").unwrap().is_everything());
        assert!(Network::parse("::/0").unwrap().is_everything());
        assert!(!Network::parse("10.0.0.0/8").unwrap().is_everything());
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
            assert_eq!(Network::parse(bad), None, "{bad}");
        }
    }

    /// На эти ответы опирается план включения: правило для порта SSH либо
    /// есть, либо его добавят. Список перенесён из прежней проверки плана.
    #[test]
    fn the_rules_the_enabling_plan_relies_on() {
        let apps = app_ports(&["[OpenSSH]", "ports=22/tcp"]);
        let opens_port = |line: &str, port| {
            ufw_rule(line, &apps).is_some_and(|rule| opens(&rule, port, FirewallProvider::Ufw))
        };
        for (line, port) in [
            ("ufw allow 22", 22),
            ("ufw allow 22/tcp", 22),
            ("ufw limit 22/tcp", 22),
            ("ufw allow in 22/tcp", 22),
            ("ufw allow 22,80/tcp", 22),
            ("ufw allow 2000:3000/tcp", 2222),
            ("ufw allow OpenSSH", 22),
            (
                "ufw allow from 203.0.113.5 to any port 2222 proto tcp",
                2222,
            ),
            ("ufw allow from 203.0.113.5 to any port 2222", 2222),
            ("ufw limit in on eth0 to any port 22 proto tcp", 22),
            ("ufw allow from 10.0.0.0/8 to any app OpenSSH", 22),
            ("ufw allow 22/tcp comment 'deny everything'", 22),
        ] {
            assert!(opens_port(line, port), "{line}");
        }
        for (line, port) in [
            ("(None)", 22),
            ("ufw deny 22/tcp", 22),
            ("ufw reject 22", 22),
            ("ufw allow 22/udp", 22),
            ("ufw allow 80/tcp", 22),
            ("ufw allow 2222/tcp", 22),
            ("ufw allow OpenSSH", 2222),
            ("ufw allow out 22/tcp", 22),
            ("ufw allow from 203.0.113.5", 22),
            ("ufw allow from 203.0.113.5 port 22 to any", 22),
            ("ufw allow from any to any port 22 proto udp", 22),
            ("ufw allow proto udp to any port 22", 22),
            ("ufw allow 80/tcp comment 'to any port 22'", 22),
            ("ufw allow 20:21/tcp", 22),
            ("allow 22/tcp", 22),
        ] {
            assert!(!opens_port(line, port), "{line}");
        }
    }

    /// Разрешение не действует под запретом для всех: в UFW — если запрет
    /// выше, в firewalld — всегда.
    #[test]
    fn an_allow_under_a_deny_for_everyone_is_shadowed() {
        let shadowed = |lines: &[&str], id: &str, port, protocol| {
            let rules: Vec<FirewallRule> = lines.iter().map(|line| ufw(line)).collect();
            is_shadowed(
                FirewallProvider::Ufw,
                &rules.iter().collect::<Vec<_>>(),
                id,
                port,
                protocol,
            )
        };
        assert!(shadowed(
            &["ufw deny 8080", "ufw allow 8080/tcp"],
            "allow 8080/tcp",
            8080,
            "tcp"
        ));
        assert!(!shadowed(
            &["ufw allow 8080/tcp", "ufw deny 8080"],
            "allow 8080/tcp",
            8080,
            "tcp"
        ));
        assert!(!shadowed(
            &[
                "ufw deny from 203.0.113.9 to any port 8080 proto tcp",
                "ufw deny 8080/udp",
                "ufw deny 9090",
                "ufw allow 8080/tcp"
            ],
            "allow 8080/tcp",
            8080,
            "tcp"
        ));
        assert!(shadowed(
            &["ufw deny 5000:6000/udp", "ufw allow 5353/udp"],
            "allow 5353/udp",
            5353,
            "udp"
        ));
        let zone = sample_zone("public\n  ports: 8081/tcp\n  rich rules: \n\trule port port=\"8081\" protocol=\"tcp\" reject\n");
        let rules = firewalld_rules(None, &zone, &services());
        assert!(is_shadowed(
            FirewallProvider::Firewalld,
            &rules.iter().collect::<Vec<_>>(),
            "port 8081/tcp",
            8081,
            "tcp"
        ));
    }

    /// Вывод настоящего `firewall-cmd --list-all` (firewalld 1.3.3).
    const ZONE: &str = "public\n  target: default\n  icmp-block-inversion: no\n  interfaces: \n  sources: \n  services: dhcpv6-client ssh\n  ports: 8080/tcp 1000-2000/udp\n  protocols: \n  forward: yes\n  masquerade: no\n  forward-ports: \n  source-ports: \n  icmp-blocks: \n  rich rules: \n\trule family=\"ipv4\" source address=\"10.0.0.0/8\" port port=\"5432\" protocol=\"tcp\" accept\n\trule port port=\"8081\" protocol=\"tcp\" reject\n\trule family=\"ipv6\" source address=\"2001:db8::/32\" port port=\"5432\" protocol=\"tcp\" drop\n";

    /// Описания служб, как их печатает скрипт состояния.
    const SERVICES: &str = "service dhcpv6-client\n  <port protocol=\"udp\" port=\"546\"/>\nservice ssh\n  <port protocol=\"tcp\" port=\"22\"/>\nservice mixed\n  <port port=\"1\" protocol=\"tcp\"/>\n  <include service=\"ssh\"/>\nservice gone\nmissing\n";

    /// Службы из образца.
    fn services() -> HashMap<String, ServicePorts> {
        service_ports(&SERVICES.lines().collect::<Vec<_>>())
    }

    /// Зона из образца.
    fn sample_zone(text: &str) -> Zone {
        zone(&text.lines().collect::<Vec<_>>())
    }

    /// Зона делится на службы, порты и rich rules; адрес IPv6 строку не рвёт.
    #[test]
    fn a_zone_is_read_from_list_all() {
        let zone = sample_zone(ZONE);
        assert_eq!(zone.target, "default");
        assert_eq!(zone.services, ["dhcpv6-client", "ssh"]);
        assert_eq!(zone.ports, ["8080/tcp", "1000-2000/udp"]);
        assert_eq!(zone.rich.len(), 3);
        assert!(zone.rich[2].contains("2001:db8::/32"));
        assert!(zone.others.is_empty());
        let other = sample_zone(
            "drop (active)\n  target: DROP\n  protocols: esp ah\n  source-ports: 68/udp\n",
        );
        assert_eq!(other.target, "DROP");
        assert_eq!(
            other.others,
            [
                ("protocol", "esp".to_string()),
                ("protocol", "ah".to_string()),
                ("source-port", "68/udp".to_string())
            ]
        );
    }

    /// Порты службы читаются при любом порядке атрибутов; ссылка на другую
    /// службу и пропавшее описание делают порты неполными.
    #[test]
    fn the_ports_of_a_service_come_from_its_description() {
        let services = services();
        assert_eq!(services["ssh"].ports, ["22/tcp"]);
        assert!(services["ssh"].complete);
        assert_eq!(services["mixed"].ports, ["1/tcp"]);
        assert!(!services["mixed"].complete);
        assert!(!services["gone"].complete);
    }

    /// Правила зоны: службы, порты и rich rules с адресом и без.
    #[test]
    fn the_rules_of_a_zone_are_read() {
        let rules = firewalld_rules(None, &sample_zone(ZONE), &services());
        let ids: Vec<&str> = rules.iter().map(|rule| rule.id.as_str()).collect();
        assert_eq!(
            &ids[..4],
            [
                "service dhcpv6-client",
                "service ssh",
                "port 8080/tcp",
                "port 1000-2000/udp"
            ]
        );
        assert!(rules
            .iter()
            .all(|rule| rule.parsed && rule.removable && rule.scope == RuleScope::Both));
        assert_eq!(rules[1].service.as_ref().unwrap().ports, ["22/tcp"]);
        assert_eq!(
            (rules[3].ports.as_deref(), rules[3].protocol.as_str()),
            (Some("1000-2000"), "udp")
        );
        let allow = &rules[4];
        assert_eq!(
            (
                allow.action,
                allow.source.as_deref(),
                allow.ports.as_deref(),
                allow.protocol.as_str()
            ),
            (RuleAction::Allow, Some("10.0.0.0/8"), Some("5432"), "tcp")
        );
        assert_eq!(
            (rules[5].action, rules[5].source.as_deref()),
            (RuleAction::Reject, None)
        );
        assert_eq!(
            (rules[6].action, rules[6].source.as_deref()),
            (RuleAction::Deny, Some("2001:db8::/32"))
        );
    }

    /// Rich rule другого вида и служба без описания остаются текстом.
    #[test]
    fn unknown_parts_of_a_zone_are_kept_as_text() {
        let zone = sample_zone("public\n  target: default\n  services: gone mixed\n  ports: weird\n  protocols: esp\n  forward-ports: \n\tport=80:proto=tcp:toport=8080:toaddr=\n\tport=81:proto=tcp:toport=8081:toaddr=10.0.0.9\n  source-ports: \n  rich rules: \n\trule family=\"ipv4\" source address=\"10.0.0.1\" service name=\"ssh\" accept\n\trule priority=\"-5\" port port=\"22\" protocol=\"tcp\" accept\n\trule family=\"ipv4\" source NOT address=\"10.0.0.1\" port port=\"22\" protocol=\"tcp\" drop\n\trule service name=\"gone\" accept\n\trule port port=\"22\" protocol=\"tcp\" log prefix=\"ssh \" accept\n");
        let rules = firewalld_rules(None, &zone, &services());
        let state: Vec<(&str, bool, bool)> = rules
            .iter()
            .map(|rule| (rule.id.as_str(), rule.parsed, rule.removable))
            .collect();
        assert_eq!(
            state,
            [
                ("service gone", false, true),
                ("service mixed", false, true),
                ("port weird", false, false),
                (
                    "rule family=\"ipv4\" source address=\"10.0.0.1\" service name=\"ssh\" accept",
                    true,
                    true
                ),
                (
                    "rule priority=\"-5\" port port=\"22\" protocol=\"tcp\" accept",
                    false,
                    true
                ),
                (
                    "rule family=\"ipv4\" source NOT address=\"10.0.0.1\" port port=\"22\" protocol=\"tcp\" drop",
                    false,
                    true
                ),
                ("rule service name=\"gone\" accept", false, true),
                (
                    "rule port port=\"22\" protocol=\"tcp\" log prefix=\"ssh \" accept",
                    false,
                    true
                ),
                ("protocol esp", false, false),
                (
                    "forward-port port=80:proto=tcp:toport=8080:toaddr=",
                    false,
                    false
                ),
                (
                    "forward-port port=81:proto=tcp:toport=8081:toaddr=10.0.0.9",
                    false,
                    false
                ),
            ]
        );
        assert_eq!(rules.last().unwrap().direction, RuleDirection::Forward);
        assert_eq!(rules[3].service.as_ref().unwrap().name, "ssh");
    }

    /// Правило только в работающих или только в постоянных настройках отмечено.
    #[test]
    fn rules_of_one_configuration_are_marked() {
        let runtime = sample_zone("public\n  services: ssh\n  ports: 8080/tcp 9090/tcp\n");
        let permanent = sample_zone("public\n  services: ssh\n  ports: 8080/tcp 7000/tcp\n");
        let rules = firewalld_rules(Some(&runtime), &permanent, &services());
        let scopes: Vec<(&str, RuleScope)> = rules
            .iter()
            .map(|rule| (rule.id.as_str(), rule.scope))
            .collect();
        assert_eq!(
            scopes,
            [
                ("service ssh", RuleScope::Both),
                ("port 8080/tcp", RuleScope::Both),
                ("port 9090/tcp", RuleScope::Runtime),
                ("port 7000/tcp", RuleScope::Permanent),
            ]
        );
    }

    /// Вывод о порте по правилам UFW.
    fn ufw_access(lines: &[&str], unlisted: UnlistedPorts, port: u16) -> SshAccess {
        let rules: Vec<FirewallRule> = lines.iter().map(|line| ufw(line)).collect();
        ssh_access(
            FirewallProvider::Ufw,
            &rules.iter().collect::<Vec<_>>(),
            unlisted,
            port,
        )
    }

    /// Правила, названные в ответе.
    fn by(ids: &[&str]) -> SshAccess {
        SshAccess::Rules {
            ids: ids.iter().map(|id| id.to_string()).collect(),
        }
    }

    /// Порт SSH открывают правила, которые его называют: портом, списком,
    /// диапазоном или профилем.
    #[test]
    fn the_ssh_port_is_opened_by_rules_that_name_it() {
        let deny = UnlistedPorts::Deny;
        assert_eq!(
            ufw_access(&["ufw allow 22/tcp"], deny, 22),
            by(&["allow 22/tcp"])
        );
        assert_eq!(ufw_access(&["ufw allow 22"], deny, 22), by(&["allow 22"]));
        assert_eq!(
            ufw_access(&["ufw limit 22/tcp"], deny, 22),
            by(&["limit 22/tcp"])
        );
        assert_eq!(
            ufw_access(&["ufw allow 2000:3000/tcp"], deny, 2222),
            by(&["allow 2000:3000/tcp"])
        );
        assert_eq!(ufw_access(&["ufw allow SSH"], deny, 22), by(&["allow SSH"]));
        assert_eq!(
            ufw_access(
                &[
                    "ufw allow from 203.0.113.5 to any port 22 proto tcp",
                    "ufw allow 80/tcp",
                    "ufw allow in on eth0 to any port 22"
                ],
                deny,
                22
            ),
            by(&[
                "allow from 203.0.113.5 to any port 22 proto tcp",
                "allow in on eth0 to any port 22"
            ])
        );
    }

    /// Другой порт, протокол или направление порт SSH не открывают, как и
    /// правило «всё с адреса».
    #[test]
    fn other_rules_do_not_open_the_ssh_port() {
        let deny = UnlistedPorts::Deny;
        for line in [
            "ufw allow 22/udp",
            "ufw allow 80/tcp",
            "ufw allow SSH comment 'x'",
            "ufw allow out 22/tcp",
            "ufw allow from 203.0.113.5",
            "ufw allow in on lo",
            "ufw deny 22/tcp",
            "ufw route allow to 10.9.0.2 port 22 proto tcp",
            "ufw allow to any proto esp",
        ] {
            let port = if line.contains("SSH") { 2222 } else { 22 };
            assert_eq!(ufw_access(&[line], deny, port), SshAccess::Closed, "{line}");
        }
        assert_eq!(ufw_access(&[], deny, 22), SshAccess::Closed);
    }

    /// UFW берёт первое подошедшее правило: запрет для всех выше разрешения
    /// закрывает порт, запрет для адреса — нет.
    #[test]
    fn a_deny_above_an_allow_closes_the_port_in_ufw() {
        let deny = UnlistedPorts::Deny;
        assert_eq!(
            ufw_access(&["ufw deny 22/tcp", "ufw allow 22"], deny, 22),
            SshAccess::Closed
        );
        assert_eq!(
            ufw_access(&["ufw allow 22", "ufw deny 22/tcp"], deny, 22),
            by(&["allow 22"])
        );
        assert_eq!(
            ufw_access(
                &[
                    "ufw deny from 203.0.113.9 to any port 22 proto tcp",
                    "ufw allow 22/tcp"
                ],
                deny,
                22
            ),
            by(&["allow 22/tcp"])
        );
    }

    /// Без правила ответ даёт политика; неразобранное входящее правило
    /// делает ответ неизвестным.
    #[test]
    fn without_a_rule_the_policy_decides() {
        assert_eq!(
            ufw_access(&["ufw allow 80/tcp"], UnlistedPorts::Allow, 22),
            SshAccess::Policy
        );
        assert_eq!(
            ufw_access(&["ufw deny 22/tcp"], UnlistedPorts::Allow, 22),
            SshAccess::Closed
        );
        assert_eq!(
            ufw_access(&[], UnlistedPorts::Unknown, 22),
            SshAccess::Unknown
        );
        assert_eq!(
            ufw_access(
                &["ufw allow 22/tcp", "ufw allow OpenSSH"],
                UnlistedPorts::Deny,
                22
            ),
            SshAccess::Unknown
        );
        // Неразобранное правило другого направления на вход не влияет.
        assert_eq!(
            ufw_access(
                &["ufw allow 22/tcp", "ufw route frobnicate"],
                UnlistedPorts::Deny,
                22
            ),
            by(&["allow 22/tcp"])
        );
    }

    /// В firewalld порт открывают служба, список портов и rich rule, а
    /// запрещающее rich rule сильнее их всех, где бы ни стояло.
    #[test]
    fn firewalld_opens_by_service_port_or_rich_rule() {
        let access = |text: &str, port| {
            let rules = firewalld_rules(None, &sample_zone(text), &services());
            ssh_access(
                FirewallProvider::Firewalld,
                &rules.iter().collect::<Vec<_>>(),
                UnlistedPorts::Deny,
                port,
            )
        };
        assert_eq!(access(ZONE, 22), by(&["service ssh"]));
        assert_eq!(access(ZONE, 8080), by(&["port 8080/tcp"]));
        assert_eq!(access(ZONE, 1500), SshAccess::Closed);
        assert_eq!(
            access(ZONE, 5432),
            by(&[
                "rule family=\"ipv4\" source address=\"10.0.0.0/8\" port port=\"5432\" protocol=\"tcp\" accept"
            ])
        );
        assert_eq!(access(ZONE, 8081), SshAccess::Closed);
        assert_eq!(
            access(
                "public\n  services: ssh\n  ports: 6000-6010/tcp\n  rich rules: \n\trule port port=\"22\" protocol=\"tcp\" drop\n",
                22
            ),
            SshAccess::Closed
        );
        assert_eq!(
            access(
                "public\n  services: ssh\n  ports: 6000-6010/tcp\n  rich rules: \n\trule port port=\"22\" protocol=\"tcp\" drop\n",
                6005
            ),
            by(&["port 6000-6010/tcp"])
        );
        assert_eq!(
            access("public\n  services: ssh gone\n", 22),
            SshAccess::Unknown
        );
    }
}
