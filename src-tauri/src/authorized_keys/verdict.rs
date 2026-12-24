//! Примет ли sshd ключ: правила OpenSSH, сверенные с работающими серверами
//! (таблица в `openspec/changes/ssh-keys-screen/design.md`).
//!
//! Здесь только чистые функции от прочитанного. Негодным ключ называется, лишь
//! когда это следует из правил и известных фактов; во всех прочих случаях ответ
//! `Unknown`: ложное «не пустит» стоит рабочего ключа, который удалят как лишний.

use super::line::KeyLine;
use super::options::{Expiry, KeyOptions};
use crate::models::{KeyObstacle, KeyVerdict, SshProgram, SshdSettings};
use chrono::NaiveDateTime;

/// Короче этого ключ RSA не прочтёт ни один sshd, что бы ни стояло в настройках.
const SMALLEST_RSA: u32 = 1024;

/// Подписи ключом RSA, которые делает любой современный клиент.
const RSA_SHA2: [&str; 2] = ["rsa-sha2-512", "rsa-sha2-256"];

/// Сервер SSH, каким он назвал себя в приветствии.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct SshServer {
    pub program: SshProgram,
    /// Понимает ли sshd срок по UTC (`20990101Z`): умеет с версии 9.1.
    pub utc_expiry: bool,
}

/// Узнаёт сервер по приветствию вида `SSH-2.0-OpenSSH_9.2p1 Debian-2`.
pub(super) fn parse_banner(banner: Option<&str>) -> SshServer {
    let software = banner
        .and_then(|banner| banner.trim().splitn(3, '-').nth(2))
        .unwrap_or_default();
    let Some(version) = software.strip_prefix("OpenSSH_") else {
        let dropbear = software.to_ascii_lowercase().starts_with("dropbear");
        return SshServer {
            program: if dropbear {
                SshProgram::Dropbear
            } else {
                SshProgram::Other
            },
            utc_expiry: false,
        };
    };
    let mut numbers = version
        .split(|character: char| !character.is_ascii_digit())
        .map(|number| number.parse::<u32>().unwrap_or(0));
    let version = (numbers.next().unwrap_or(0), numbers.next().unwrap_or(0));
    SshServer {
        program: SshProgram::OpenSsh,
        utc_expiry: version >= (9, 1),
    }
}

/// Часы сервера: по его поясу и по UTC.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Clock {
    pub local: NaiveDateTime,
    pub utc: NaiveDateTime,
}

impl Clock {
    /// Прошёл ли срок.
    fn is_past(&self, expiry: &Expiry) -> bool {
        expiry.at <= if expiry.utc { self.utc } else { self.local }
    }
}

/// Подходит ли имя под образец с `*` и `?`.
fn matches_pattern(name: &[u8], pattern: &[u8]) -> bool {
    match (pattern, name) {
        ([], []) => true,
        ([b'*', rest @ ..], _) => (0..=name.len()).any(|skip| matches_pattern(&name[skip..], rest)),
        ([b'?', rest @ ..], [_, tail @ ..]) => matches_pattern(tail, rest),
        ([expected, rest @ ..], [byte, tail @ ..]) if expected == byte => {
            matches_pattern(tail, rest)
        }
        _ => false,
    }
}

/// Принимает ли sshd хотя бы одну подпись, которую умеет ключ этого вида.
fn algorithm_is_accepted(kind: &str, accepted: &[String]) -> bool {
    let signatures: &[&str] = match kind {
        "ssh-rsa" => &["rsa-sha2-512", "rsa-sha2-256", "ssh-rsa"],
        "sk-ecdsa-sha2-nistp256@openssh.com" => &[
            "sk-ecdsa-sha2-nistp256@openssh.com",
            "webauthn-sk-ecdsa-sha2-nistp256@openssh.com",
        ],
        _ => &[kind],
    };
    signatures.iter().any(|name| {
        let named = |negated: bool| {
            accepted.iter().any(|pattern| {
                let positive = pattern.strip_prefix('!');
                positive.is_some() == negated
                    && matches_pattern(
                        name.as_bytes(),
                        positive.unwrap_or(pattern.as_str()).as_bytes(),
                    )
            })
        };
        named(false) && !named(true)
    })
}

