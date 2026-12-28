//! Чтение `~/.ssh/config` для формы сервера: какие имена в нём есть и с какими
//! настройками к ним подключился бы `ssh`.
//!
//! Правила те же, что у OpenSSH: блоки просматриваются по порядку, и действует
//! первое найденное значение, поэтому общие настройки `Host *` обычно стоят в
//! конце. Условия `Match` не вычисляются: `Match exec` запускает команды. По той
//! же причине не вызывается и сам `ssh -G`. Файл только читается.

use crate::private_keys;
use crate::private_keys::SshKey;
use crate::wildcard;
use serde::Serialize;
use std::collections::BTreeSet;
use std::fs;
use std::io::Read as _;
use std::path::{Path, PathBuf};

/// Что для формы сервера нашлось в `~/.ssh`.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SshSources {
    pub keys: Vec<SshKey>,
    pub entries: Vec<SshConfigEntry>,
}

/// Имя из `~/.ssh/config` с настройками, с которыми к нему подключился бы `ssh`.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SshConfigEntry {
    pub alias: String,
    /// Без `HostName` адресом служит само имя.
    pub host: String,
    pub username: Option<String>,
    pub port: u16,
    pub key_path: Option<String>,
    /// Вход через агент, если запись ведёт к нему.
    pub agent: Option<SshConfigAgent>,
    pub jump: Option<SshConfigJump>,
    /// В файле есть то, что приложение не вычисляет: условия `Match`, своя
    /// программа подключения, недоступный файл. Настройки могут отличаться.
    pub partial: bool,
}

/// Каким агентом и ключом входит запись `~/.ssh/config`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SshConfigAgent {
    /// Адрес из `IdentityAgent`; `None` — системный агент.
    pub path: Option<String>,
    /// Открытый ключ, на который указывает `IdentityFile`; без него ключ
    /// выбирает пользователь.
    pub key: Option<String>,
}

/// Промежуточный сервер из `ProxyJump`.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SshConfigJump {
    /// Как он записан в файле.
    pub name: String,
    pub host: String,
    pub username: Option<String>,
    pub port: u16,
    /// Промежуточных серверов несколько, этот из них последний.
    pub several: bool,
}

/// Глубина вложенных `Include`, как у OpenSSH.
const INCLUDE_DEPTH: usize = 16;
/// Предел размера одного файла: настройки такими большими не бывают.
const FILE_LIMIT: u64 = 1024 * 1024;

/// Одна строка файла, разобранная по смыслу.
enum Line {
    /// `Host`: к каким именам относятся строки ниже.
    Host(Vec<String>),
    /// `Match all` относится ко всем, остальные условия здесь не вычисляются.
    Match { all: bool },
    /// Содержимое подключённых файлов на том месте, где стоит `Include`.
    Include(Vec<Vec<Line>>),
    /// Файл, который подключить не удалось.
    Skipped,
    /// Настройка: имя в нижнем регистре и её значения.
    Set(String, Vec<String>),
}

/// Как `ssh` доходит до сервера: из двух настроек действует та, что раньше.
enum Proxy {
    /// `ProxyJump`: промежуточные серверы через запятую.
    Jump(String),
    /// `ProxyCommand`: своя программа, приложение таких не запускает.
    Command,
    /// `none`: напрямую, и ниже это не изменить.
    Direct,
}

/// Настройки одного имени; первое найденное значение не меняется.
#[derive(Default)]
struct Found {
    host: Option<String>,
    username: Option<String>,
    port: Option<u16>,
    key_path: Option<String>,
    agent: Option<String>,
    proxy: Option<Proxy>,
    /// Встретилось то, что приложение не вычисляет.
    partial: bool,
}

/// Читает настройки из папки `~/.ssh`. Нет файла — нет и записей.
pub(crate) fn read(ssh_dir: &Path) -> Vec<SshConfigEntry> {
    let home = ssh_dir.parent().unwrap_or(ssh_dir);
    match read_file(&ssh_dir.join("config")) {
        Some(text) => entries(&lines(&text, ssh_dir, home, 0), home),
        None => Vec::new(),
    }
}

