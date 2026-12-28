//! Что ждёт ключ, которого в файле ещё нет: известно ли заранее, что войти по нему
//! не выйдет. Нужно до записи: неудачный вход сервер засчитывает.

use super::access::read_access;
use super::edit::validate_key;
use super::line::{find_key, key_lines, KeyLine};
use super::{key_file, read_key_file, verdict, KeyObstacle, KeyVerdict, Rules, SshdSettings};
use crate::remote_write::SshRemote;
use crate::ssh::SshClient;
use crate::AppError;

/// Помеха, о которой известно наверняка.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Hindrance {
    /// Мешает всем ключам сразу.
    Obstacle(KeyObstacle),
    /// После ключа сервер спросит что-то ещё.
    NeedsMore,
    /// Такого ключа сервер не примет.
    Unfit(KeyVerdict),
    /// Ключ уже в файле, но с ограничением, и новая строка этого не изменит.
    Restricted(KeyVerdict),
}

/// Что известно о будущем входе этим ключом.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Prospect {
    /// С этим записывать ключ незачем.
    pub hindrance: Option<Hindrance>,
    /// Помеха при обычных настройках сервера, если настоящие неизвестны.
    pub suspected: Option<KeyObstacle>,
    /// Путь к файлу ключей.
    pub file: String,
}

/// Узнаёт о ключе всё, что можно узнать без входа. Ничего не меняет.
pub(crate) fn foresee(
    client: &mut SshClient,
    line: &str,
    settings: Option<&SshdSettings>,
) -> Result<Prospect, AppError> {
    let (_, key) = validate_key(line)?;
    let access = read_access(client)?;
    let file = read_key_file(client)?;
    let path = key_file(&mut SshRemote::new(client)?)?.1;
    let rules = Rules {
        access: &access,
        settings,
    };
    let obstacle = verdict::obstacle(access.server, &access.place, settings);
    let (known, suspected) = match settings {
        Some(_) => (obstacle, None),
        None => (None, obstacle),
    };
    Ok(Prospect {
        hindrance: known
            .map(Hindrance::Obstacle)
            .or_else(|| hindrance(file.as_deref().unwrap_or_default(), &key, &rules)),
        suspected,
        file: path.text().into_owned(),
    })
}

/// Помеха именно этому ключу.
fn hindrance(file: &[u8], key: &KeyLine, rules: &Rules<'_>) -> Option<Hindrance> {
    if rules.settings.is_some_and(|settings| !settings.key_alone) {
        return Some(Hindrance::NeedsMore);
    }
    let passes = |verdict: &KeyVerdict| matches!(verdict, KeyVerdict::Works | KeyVerdict::Unknown);
    let verdict = rules.judge(key).verdict;
    if !passes(&verdict) {
        return Some(Hindrance::Unfit(verdict));
    }
    let mut present = key_lines(file)
        .filter_map(|line| find_key(line).ok())
        .filter(|line| line.blob == key.blob)
        .map(|line| {
            let judged = rules.judge(&line);
            // О чужом сервере SSH вердиктов нет, но единственную команду он
            // выполнил бы прямо при проверке входа.
            match judged.options.command {
                Some(_) => KeyVerdict::CommandOnly,
                None => judged.verdict,
            }
        })
        .peekable();
    let first = present.peek().cloned()?;
    // Строки, которые не пускают, sshd пропускает и берёт следующую с тем же
    // ключом; строка с командой пускает и потому решает.
    match present.find(|verdict| passes(verdict) || *verdict == KeyVerdict::CommandOnly) {
        Some(KeyVerdict::CommandOnly) => Some(Hindrance::Restricted(KeyVerdict::CommandOnly)),
        Some(_) => None,
        None => Some(Hindrance::Restricted(first)),
    }
}

#[cfg(test)]
mod tests {
    use super::super::line::tests::{EC, ED, RSA};
    use super::super::tests::usual_access;
    use super::*;

    /// Настройки, с которыми вход по ключу работает.
    fn usual() -> SshdSettings {
        SshdSettings {
            key_files: vec![".ssh/authorized_keys".to_string()],
            key_command: false,
            pubkey: true,
            key_alone: true,
            password: Some(true),
            strict_modes: true,
            required_rsa_size: 2048,
            algorithms: vec!["ssh-ed25519".to_string(), "rsa-sha2-256".to_string()],
        }
    }

    /// Помеха ключу при таком файле и таких настройках.
    fn seen(file: &str, line: &str, settings: Option<&SshdSettings>) -> Option<Hindrance> {
        let access = usual_access();
        let rules = Rules {
            access: &access,
            settings,
        };
        hindrance(file.as_bytes(), &find_key(line.as_bytes()).unwrap(), &rules)
    }

    /// Ключ, которого сервер не примет, назван до записи, а без настроек о виде
    /// ключа ничего не сказано.
    #[test]
    fn an_unfit_key_is_told_by_the_settings() {
        let settings = usual();
        assert_eq!(seen("", ED, Some(&settings)), None);
        assert_eq!(
            seen("", EC, Some(&settings)),
            Some(Hindrance::Unfit(KeyVerdict::Algorithm))
        );
        assert_eq!(
            seen("", RSA, Some(&settings)),
            Some(Hindrance::Unfit(KeyVerdict::TooShort { required: 2048 }))
        );
        assert_eq!(seen("", EC, None), None);
        let both = SshdSettings {
            key_alone: false,
            ..usual()
        };
        assert_eq!(seen("", ED, Some(&both)), Some(Hindrance::NeedsMore));
    }

    /// Решает первая строка с этим ключом, которую сервер не пропустит.
    #[test]
    fn a_restricted_line_of_the_same_key_is_found() {
        let command = format!("command=\"backup\" {ED}\n");
        let expired = format!("expiry-time=\"20200101\" {ED}\n");
        let plain = format!("{ED}\n");
        let only = |verdict| Some(Hindrance::Restricted(verdict));
        assert_eq!(seen(&plain, ED, None), None);
        assert_eq!(seen(&command, ED, None), only(KeyVerdict::CommandOnly));
        assert_eq!(seen(&expired, ED, None), only(KeyVerdict::Expired));
        assert_eq!(seen(&format!("{expired}{plain}"), ED, None), None);
        assert_eq!(seen(&format!("{plain}{command}"), ED, None), None);
        assert_eq!(
            seen(&format!("{expired}{command}{plain}"), ED, None),
            only(KeyVerdict::CommandOnly)
        );
        // Ограничение чужого ключа ничего не значит.
        assert_eq!(seen(&command, RSA, None), None);
    }
}