/// Что sshd сделает с ключом. Первым идёт то, что верно при любых настройках.
pub(super) fn key_verdict(
    key: &KeyLine,
    options: &KeyOptions,
    server: SshServer,
    clock: Option<&Clock>,
    settings: Option<&SshdSettings>,
) -> KeyVerdict {
    if server.program != SshProgram::OpenSsh {
        return KeyVerdict::Unknown;
    }
    if key.split_options || options.broken {
        return KeyVerdict::BadOptions;
    }
    if options.bad_expiry || (!server.utc_expiry && options.expires.iter().any(|at| at.utc)) {
        return KeyVerdict::BadExpiry;
    }
    if clock.is_some_and(|clock| options.expires.iter().any(|at| clock.is_past(at))) {
        return KeyVerdict::Expired;
    }
    if options.authority {
        return KeyVerdict::Authority;
    }
    if key.kind == "ssh-rsa" {
        let required = settings.map_or(SMALLEST_RSA, |settings| {
            settings.required_rsa_size.max(SMALLEST_RSA)
        });
        if key.bits.is_some_and(|bits| bits < required) {
            return KeyVerdict::TooShort { required };
        }
    }
    // Незнакомый вид в списке назвать нельзя: у него могут быть свои подписи.
    let algorithms = settings.map_or(&[][..], |settings| &settings.algorithms);
    if key.bits.is_some() && !algorithms.is_empty() && !algorithm_is_accepted(&key.kind, algorithms)
    {
        return KeyVerdict::Algorithm;
    }
    if options.command.is_some() {
        return KeyVerdict::CommandOnly;
    }
    let undecided = !options.unknown.is_empty()
        || key.bits.is_none()
        || (clock.is_none() && !options.expires.is_empty())
        // Подпись SHA-1 принимает не всякий sshd, где она названа, и делает не
        // всякий клиент.
        || (key.kind == "ssh-rsa"
            && !algorithms.is_empty()
            && !RSA_SHA2
                .iter()
                .any(|name| algorithm_is_accepted(name, algorithms)))
        // DSA новые sshd не принимают, но узнать это можно только из настроек.
        || (key.kind == "ssh-dss" && algorithms.is_empty());
    if undecided {
        KeyVerdict::Unknown
    } else {
        KeyVerdict::Works
    }
}

/// Права одного места на пути к файлу ключей.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct PathRights {
    pub owner: u32,
    pub mode: u32,
    pub group: u32,
    pub path: String,
}

/// Пользователь и путь к его файлу ключей, как их видит сервер.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(super) struct KeyPlace {
    pub user: u32,
    pub name: String,
    /// Домашний каталог, как он записан, и его настоящий путь.
    pub homes: Vec<String>,
    /// sshd прощает право записи личной группе (сборка Debian и Ubuntu).
    pub debian: bool,
    /// Группы, в которых нет никого, кроме пользователя.
    pub private_groups: Vec<u32>,
    /// От файла ключей вверх, как проверяет sshd.
    pub path: Vec<PathRights>,
}

/// Называет ли `AuthorizedKeysFile` файл `~/.ssh/authorized_keys`.
fn names_the_file(written: &str, place: &KeyPlace) -> bool {
    place.homes.iter().any(|home| {
        let mut path = String::new();
        let mut rest = written.chars();
        while let Some(character) = rest.next() {
            if character != '%' {
                path.push(character);
                continue;
            }
            match rest.next() {
                Some('h') => path.push_str(home),
                Some('u') => path.push_str(&place.name),
                Some('U') => path.push_str(&place.user.to_string()),
                Some(other) => path.push(other),
                None => {}
            }
        }
        if !path.starts_with('/') {
            path = format!("{home}/{path}");
        }
        let parts = |path: &str| {
            path.split('/')
                .filter(|part| !matches!(*part, "" | "."))
                .map(str::to_string)
                .collect::<Vec<_>>()
        };
        parts(&path) == parts(&format!("{home}/.ssh/authorized_keys"))
    })
}