/// Обычный файл не больше предела; `None`, если прочитать его нельзя.
fn read_file(path: &Path) -> Option<String> {
    // Канал или устройство читались бы без конца, поэтому вид проверяется до открытия.
    if !fs::metadata(path).ok()?.is_file() {
        return None;
    }
    let mut bytes = Vec::new();
    let file = fs::File::open(path).ok()?;
    file.take(FILE_LIMIT + 1).read_to_end(&mut bytes).ok()?;
    (bytes.len() as u64 <= FILE_LIMIT).then(|| String::from_utf8_lossy(&bytes).into_owned())
}

/// Делит строку на слова: кавычки держат пробелы, `\` защищает кавычку, а `#` в
/// начале слова начинает пояснение.
fn words(text: &str) -> Vec<String> {
    let mut words = Vec::new();
    let mut letters = text.chars().peekable();
    loop {
        while letters.next_if(|letter| letter.is_whitespace()).is_some() {}
        if letters.peek().is_none_or(|letter| *letter == '#') {
            return words;
        }
        let mut word = String::new();
        let mut quote = None;
        while let Some(letter) = letters.next() {
            match letter {
                '\\' if letters.peek().is_some_and(|next| {
                    matches!(next, '"' | '\'' | '\\') || (*next == ' ' && quote.is_none())
                }) =>
                {
                    word.extend(letters.next());
                }
                '"' | '\'' if quote == Some(letter) => quote = None,
                '"' | '\'' if quote.is_none() => quote = Some(letter),
                _ if quote.is_none() && letter.is_whitespace() => break,
                _ => word.push(letter),
            }
        }
        words.push(word);
    }
}

/// Делит строку на имя настройки и её значения; между ними пробел или `=`.
fn setting(line: &str) -> Option<(String, Vec<String>)> {
    let line = line.trim();
    if line.is_empty() || line.starts_with('#') {
        return None;
    }
    let end = line
        .find(|letter: char| letter.is_whitespace() || letter == '=')
        .unwrap_or(line.len());
    let (name, rest) = line.split_at(end);
    let rest = rest.trim_start();
    let rest = rest.strip_prefix('=').unwrap_or(rest);
    Some((name.to_ascii_lowercase(), words(rest)))
}

/// Разбирает текст файла вместе с тем, что он подключает.
fn lines(text: &str, ssh_dir: &Path, home: &Path, depth: usize) -> Vec<Line> {
    let mut found = Vec::new();
    for line in text.lines() {
        let Some((name, values)) = setting(line) else {
            continue;
        };
        found.push(match name.as_str() {
            "host" => Line::Host(values),
            "match" => Line::Match {
                all: values.len() == 1 && values[0].eq_ignore_ascii_case("all"),
            },
            "include" if depth >= INCLUDE_DEPTH => Line::Skipped,
            "include" => Line::Include(
                values
                    .iter()
                    .flat_map(|value| match home_path(value, home) {
                        // Наборы `[...]` и `%u` понимает `ssh`, но не приложение.
                        Some(path) if !value.contains(['[', '%']) => included(&path, ssh_dir)
                            .iter()
                            .map(|path| match read_file(path) {
                                Some(text) => lines(&text, ssh_dir, home, depth + 1),
                                None => vec![Line::Skipped],
                            })
                            .collect(),
                        _ => vec![vec![Line::Skipped]],
                    })
                    .collect(),
            ),
            _ => Line::Set(name, values),
        });
    }
    found
}

