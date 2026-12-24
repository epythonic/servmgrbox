//! Что сервер говорит о входе по ключу: часы, права на пути к файлу ключей
//! (`scripts/key_access.sh`) и настройки sshd (`scripts/sshd_settings.sh`).
//!
//! Настройки читаются от root и отдельно от списка ключей: sudo бывает
//! медленным или недоступным, а ключи видны и без него.

use super::verdict::{parse_banner, Clock, KeyPlace, PathRights, SshServer};
use crate::models::{KeySettings, ServerProfile, SettingsGap, SshProgram, SshdSettings};
use crate::script_output::{new_mark, sections};
use crate::ssh::{is_control_error, SshClient};
use crate::storage::Store;
use crate::sudo::{execute_privileged_posix_script_bounded, root_method};
use chrono::NaiveDateTime;

/// Скрипт, который сообщает факты о входе по ключу.
const ACCESS_SCRIPT: &str = include_str!("../scripts/key_access.sh");
/// Скрипт, который спрашивает настройки у самого sshd.
const SETTINGS_SCRIPT: &str = include_str!("../scripts/sshd_settings.sh");
/// Предел вывода обоих скриптов: настройки занимают несколько килобайтов.
const OUTPUT_LIMIT: usize = 128 * 1024;
/// Наименьший размер RSA, если sshd старше настройки `RequiredRSASize`.
const DEFAULT_RSA_SIZE: u32 = 1024;

/// Факты о сервере, от которых зависят вердикты.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Access {
    pub server: SshServer,
    pub clock: Option<Clock>,
    pub place: KeyPlace,
    /// Адрес клиента, адрес и порт сервера.
    connection: Vec<String>,
}

#[cfg(test)]
impl Access {
    /// Сервер, у которого с правами всё в порядке, в это время.
    pub(super) fn for_tests(server: SshServer, now: NaiveDateTime) -> Self {
        Self {
            server,
            clock: Some(Clock {
                local: now,
                utc: now,
            }),
            place: KeyPlace::default(),
            connection: Vec::new(),
        }
    }
}

/// Разбирает вывод `key_access.sh`. Чего в нём нет, остаётся неизвестным.
fn parse_access(output: &str, mark: &str, server: SshServer) -> Access {
    let parts = sections(output, mark);
    let lines = |name: &str| parts.get(name).cloned().unwrap_or_default();
    let time = |line: Option<&&str>| {
        line.and_then(|line| NaiveDateTime::parse_from_str(line, "%Y%m%d%H%M%S").ok())
    };
    let clock = lines("clock");
    let clock = time(clock.first())
        .zip(time(clock.get(1)))
        .map(|(local, utc)| Clock { local, utc });
    let user = lines("user");
    let mut homes = user
        .iter()
        .skip(2)
        .filter(|home| home.starts_with('/'))
        .map(ToString::to_string)
        .collect::<Vec<_>>();
    homes.dedup();
    let path = lines("path")
        .iter()
        .filter_map(|line| {
            let mut fields = line.splitn(4, ' ');
            Some(PathRights {
                owner: fields.next()?.parse().ok()?,
                mode: u32::from_str_radix(fields.next()?, 8).ok()?,
                group: fields.next()?.parse().ok()?,
                path: fields.next()?.to_string(),
            })
        })
        .collect();
    let connection = lines("connection")
        .first()
        .map(|line| {
            line.split_whitespace()
                .enumerate()
                // Порт клиента для настроек не важен.
                .filter(|(index, _)| *index != 1)
                .map(|(_, field)| field.to_string())
                .collect()
        })
        .unwrap_or_default();
    Access {
        server,
        clock,
        place: KeyPlace {
            user: user
                .first()
                .and_then(|id| id.parse().ok())
                .unwrap_or_default(),
            name: user.get(1).copied().unwrap_or_default().to_string(),
            homes,
            debian: lines("debian").first() == Some(&"yes"),
            private_groups: lines("groups")
                .iter()
                .filter_map(|line| line.strip_suffix(" private")?.parse().ok())
                .collect(),
            path,
        },
        connection,
    }
}

/// Спрашивает у сервера всё, от чего зависят вердикты, кроме настроек sshd.
pub(super) fn read_access(client: &mut SshClient) -> Result<Access, String> {
    let server = parse_banner(client.server_banner().as_deref());
    let mark = new_mark();
    let output = client.exec_posix_script_bounded(ACCESS_SCRIPT, &[&mark], OUTPUT_LIMIT)?;
    Ok(parse_access(&output, &mark, server))
}