/// Из-за чего sshd не примет ни одного ключа из файла.
///
/// Без настроек права считаются помехой: `StrictModes` включён по умолчанию.
/// Интерфейс тогда говорит «при обычных настройках».
pub(super) fn obstacle(
    server: SshServer,
    place: &KeyPlace,
    settings: Option<&SshdSettings>,
) -> Option<KeyObstacle> {
    if server.program != SshProgram::OpenSsh {
        return None;
    }
    if let Some(settings) = settings {
        if !settings.pubkey {
            return Some(KeyObstacle::PubkeyOff);
        }
        if !settings
            .key_files
            .iter()
            .any(|written| names_the_file(written, place))
        {
            return Some(KeyObstacle::OtherFile {
                files: settings.key_files.clone(),
            });
        }
        if !settings.strict_modes {
            return None;
        }
    }
    place.path.iter().find_map(|at| {
        let path = at.path.clone();
        if at.owner != 0 && at.owner != place.user {
            return Some(KeyObstacle::Owner { path });
        }
        let forgiven = place.debian && place.private_groups.contains(&at.group);
        let writable = at.mode & 0o002 != 0 || (at.mode & 0o020 != 0 && !forgiven);
        writable.then_some(KeyObstacle::Writable { path })
    })
}

#[cfg(test)]
mod tests {
    use super::super::line::parse_key_line;
    use super::super::line::tests::{EC, ED, RSA, RSA_3072};
    use super::super::options::parse_options;
    use super::*;
    use chrono::NaiveDate;

    const DEBIAN: SshServer = SshServer {
        program: SshProgram::OpenSsh,
        utc_expiry: true,
    };

    /// Настройки, с которыми sshd ставится на Debian.
    fn usual() -> SshdSettings {
        SshdSettings {
            key_files: vec![
                ".ssh/authorized_keys".to_string(),
                ".ssh/authorized_keys2".to_string(),
            ],
            key_command: false,
            pubkey: true,
            key_alone: true,
            password: true,
            strict_modes: true,
            required_rsa_size: 1024,
            algorithms: ["ssh-ed25519", "ecdsa-sha2-nistp256", "rsa-sha2-512"]
                .map(str::to_string)
                .to_vec(),
        }
    }

    /// Полдень 24.12.2026 по поясу UTC+3.
    fn noon() -> Clock {
        let day = NaiveDate::from_ymd_opt(2026, 12, 24).unwrap();
        Clock {
            local: day.and_hms_opt(12, 0, 0).unwrap(),
            utc: day.and_hms_opt(9, 0, 0).unwrap(),
        }
    }

    /// Вердикт строки при этих настройках.
    fn verdict_with(line: &str, settings: Option<&SshdSettings>) -> KeyVerdict {
        let key = parse_key_line(line.as_bytes()).unwrap();
        let options = parse_options(key.options.as_bytes());
        key_verdict(&key, &options, DEBIAN, Some(&noon()), settings)
    }

    /// Таблица из `design.md`: ключи.
    #[test]
    fn keys_are_judged_as_real_sshd_judges_them() {
        let old = "expiry-time=\"20200101\"";
        for (options, wanted) in [
            ("", KeyVerdict::Works),
            ("no-pty,", KeyVerdict::Works),
            ("restrict", KeyVerdict::Works),
            ("environment=\"A=b\"", KeyVerdict::Works),
            ("from=\"10.9.9.9\"", KeyVerdict::Works),
            ("nonsense", KeyVerdict::Unknown),
            ("no-pty, no-X11-forwarding", KeyVerdict::BadOptions),
            ("principals=\"a\"", KeyVerdict::BadOptions),
            ("from=\"127.0.0.1/8\"", KeyVerdict::BadOptions),
            (old, KeyVerdict::Expired),
            ("expiry-time=\"20990101\"", KeyVerdict::Works),
            ("expiry-time=\"20990101Z\"", KeyVerdict::Works),
            ("expiry-time=\"tomorrow\"", KeyVerdict::BadExpiry),
            ("command=\"echo forced\"", KeyVerdict::CommandOnly),
            ("cert-authority", KeyVerdict::Authority),
        ] {
            for settings in [None, Some(&usual())] {
                assert_eq!(
                    verdict_with(format!("{options} {ED}").trim(), settings),
                    wanted,
                    "{options}"
                );
            }
        }
        // Просроченный ключ и центр сертификации не пускают вместе с другими
        // параметрами.
        assert_eq!(
            verdict_with(&format!("{old},cert-authority {ED}"), None),
            KeyVerdict::Expired
        );
    }