/// Файлы, которые называет `Include`: путь от `~/.ssh` или полный, с шаблонами. Ненайденное
/// OpenSSH пропускает молча.
fn included(path: &Path, ssh_dir: &Path) -> Vec<PathBuf> {
    // Полный путь `join` оставляет как есть.
    let path = ssh_dir.join(path);
    let mut found = vec![PathBuf::new()];
    for part in path.components() {
        let name = part.as_os_str().to_string_lossy();
        if !name.contains(['*', '?']) {
            for folder in &mut found {
                folder.push(part);
            }
            continue;
        }
        found = found
            .iter()
            .flat_map(|folder| {
                let mut names: Vec<PathBuf> = fs::read_dir(folder)
                    .into_iter()
                    .flatten()
                    .flatten()
                    .filter(|entry| {
                        let entry = entry.file_name();
                        let entry = entry.to_string_lossy();
                        // Скрытые файлы звёздочка не называет, как и в оболочке.
                        (name.starts_with('.') || !entry.starts_with('.'))
                            && wildcard::matches(name.as_bytes(), entry.as_bytes())
                    })
                    .map(|entry| entry.path())
                    .collect();
                names.sort();
                names
            })
            .collect();
    }
    found.retain(|path| path.exists());
    found
}

/// Путь с раскрытыми `~/` и `${HOME}`. С другими переменными и чужой домашней
/// папкой (`~bob/`) путь не вычислить, и ответа нет.
fn home_path(value: &str, home: &Path) -> Option<PathBuf> {
    let value = value.replace("${HOME}", &home.to_string_lossy());
    let path = match value.strip_prefix("~/") {
        Some(rest) => home.join(rest),
        None if value.starts_with('~') || value.contains("${") => return None,
        None => PathBuf::from(value),
    };
    // Собирается по частям: в Windows разделители иначе остались бы вперемешку.
    Some(path.components().collect())
}

/// Имена без шаблонов из всех `Host`, в том числе в подключённых файлах. С пробелом
/// внутри имя не примет и сам `ssh`.
fn aliases(lines: &[Line], found: &mut BTreeSet<String>) {
    for line in lines {
        match line {
            Line::Host(patterns) => found.extend(
                patterns
                    .iter()
                    .filter(|name| !name.is_empty() && !name.contains(['*', '?', '!', ' ', '\t']))
                    .cloned(),
            ),
            Line::Include(files) => files.iter().for_each(|file| aliases(file, found)),
            _ => {}
        }
    }
}

/// Относится ли `Host` с такими шаблонами к имени. Сработавшее отрицание
/// отменяет всю строку.
fn covers(patterns: &[String], alias: &str) -> bool {
    let mut covered = false;
    for pattern in patterns {
        let (negated, pattern) = match pattern.strip_prefix('!') {
            Some(pattern) => (true, pattern),
            None => (false, pattern.as_str()),
        };
        if wildcard::matches(pattern.as_bytes(), alias.as_bytes()) {
            if negated {
                return false;
            }
            covered = true;
        }
    }
    covered
}

/// Собирает настройки имени. `reachable` — относится ли к нему место, на котором
/// стоит `Include`: внутри чужого блока не действуют и собственные `Host`
/// подключённого файла.
fn collect(lines: &[Line], alias: &str, reachable: bool, found: &mut Found) {
    let mut active = reachable;
    for line in lines {
        match line {
            Line::Host(patterns) => active = reachable && covers(patterns, alias),
            Line::Match { all } => {
                active = reachable && *all;
                found.partial |= reachable && !all;
            }
            Line::Include(files) => files
                .iter()
                .for_each(|file| collect(file, alias, active, found)),
            Line::Skipped => found.partial |= active,
            Line::Set(name, values) if active => found.set(name, values),
            Line::Set(..) => {}
        }
    }
}

impl Found {
    /// Запоминает настройку, если она нужна форме и ещё не встречалась.
    fn set(&mut self, name: &str, values: &[String]) {
        let Some(value) = values.first().filter(|value| !value.is_empty()) else {
            return;
        };
        let none = value.eq_ignore_ascii_case("none");
        match name {
            "hostname" if self.host.is_none() => self.host = Some(value.clone()),
            "user" if self.username.is_none() => self.username = Some(value.clone()),
            "identityfile" if self.key_path.is_none() => self.key_path = Some(value.clone()),
            "identityagent" if self.agent.is_none() => self.agent = Some(value.clone()),
            "proxyjump" | "proxycommand" if self.proxy.is_some() => {}
            "proxyjump" | "proxycommand" if none => self.proxy = Some(Proxy::Direct),
            "proxyjump" => self.proxy = Some(Proxy::Jump(value.clone())),
            "proxycommand" => {
                self.proxy = Some(Proxy::Command);
                self.partial = true;
            }
            "port" if self.port.is_none() => match value.parse() {
                Ok(port) if port > 0 => self.port = Some(port),
                _ => self.partial = true,
            },
            _ => {}
        }
    }
}