/// Разбирает ответ `sshd -T` для этого пользователя. `None`, если это не
/// настройки. OpenSSH 10.6 печатает слова с прописными буквами, прежние — без.
fn parse_settings(lines: &[&str], user: &str) -> Option<SshdSettings> {
    let value = |name: &str| {
        lines.iter().find_map(|line| {
            let (word, value) = line.split_once(' ')?;
            word.eq_ignore_ascii_case(name).then_some(value.trim())
        })
    };
    let is_on = |name: &str| value(name).map(|value| value.eq_ignore_ascii_case("yes"));
    // Без этих двух слов ответ не похож на настройки, и судить по нему нельзя.
    let pubkey = is_on("pubkeyauthentication")?;
    let key_files = value("authorizedkeysfile")?
        .split_whitespace()
        .map(str::to_string)
        .collect();
    let methods = value("authenticationmethods").unwrap_or("any");
    let enough = |accepted: &[&str]| {
        methods.split_whitespace().any(|list| {
            list.eq_ignore_ascii_case("any")
                || accepted.iter().any(|method| {
                    // Метод бывает с устройством: `keyboard-interactive:pam`.
                    list.split(':').next() == Some(*method) && !list.contains(',')
                })
        })
    };
    let typed = is_on("passwordauthentication").unwrap_or(true) && enough(&["password"]);
    let asked = is_on("kbdinteractiveauthentication")
        .or_else(|| is_on("challengeresponseauthentication"))
        .unwrap_or(false)
        && enough(&["keyboard-interactive"]);
    let root_may = user != "root"
        || value("permitrootlogin").is_some_and(|value| value.eq_ignore_ascii_case("yes"));
    Some(SshdSettings {
        key_files,
        key_command: value("authorizedkeyscommand")
            .is_some_and(|command| !command.is_empty() && !command.eq_ignore_ascii_case("none")),
        pubkey,
        key_alone: enough(&["publickey"]),
        password: root_may && (typed || asked),
        strict_modes: is_on("strictmodes").unwrap_or(true),
        required_rsa_size: value("requiredrsasize")
            .and_then(|size| size.parse().ok())
            .unwrap_or(DEFAULT_RSA_SIZE),
        algorithms: value("pubkeyacceptedalgorithms")
            .or_else(|| value("pubkeyacceptedkeytypes"))
            .map(|list| list.split(',').map(str::to_string).collect())
            .unwrap_or_default(),
    })
}