    /// Размер RSA и вид ключа сверяются с настройками, а без них не осуждаются.
    #[test]
    fn size_and_algorithm_are_judged_only_by_the_settings() {
        assert_eq!(verdict_with(RSA, None), KeyVerdict::Works);
        assert_eq!(verdict_with(RSA, Some(&usual())), KeyVerdict::Works);
        let fedora = SshdSettings {
            required_rsa_size: 2048,
            ..usual()
        };
        assert_eq!(
            verdict_with(RSA, Some(&fedora)),
            KeyVerdict::TooShort { required: 2048 }
        );
        assert_eq!(verdict_with(RSA_3072, Some(&fedora)), KeyVerdict::Works);
        // Центру сертификации размер и вид не мешают быть центром.
        assert_eq!(
            verdict_with(&format!("cert-authority {RSA}"), Some(&fedora)),
            KeyVerdict::Authority
        );

        let accepting = |algorithms: &[&str]| SshdSettings {
            algorithms: algorithms.iter().map(ToString::to_string).collect(),
            ..usual()
        };
        for (line, algorithms, wanted) in [
            (ED, &["rsa-sha2-512"][..], KeyVerdict::Algorithm),
            (RSA, &["rsa-sha2-256"], KeyVerdict::Works),
            (RSA, &["ssh-rsa"], KeyVerdict::Unknown),
            (EC, &["ecdsa-*"], KeyVerdict::Works),
            (EC, &["*", "!ecdsa-*"], KeyVerdict::Algorithm),
            // Список не прочитан: судить не по чему.
            (EC, &[], KeyVerdict::Works),
        ] {
            assert_eq!(
                verdict_with(line, Some(&accepting(algorithms))),
                wanted,
                "{algorithms:?}"
            );
        }
        // Просроченный ключ или ключ с командой нужного вида не минует.
        assert_eq!(
            verdict_with(
                &format!("command=\"x\" {ED}"),
                Some(&accepting(&["rsa-sha2-512"]))
            ),
            KeyVerdict::Algorithm
        );
    }

    /// Срок сравнивается с часами сервера, а по UTC — с его временем по UTC.
    #[test]
    fn the_expiry_is_compared_with_the_clock_of_the_server() {
        for (expiry, wanted) in [
            ("202612241200", KeyVerdict::Expired),
            ("202612241201", KeyVerdict::Works),
            ("202612240900Z", KeyVerdict::Expired),
            ("202612241000Z", KeyVerdict::Works),
            // Дата без времени кончается в начале дня.
            ("20261224", KeyVerdict::Expired),
        ] {
            let line = format!("expiry-time=\"{expiry}\" {ED}");
            assert_eq!(verdict_with(&line, None), wanted, "{expiry}");
        }
        let line = format!("expiry-time=\"20990101\" {ED}");
        let key = parse_key_line(line.as_bytes()).unwrap();
        let options = parse_options(key.options.as_bytes());
        assert_eq!(
            key_verdict(&key, &options, DEBIAN, None, None),
            KeyVerdict::Unknown
        );
        // OpenSSH 8.9 времени по UTC не понимает и пропускает строку.
        let line = format!("expiry-time=\"20990101Z\" {ED}");
        let key = parse_key_line(line.as_bytes()).unwrap();
        let options = parse_options(key.options.as_bytes());
        let old = parse_banner(Some("SSH-2.0-OpenSSH_8.9p1 Ubuntu-3ubuntu0.13"));
        assert_eq!(
            key_verdict(&key, &options, old, Some(&noon()), None),
            KeyVerdict::BadExpiry
        );
    }

    /// Сервер узнаётся по приветствию; о чужом сервере вердиктов нет.
    #[test]
    fn the_program_is_read_from_the_greeting() {
        for (banner, program, utc_expiry) in [
            (
                "SSH-2.0-OpenSSH_9.2p1 Debian-2+deb12u10",
                SshProgram::OpenSsh,
                true,
            ),
            ("SSH-2.0-OpenSSH_10.6", SshProgram::OpenSsh, true),
            ("SSH-2.0-OpenSSH_9.0", SshProgram::OpenSsh, false),
            ("SSH-2.0-dropbear_2024.86", SshProgram::Dropbear, false),
            ("SSH-2.0-Go", SshProgram::Other, false),
            ("", SshProgram::Other, false),
        ] {
            assert_eq!(
                parse_banner(Some(banner)),
                SshServer {
                    program,
                    utc_expiry
                },
                "{banner}"
            );
        }
        assert_eq!(parse_banner(None).program, SshProgram::Other);

        let key = parse_key_line(ED.as_bytes()).unwrap();
        let dropbear = parse_banner(Some("SSH-2.0-dropbear_2024.86"));
        assert_eq!(
            key_verdict(&key, &KeyOptions::default(), dropbear, None, None),
            KeyVerdict::Unknown
        );
    }