/// Настройки одного имени, как их применил бы `ssh`.
fn resolve(lines: &[Line], alias: &str) -> Found {
    let mut found = Found::default();
    collect(lines, alias, true, &mut found);
    found
}

/// Подставляет вместо знаков процента то, что известно и здесь. С остальными
/// значение не вычислить, и ответа нет.
fn expand(value: &str, host: &str, user: Option<&str>, home: &Path) -> Option<String> {
    let mut expanded = String::new();
    let mut letters = value.chars();
    while let Some(letter) = letters.next() {
        if letter != '%' {
            expanded.push(letter);
            continue;
        }
        match letters.next()? {
            '%' => expanded.push('%'),
            'h' => expanded.push_str(host),
            'd' => expanded.push_str(&home.to_string_lossy()),
            'r' => expanded.push_str(user?),
            _ => return None,
        }
    }
    Some(expanded)
}

/// Последний из промежуточных серверов: он ближе всех к цели.
fn jump(lines: &[Line], value: &str) -> SshConfigJump {
    let name = value.rsplit(',').next().unwrap_or(value).trim();
    let address = name.strip_prefix("ssh://").unwrap_or(name);
    let (user, address) = match address.rsplit_once('@') {
        Some((user, address)) => (Some(user.to_string()), address),
        None => (None, address),
    };
    let (host, port) = match address.strip_prefix('[').and_then(|v| v.split_once(']')) {
        Some((host, rest)) => (host, rest.strip_prefix(':')),
        // Больше одного двоеточия — это адрес IPv6 без порта.
        None => match address.split_once(':') {
            Some((host, port)) if !port.contains(':') => (host, Some(port)),
            _ => (address, None),
        },
    };
    // Промежуточный сервер сам бывает именем из этого же файла.
    let known = resolve(lines, host);
    SshConfigJump {
        name: name.to_string(),
        host: known
            .host
            .and_then(|value| expand(&value, host, None, Path::new("")))
            .unwrap_or_else(|| host.to_string()),
        username: user.or(known.username),
        port: port
            .and_then(|port| port.parse().ok())
            .or(known.port)
            .unwrap_or(22),
        several: value.contains(','),
    }
}

/// Настройки имени в том виде, в каком их берёт форма.
fn entry(lines: &[Line], alias: String, home: &Path) -> SshConfigEntry {
    let found = resolve(lines, &alias);
    let user = found.username.as_deref();
    let mut partial = found.partial;
    let host = match found.host {
        Some(value) => expand(&value, &alias, user, home).unwrap_or_else(|| {
            partial = true;
            alias.clone()
        }),
        None => alias.clone(),
    };
    let key_path = found
        .key_path
        .filter(|path| !path.eq_ignore_ascii_case("none"))
        .and_then(|path| {
            let expanded = expand(&path, &host, user, home).and_then(|path| home_path(&path, home));
            partial |= expanded.is_none();
            expanded
        })
        .map(|path| path.to_string_lossy().into_owned());
    // `none` запрещает агента, `SSH_AUTH_SOCK` значит системный, а значение
    // другой переменной приложению неизвестно.
    let named = found.agent.as_deref();
    let forbidden = named.is_some_and(|value| value.eq_ignore_ascii_case("none"));
    let agent_path = named
        .filter(|value| !forbidden && *value != "SSH_AUTH_SOCK")
        .and_then(|value| {
            let path = (!value.starts_with('$'))
                .then(|| expand(value, &host, user, home))
                .flatten()
                .and_then(|value| home_path(&value, home));
            partial |= path.is_none();
            path
        })
        .map(|path| path.to_string_lossy().into_owned());
    let public = key_path
        .as_deref()
        .and_then(|path| private_keys::public_key(Path::new(path)));
    // Файл закрытого ключа важнее агента: `IdentityAgent` часто стоит в
    // `Host *` и сменил бы способ входа у всех серверов.
    let asks_agent = public.is_some() || (named.is_some() && key_path.is_none());
    let agent = (asks_agent && !forbidden).then_some(SshConfigAgent {
        path: agent_path,
        key: public,
    });
    let jump = match found.proxy {
        Some(Proxy::Jump(value)) => Some(jump(lines, &value)),
        _ => None,
    };
    SshConfigEntry {
        alias,
        host,
        username: found.username,
        port: found.port.unwrap_or(22),
        key_path: key_path.filter(|_| agent.is_none()),
        agent,
        jump,
        partial,
    }
}