/// Читает настройки sshd для подключённого пользователя. Недоступность root и
/// отказ sshd — не ошибка чтения, а ответ «неизвестны» с причиной.
pub(super) fn read_settings(
    client: &mut SshClient,
    profile: &ServerProfile,
    store: &Store,
) -> Result<KeySettings, String> {
    let unknown = |reason, detail| Ok(KeySettings::Unknown { reason, detail });
    let access = read_access(client)?;
    if access.server.program != SshProgram::OpenSsh {
        return unknown(SettingsGap::NotOpenSsh, String::new());
    }
    // Сбой связи виден уже здесь, и дальше отказ означает только sudo.
    root_method(client)?;
    let mark = new_mark();
    let mut arguments = vec![mark.as_str(), access.place.name.as_str()];
    arguments.extend(access.connection.iter().map(String::as_str));
    let output = match execute_privileged_posix_script_bounded(
        client,
        profile,
        store,
        SETTINGS_SCRIPT,
        &arguments,
        OUTPUT_LIMIT,
    ) {
        Ok(output) => output,
        Err(error) if is_control_error(&error) => return Err(error),
        Err(error) => return unknown(SettingsGap::NeedsRoot, error),
    };
    let parts = sections(&output, &mark);
    match parts
        .get("settings")
        .and_then(|lines| parse_settings(lines, &access.place.name))
    {
        Some(settings) => Ok(KeySettings::Read { settings }),
        None => {
            let detail = parts
                .get("failed")
                .map(|lines| lines.join("\n"))
                .unwrap_or_default();
            unknown(
                SettingsGap::Failed,
                crate::ssh::sanitize_remote_message(&detail),
            )
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SERVER: SshServer = SshServer {
        program: SshProgram::OpenSsh,
        utc_expiry: true,
    };

    /// Ответ скрипта разбирается целиком.
    #[test]
    fn the_facts_are_read_from_the_script() {
        let output = "motd\nM clock\n20261224120000\n20261224090000\nM user\n1000\nu\n/home/u\n/data/u\nM connection\n10.0.0.5 5000 10.0.0.9 22\nM debian\nyes\nM path\n1000 600 1000 /data/u/.ssh/authorized_keys\n1000 2775 33 /data/u/two words\nM groups\n1000 private\n33 shared\n";
        let access = parse_access(output, "M", SERVER);
        let clock = access.clock.unwrap();
        assert_eq!(clock.local.to_string(), "2026-12-24 12:00:00");
        assert_eq!(clock.utc.to_string(), "2026-12-24 09:00:00");
        assert_eq!(access.place.user, 1000);
        assert_eq!(access.place.name, "u");
        assert_eq!(access.place.homes, ["/home/u", "/data/u"]);
        assert!(access.place.debian);
        assert_eq!(access.place.private_groups, [1000]);
        assert_eq!(access.place.path[1].mode, 0o2775);
        assert_eq!(access.place.path[1].path, "/data/u/two words");
        assert_eq!(access.connection, ["10.0.0.5", "10.0.0.9", "22"]);
    }

    /// Чего сервер не сказал, остаётся неизвестным.
    #[test]
    fn missing_facts_stay_unknown() {
        let access = parse_access("M clock\nnow\n", "M", SERVER);
        assert_eq!(access.clock, None);
        assert!(access.place.path.is_empty() && access.connection.is_empty());
    }

    /// Настройки читаются из ответов старого и нового sshd.
    #[test]
    fn settings_are_read_in_either_case() {
        let debian = "port 22\npubkeyauthentication yes\npasswordauthentication yes\nkbdinteractiveauthentication no\nstrictmodes yes\npermitrootlogin without-password\nauthorizedkeyscommand none\nauthorizedkeysfile .ssh/authorized_keys .ssh/authorized_keys2\nrequiredrsasize 1024\npubkeyacceptedalgorithms ssh-ed25519,rsa-sha2-512\nauthenticationmethods any";
        let lines = debian.lines().collect::<Vec<_>>();
        let settings = parse_settings(&lines, "u").unwrap();
        assert_eq!(
            settings.key_files,
            [".ssh/authorized_keys", ".ssh/authorized_keys2"]
        );
        assert!(settings.pubkey && settings.key_alone && settings.password);
        assert!(settings.strict_modes && !settings.key_command);
        assert_eq!(settings.algorithms, ["ssh-ed25519", "rsa-sha2-512"]);
        // Пользователю root пароль закрыт, хотя вход по паролю включён.
        assert!(!parse_settings(&lines, "root").unwrap().password);

        let alpine = "PubkeyAuthentication no\nPasswordAuthentication no\nStrictModes no\nAuthorizedKeysCommand /usr/bin/keys\nAuthorizedKeysFile /etc/keys/%u\nRequiredRSASize 2048";
        let settings = parse_settings(&alpine.lines().collect::<Vec<_>>(), "u").unwrap();
        assert!(!settings.pubkey && !settings.password && !settings.strict_modes);
        assert!(settings.key_command);
        assert_eq!(settings.required_rsa_size, 2048);
        assert!(settings.algorithms.is_empty());

        assert_eq!(parse_settings(&["sshd: no hostkeys available"], "u"), None);
    }

    /// `AuthenticationMethods` решает, хватит ли одного ключа и одного пароля.
    #[test]
    fn several_required_methods_are_noticed() {
        for (methods, key, password) in [
            ("any", true, true),
            ("publickey", true, false),
            ("publickey,password", false, false),
            ("publickey,password password", false, true),
            ("keyboard-interactive:pam publickey", true, true),
        ] {
            let method_line = format!("authenticationmethods {methods}");
            let lines = [
                "pubkeyauthentication yes",
                "authorizedkeysfile .ssh/authorized_keys",
                "kbdinteractiveauthentication yes",
                &method_line,
            ];
            let settings = parse_settings(&lines, "u").unwrap();
            assert_eq!(
                (settings.key_alone, settings.password),
                (key, password),
                "{methods}"
            );
        }
    }
}