    /// Обычный пользователь: номер 1000, группа 1000, всё закрыто.
    fn place(changed: Option<(usize, u32, u32, u32)>) -> KeyPlace {
        let mut path = [
            ("/home/u/.ssh/authorized_keys", 0o600),
            ("/home/u/.ssh", 0o700),
            ("/home/u", 0o755),
        ]
        .map(|(path, mode)| PathRights {
            owner: 1000,
            mode,
            group: 1000,
            path: path.to_string(),
        })
        .to_vec();
        if let Some((index, owner, mode, group)) = changed {
            path[index].owner = owner;
            path[index].mode = mode;
            path[index].group = group;
        }
        KeyPlace {
            user: 1000,
            name: "u".to_string(),
            homes: vec!["/home/u".to_string()],
            debian: false,
            private_groups: vec![1000],
            path,
        }
    }

    /// Таблица из `design.md`: владелец и права. Последний столбец — Debian.
    #[test]
    fn rights_are_judged_as_real_sshd_judges_them() {
        let paths = ["/home/u/.ssh/authorized_keys", "/home/u/.ssh", "/home/u"];
        for (index, owner, mode, group, alpine, debian) in [
            (0, 1000, 0o644, 1000, true, true),
            (0, 1000, 0o400, 1000, true, true),
            (0, 0, 0o644, 1000, true, true),
            (2, 0, 0o755, 0, true, true),
            (0, 1000, 0o664, 1000, false, true),
            (1, 1000, 0o770, 1000, false, true),
            (2, 1000, 0o775, 1000, false, true),
            (2, 1000, 0o775, 0, false, false),
            (2, 1000, 0o777, 1000, false, false),
        ] {
            for (on_debian, accepted) in [(false, alpine), (true, debian)] {
                let place = KeyPlace {
                    debian: on_debian,
                    ..place(Some((index, owner, mode, group)))
                };
                let wanted = (!accepted).then(|| KeyObstacle::Writable {
                    path: paths[index].to_string(),
                });
                for settings in [None, Some(&usual())] {
                    assert_eq!(
                        obstacle(DEBIAN, &place, settings),
                        wanted,
                        "{mode:o} {group} debian={on_debian}"
                    );
                }
            }
        }
        assert_eq!(
            obstacle(DEBIAN, &place(Some((0, 12345, 0o644, 1000))), None),
            Some(KeyObstacle::Owner {
                path: paths[0].to_string()
            })
        );
        let relaxed = SshdSettings {
            strict_modes: false,
            ..usual()
        };
        let open = place(Some((2, 1000, 0o777, 1000)));
        assert_eq!(obstacle(DEBIAN, &open, Some(&relaxed)), None);
        let dropbear = parse_banner(Some("SSH-2.0-dropbear_2024.86"));
        assert_eq!(obstacle(dropbear, &open, None), None);
    }

    /// Выключенный вход и другой файл ключей — препятствие для всех ключей.
    #[test]
    fn the_settings_can_leave_the_whole_file_unused() {
        let off = SshdSettings {
            pubkey: false,
            ..usual()
        };
        assert_eq!(
            obstacle(DEBIAN, &place(None), Some(&off)),
            Some(KeyObstacle::PubkeyOff)
        );
        for (written, used) in [
            (".ssh/authorized_keys", true),
            ("%h/.ssh/authorized_keys", true),
            ("/home/%u/.ssh/authorized_keys", true),
            ("/home//u/./.ssh/authorized_keys", true),
            (".ssh/authorized_keys2", false),
            ("/etc/ssh/keys/%u", false),
            ("none", false),
        ] {
            let settings = SshdSettings {
                key_files: vec![written.to_string()],
                ..usual()
            };
            let wanted = (!used).then(|| KeyObstacle::OtherFile {
                files: vec![written.to_string()],
            });
            assert_eq!(
                obstacle(DEBIAN, &place(None), Some(&settings)),
                wanted,
                "{written}"
            );
        }
    }
}