/// Все записи файла по алфавиту.
fn entries(lines: &[Line], home: &Path) -> Vec<SshConfigEntry> {
    let mut names = BTreeSet::new();
    aliases(lines, &mut names);
    names
        .into_iter()
        .map(|alias| entry(lines, alias, home))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::process::Command;

    /// Временная папка вместо домашней; настоящая `~/.ssh` тестам не нужна.
    struct Home(PathBuf);

    impl Home {
        /// Создаёт папку с файлами внутри `.ssh`.
        fn new(files: &[(&str, &str)]) -> Self {
            let home = Self(std::env::temp_dir().join(format!("sbx-cfg-{}", uuid::Uuid::new_v4())));
            for (name, text) in files {
                let path = home.ssh().join(name);
                fs::create_dir_all(path.parent().unwrap()).unwrap();
                fs::write(path, text).unwrap();
            }
            home
        }

        /// Папка с настройками SSH.
        fn ssh(&self) -> PathBuf {
            self.0.join(".ssh")
        }

        /// Запись с таким именем.
        fn entry(&self, alias: &str) -> SshConfigEntry {
            read(&self.ssh())
                .into_iter()
                .find(|entry| entry.alias == alias)
                .unwrap()
        }
    }

    impl Drop for Home {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    /// Образцы, на которых прежний разбор расходился с OpenSSH.
    const SAMPLE: &str = r#"
# Общие правила
Host equals
    HostName=10.0.0.1
    User = anna
host "quoted name" quoted
    hostname "10.0.0.2"
    IdentityAgent /run/first.sock
    IdentityAgent /run/second.sock
    IdentityFile "~/.ssh/my key"
Host first
    Port 2200
    Port 2201
Host jumped
    HostName jumped.example
    ProxyJump ops@gate:2022
Host far
    ProxyJump first,equals
Host gate
    HostName gate.example
    User keeper
Host bare # пояснение
Host *.lab !secret.lab
    User lab
Host web.lab secret.lab
    HostName %h.example
    IdentityFile %d/.ssh/%r@%h
Host direct
    ProxyJump none
Host *
    User common
    Port 2222
    ProxyJump gate
"#;

    /// Действует первое значение, `Host *` дополняет остальные, а кавычки, `=`
    /// и пояснения понимаются как в OpenSSH.
    #[test]
    fn values_follow_the_order_of_the_file() {
        let home = Home::new(&[("config", SAMPLE)]);
        let equals = home.entry("equals");
        assert_eq!(
            (
                equals.host.as_str(),
                equals.username.as_deref(),
                equals.port
            ),
            ("10.0.0.1", Some("anna"), 2222)
        );
        let quoted = home.entry("quoted");
        assert_eq!(quoted.host, "10.0.0.2");
        assert_eq!(
            quoted.key_path,
            Some(home.ssh().join("my key").to_string_lossy().into_owned())
        );
        assert_eq!(home.entry("first").port, 2200);
        assert_eq!(home.entry("bare").host, "bare");
        assert_eq!(home.entry("web.lab").username.as_deref(), Some("lab"));
        assert_eq!(home.entry("secret.lab").username.as_deref(), Some("common"));
        assert!(read(&home.ssh()).iter().all(|entry| !entry.partial));
    }

    /// Ближайший к цели промежуточный сервер, в том числе по имени из файла.
    #[test]
    fn a_jump_is_resolved() {
        let home = Home::new(&[("config", SAMPLE)]);
        let jump = home.entry("jumped").jump.unwrap();
        assert_eq!(jump.name, "ops@gate:2022");
        assert_eq!(jump.host, "gate.example");
        assert_eq!(jump.username.as_deref(), Some("ops"));
        assert_eq!((jump.port, jump.several), (2022, false));
        let far = home.entry("far").jump.unwrap();
        assert_eq!((far.host.as_str(), far.several), ("10.0.0.1", true));
        assert!(home.entry("direct").jump.is_none());
    }

    /// Условие `Match` не вычисляется и чужим записям значений не отдаёт.
    #[test]
    fn a_condition_is_skipped_and_named() {
        let home = Home::new(&[(
            "config",
            "Host web\n Port 2200\nMatch exec \"touch /tmp/no\"\n User evil\nMatch all\n User all\n",
        )]);
        let web = home.entry("web");
        assert_eq!(web.username.as_deref(), Some("all"));
        assert!(web.partial);
        let home = Home::new(&[(
            "config",
            "Host a\n ProxyCommand nc %h %p\nHost b\n IdentityFile ~/%C\nHost c\n",
        )]);
        assert!(home.entry("a").partial);
        assert!(home.entry("b").partial && home.entry("b").key_path.is_none());
        assert!(!home.entry("c").partial);
    }

    /// Подключённые файлы читаются на своём месте; круг из `Include` не вешает
    /// приложение, а папка вместо файла названа неполной записью.
    #[test]
    fn included_files_are_read_in_place() {
        let home = Home::new(&[
            ("config", "Include conf.d/*\nHost *\n User common\n"),
            ("conf.d/10-a", "Host a\n User first\n"),
            ("conf.d/20-b", "Host a\n User second\nHost b\n"),
            ("conf.d/.hidden", "Host hidden\n"),
        ]);
        assert_eq!(home.entry("a").username.as_deref(), Some("first"));
        assert_eq!(home.entry("b").username.as_deref(), Some("common"));
        assert_eq!(read(&home.ssh()).len(), 2);

        let home = Home::new(&[("config", "Include config\nHost a\n Include sub\n")]);
        fs::create_dir(home.ssh().join("sub")).unwrap();
        assert!(home.entry("a").partial);
        assert!(read(Path::new("/nonexistent/.ssh")).is_empty());
    }

    /// Переменные, чужие домашние папки и наборы `[...]` приложение не
    /// вычисляет, но молча их не пропускает. Свою домашнюю папку оно знает.
    #[test]
    fn what_is_not_evaluated_is_named() {
        let home = Home::new(&[(
            "config",
            "Host own\n IdentityFile ${HOME}/.ssh/work\nHost other\n IdentityFile ${KEYS}/work\nHost user\n IdentityFile ~bob/.ssh/work\nHost set\n Include conf.d/[0-9]*\nHost token\n Include %u.conf\nHost plain\n",
        )]);
        let own = home.entry("own");
        assert_eq!(
            own.key_path,
            Some(home.ssh().join("work").to_string_lossy().into_owned())
        );
        for alias in ["other", "user"] {
            let entry = home.entry(alias);
            assert!(entry.partial && entry.key_path.is_none(), "{alias}");
        }
        assert!(home.entry("set").partial && home.entry("token").partial);
        assert!(!own.partial && !home.entry("plain").partial);
    }

    /// Агент нужен там, где ключ не лежит файлом: по `IdentityAgent` или по
    /// открытому ключу. Закрытый ключ важнее общего агента.
    #[test]
    fn an_agent_is_recognised() {
        let mut blob = Vec::new();
        crate::ssh_agent::put(&mut blob, b"ssh-ed25519");
        crate::ssh_agent::put(&mut blob, &[7; 32]);
        let name = "work key".to_string();
        let public = crate::ssh_agent::public_line(&crate::ssh_agent::AgentKey { blob, name });
        let home = Home::new(&[
            (
                "config",
                "Host system\n IdentityAgent SSH_AUTH_SOCK\nHost none\n IdentityAgent none\n IdentityFile ~/.ssh/id.pub\nHost other\n IdentityAgent $MY_AGENT\nHost public\n IdentityFile ~/.ssh/id.pub\nHost file\n IdentityFile ~/.ssh/id\nHost plain\nHost *\n IdentityAgent \"~/My Agent/%r.sock\"\n User anna\n",
            ),
            ("id.pub", &format!("{public}\n")),
            ("id", "-----BEGIN PRIVATE KEY-----\nAAAA\n-----END PRIVATE KEY-----\n"),
        ]);
        let own = home
            .0
            .join("My Agent")
            .join("anna.sock")
            .to_string_lossy()
            .into_owned();
        let agent = |path: Option<&str>, key: Option<&str>| {
            Some(SshConfigAgent {
                path: path.map(str::to_string),
                key: key.map(str::to_string),
            })
        };
        assert_eq!(home.entry("plain").agent, agent(Some(&own), None));
        assert_eq!(home.entry("system").agent, agent(None, None));
        let public_entry = home.entry("public");
        assert_eq!(public_entry.agent, agent(Some(&own), Some(&public)));
        assert_eq!(public_entry.key_path, None);
        for alias in ["none", "file"] {
            let entry = home.entry(alias);
            assert!(entry.agent.is_none() && entry.key_path.is_some(), "{alias}");
        }
        let other = home.entry("other");
        assert!(other.partial && other.agent == agent(None, None));
        assert!(!home.entry("plain").partial && !home.entry("system").partial);
    }

    /// Ответ `ssh -G` на имя: адрес, пользователь, порт, промежуточный сервер и
    /// агент.
    fn openssh(config: &Path, alias: &str) -> Option<[String; 5]> {
        let output = Command::new("ssh")
            .args(["-G", "-F"])
            .arg(config)
            .arg(alias)
            .output()
            .ok()?;
        let text = String::from_utf8_lossy(&output.stdout).into_owned();
        let value = |name: &str| {
            text.lines()
                .find_map(|line| line.strip_prefix(name)?.strip_prefix(' '))
                .unwrap_or("")
                .to_string()
        };
        assert!(output.status.success(), "ssh -G {alias}: {text}");
        Some(["hostname", "user", "port", "proxyjump", "identityagent"].map(value))
    }

    /// Образцы читаются так же, как их читает установленный `ssh`. Без него
    /// сверять не с чем, и тест ничего не проверяет.
    #[test]
    fn the_answers_are_the_same_as_of_openssh() {
        let nested = "Host inner\n Port 7000\nHost outer\n User nested\n";
        let home = Home::new(&[("config", ""), ("nested", nested)]);
        // `Include` у файла из `-F` считается от `~/.ssh`, поэтому путь полный.
        let include = home.ssh().join("nested").display().to_string();
        let more = format!(
            "Host outer\n Include \"{include}\"\n Port 7001\n{SAMPLE}\nMatch all\n Port 9\n"
        );
        let config = home.ssh().join("config");
        fs::write(&config, more).unwrap();
        let entries = read(&home.ssh());
        let lines = super::lines(
            &fs::read_to_string(&config).unwrap(),
            &home.ssh(),
            &home.0,
            0,
        );
        assert_eq!(entries.len(), 12);
        for entry in entries {
            let Some(expected) = openssh(&config, &entry.alias) else {
                eprintln!("SKIPPED: ssh is not installed");
                return;
            };
            let jump = entry.jump.map(|jump| jump.name).unwrap_or_default();
            // Ключ `quoted` — файл, которого нет, поэтому агент виден по разбору.
            let agent = resolve(&lines, &entry.alias).agent.unwrap_or_default();
            let expected_jump = expected[3].rsplit(',').next().unwrap_or("").to_string();
            assert_eq!(
                [
                    entry.host,
                    entry.username.unwrap_or_default(),
                    entry.port.to_string(),
                    jump,
                    agent
                ],
                [
                    expected[0].clone(),
                    expected[1].clone(),
                    expected[2].clone(),
                    expected_jump,
                    expected[4].clone()
                ],
                "{}",
                entry.alias
            );
        }
    }
}
