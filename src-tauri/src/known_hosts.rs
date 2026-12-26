//! Файл `known_hosts`, общий с OpenSSH: ответ о ключе сервера и правка файла.
//!
//! Разбор повторяет правила OpenSSH: шаблоны, исключения, хешированные имена,
//! порты, пометки. libssh2 для этого не годится: она принимает отозванные
//! ключи, не знает шаблонов и отказывается от файла из-за одной непонятной
//! строки (`docs/AUDIT.md`, пункт 2.2).
//!
//! Строки хранятся байт в байт, поэтому правка меняет только то, что нужно.
//! Модуль ничего не знает о соединениях.

use base64::{
    engine::general_purpose::{STANDARD, STANDARD_NO_PAD},
    Engine as _,
};
use hmac::{Hmac, KeyInit, Mac};
use sha1::Sha1;
use sha2::{Digest, Sha256};
use std::fs;
use std::io::{ErrorKind, Write};
use std::path::{Path, PathBuf};

/// Как файл называется в сообщениях.
const DISPLAY_NAME: &str = "~/.ssh/known_hosts";
/// Порт, для которого имя хоста записывается без порта.
const DEFAULT_PORT: u16 = 22;
/// Типы ключей, которые приложение может запросить у сервера. Записи других
/// типов (DSA, постквантовые) оно проверить не может, поэтому на ответ они не
/// влияют.
pub(crate) const KEY_TYPES: [&str; 5] = [
    "ssh-ed25519",
    "ecdsa-sha2-nistp256",
    "ecdsa-sha2-nistp384",
    "ecdsa-sha2-nistp521",
    "ssh-rsa",
];

/// Что файл говорит о ключе сервера.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Verdict {
    /// Ключ записан для этого сервера.
    Trusted,
    /// Записей для этого сервера нет.
    Unknown,
    /// Записаны другие ключи; здесь их типы и отпечатки.
    Changed(Vec<String>),
    /// Ключ помечен как отозванный.
    Revoked,
}

/// Пометка в начале строки.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Marker {
    /// Обычная запись.
    None,
    Revoked,
    CertAuthority,
}

/// Как поле имён относится к имени сервера.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum NameMatch {
    No,
    /// Имя записано само по себе, в том числе в хешированном виде.
    Exact,
    /// Имя подошло под шаблон, общий для нескольких серверов.
    Pattern,
}

/// Разобранная строка файла.
struct Entry<'a> {
    marker: Marker,
    /// Поле имён как в файле, байт в байт.
    names: &'a [u8],
    algorithm: &'a str,
    key: Vec<u8>,
}

/// Содержимое файла.
pub(crate) struct KnownHosts {
    /// `None`, если файла нет.
    text: Option<Vec<u8>>,
}

/// Имена, под которыми записывают сервер: точное и имя без порта.
struct ServerNames {
    /// `хост` для порта 22, иначе `[хост]:порт`.
    exact: String,
    /// Хост без порта; пусто, если он совпадает с точным именем.
    bare: Option<String>,
}

impl ServerNames {
    /// Скобки вокруг адреса IPv6 снимаются: в профиле они нужны, а в файле
    /// OpenSSH пишет их только вместе с портом.
    fn new(host: &str, port: u16) -> Self {
        let host = host
            .strip_prefix('[')
            .and_then(|value| value.strip_suffix(']'))
            .unwrap_or(host)
            .to_ascii_lowercase();
        if port == DEFAULT_PORT {
            Self {
                exact: host,
                bare: None,
            }
        } else {
            Self {
                exact: format!("[{host}]:{port}"),
                bare: Some(host),
            }
        }
    }
}

/// Название алгоритма из ключа: ключ начинается со строки с её длиной.
pub(crate) fn key_algorithm(key: &[u8]) -> Option<&str> {
    let length = u32::from_be_bytes(key.first_chunk::<4>().copied()?) as usize;
    std::str::from_utf8(key.get(4..4usize.checked_add(length)?)?)
        .ok()
        .filter(|name| !name.is_empty())
}

/// Отпечаток ключа в том виде, в каком его показывает OpenSSH.
pub(crate) fn fingerprint(key: &[u8]) -> String {
    format!("SHA256:{}", STANDARD_NO_PAD.encode(Sha256::digest(key)))
}

/// Подходит ли `text` под шаблон, где `*` — любая строка, `?` — любой символ.
pub(crate) fn glob(pattern: &[u8], text: &[u8]) -> bool {
    let (mut p, mut t) = (0, 0);
    let mut star = None;
    while t < text.len() {
        if p < pattern.len() && pattern[p] == b'*' {
            star = Some((p, t));
            p += 1;
        } else if p < pattern.len() && (pattern[p] == b'?' || pattern[p] == text[t]) {
            p += 1;
            t += 1;
        } else if let Some((star_p, star_t)) = star {
            // Последняя звёздочка забирает на символ больше.
            p = star_p + 1;
            t = star_t + 1;
            star = Some((star_p, t));
        } else {
            return false;
        }
    }
    pattern[p..].iter().all(|symbol| *symbol == b'*')
}

/// Совпадает ли хешированное имя `|1|соль|хеш` с `name`.
fn hashed_name_matches(field: &str, name: &str) -> Option<bool> {
    let (salt, hash) = field.strip_prefix("|1|")?.split_once('|')?;
    let mut mac = Hmac::<Sha1>::new_from_slice(&STANDARD.decode(salt).ok()?).ok()?;
    mac.update(name.as_bytes());
    Some(mac.verify_slice(&STANDARD.decode(hash).ok()?).is_ok())
}

/// Сверяет поле имён с именем сервера (в нижнем регистре). Сработавшее
/// исключение `!имя` отменяет всю строку.
fn match_names(names: &[u8], name: &str) -> NameMatch {
    if names.starts_with(b"|") {
        let hashed = std::str::from_utf8(names).ok();
        return if hashed.and_then(|field| hashed_name_matches(field, name)) == Some(true) {
            NameMatch::Exact
        } else {
            NameMatch::No
        };
    }
    let mut result = NameMatch::No;
    for item in names.split(|byte| *byte == b',') {
        let item = item.to_ascii_lowercase();
        let (negated, pattern) = match item.strip_prefix(b"!") {
            Some(pattern) => (true, pattern),
            None => (false, item.as_slice()),
        };
        if !glob(pattern, name.as_bytes()) {
            continue;
        }
        if negated {
            return NameMatch::No;
        }
        // Шаблон важнее: после удаления точного имени он продолжит действовать.
        if pattern.iter().any(|byte| b"*?".contains(byte)) {
            result = NameMatch::Pattern;
        } else if result == NameMatch::No {
            result = NameMatch::Exact;
        }
    }
    result
}

/// Разбирает строку. Комментарии, пустые и непонятные строки дают `None`.
///
/// Комментарий после ключа может быть в любой кодировке и не проверяется:
/// иначе из-за него пропала бы, например, пометка об отзыве.
fn parse_line(line: &[u8]) -> Option<Entry<'_>> {
    let mut fields = line
        .split(u8::is_ascii_whitespace)
        .filter(|field| !field.is_empty());
    let mut names = fields.next()?;
    let marker = match names {
        b"@revoked" => Marker::Revoked,
        b"@cert-authority" => Marker::CertAuthority,
        [b'#' | b'@', ..] => return None,
        _ => Marker::None,
    };
    if marker != Marker::None {
        names = fields.next()?;
    }
    let algorithm = std::str::from_utf8(fields.next()?).ok()?;
    let key = STANDARD.decode(fields.next()?).ok()?;
    (key_algorithm(&key) == Some(algorithm)).then_some(Entry {
        marker,
        names,
        algorithm,
        key,
    })
}

/// Строка файла для нового ключа.
fn new_line(names: &ServerNames, key: &[u8]) -> Result<String, String> {
    let algorithm = key_algorithm(key)
        .ok_or_else(|| "Could not determine the SSH host key algorithm".to_string())?;
    if names.exact.contains(|symbol: char| {
        symbol.is_whitespace() || symbol.is_control() || ",*?!#|@".contains(symbol)
    }) {
        return Err(format!(
            "The host name {} cannot be written to {DISPLAY_NAME}",
            names.exact
        ));
    }
    Ok(format!(
        "{} {algorithm} {} added by servmgrbox\n",
        names.exact,
        STANDARD.encode(key)
    ))
}

impl KnownHosts {
    /// Читает файл. Отсутствующий файл — пустой список, нечитаемый — ошибка.
    pub(crate) fn load(path: &Path) -> Result<Self, String> {
        match fs::read(path) {
            Ok(text) => Ok(Self { text: Some(text) }),
            Err(error) if error.kind() == ErrorKind::NotFound => Ok(Self { text: None }),
            Err(error) => Err(format!("Could not read {DISPLAY_NAME}: {error}")),
        }
    }

    /// Строки файла вместе с их окончаниями.
    fn lines(&self) -> impl Iterator<Item = &[u8]> {
        self.text
            .as_deref()
            .unwrap_or_default()
            .split_inclusive(|byte| *byte == b'\n')
    }

    /// Обычные записи для этого имени, которые приложение может проверить.
    fn keys_for<'a>(&'a self, name: &'a str) -> impl Iterator<Item = Entry<'a>> {
        self.lines().filter_map(parse_line).filter(move |entry| {
            entry.marker == Marker::None
                && KEY_TYPES.contains(&entry.algorithm)
                && match_names(entry.names, name) != NameMatch::No
        })
    }

    /// Отвечает, доверяет ли файл ключу `key` этого сервера.
    pub(crate) fn verdict(&self, host: &str, port: u16, key: &[u8]) -> Verdict {
        let names = ServerNames::new(host, port);
        let revoked = self.lines().filter_map(parse_line).any(|entry| {
            entry.marker == Marker::Revoked
                && entry.key == key
                && std::iter::once(&names.exact)
                    .chain(&names.bare)
                    .any(|name| match_names(entry.names, name) != NameMatch::No)
        });
        if revoked {
            return Verdict::Revoked;
        }
        let known = self.keys_for(&names.exact).collect::<Vec<_>>();
        if known.iter().any(|entry| entry.key == key) {
            return Verdict::Trusted;
        }
        if !known.is_empty() {
            let mut previous = Vec::new();
            for entry in known {
                let text = format!("{} {}", entry.algorithm, fingerprint(&entry.key));
                if !previous.contains(&text) {
                    previous.push(text);
                }
            }
            return Verdict::Changed(previous);
        }
        // Запись без порта относится к порту 22: она может подтвердить ключ, но
        // не обвинить другой порт в подмене.
        let same_key_on_host = names
            .bare
            .as_deref()
            .is_some_and(|bare| self.keys_for(bare).any(|entry| entry.key == key));
        if same_key_on_host {
            Verdict::Trusted
        } else {
            Verdict::Unknown
        }
    }

    /// Порядок алгоритмов, в котором надо просить ключ у сервера: сначала
    /// записанные типы, иначе сервер с несколькими ключами предъявил бы
    /// незнакомый. Порядок строк в файле не важен: среди записанных типов
    /// остаётся порядок `supported`, как в OpenSSH, поэтому и ответ для файла с
    /// устаревшей записью будет тот же. Сертификаты исключаются: проверять их
    /// приложение не умеет.
    pub(crate) fn preferred_algorithms<'a>(
        &self,
        host: &str,
        port: u16,
        supported: &[&'a str],
    ) -> Vec<&'a str> {
        let names = ServerNames::new(host, port);
        let is_recorded = |name: &str, algorithm: &str| {
            // Тип ключа RSA один, а алгоритмов подписи у него несколько.
            let key_type = if algorithm.starts_with("rsa-sha2-") {
                "ssh-rsa"
            } else {
                algorithm
            };
            self.keys_for(name).any(|entry| entry.algorithm == key_type)
        };
        let mut algorithms = supported
            .iter()
            .copied()
            .filter(|algorithm| !algorithm.contains("-cert-"))
            .collect::<Vec<_>>();
        // Запись самого порта важнее записи хоста.
        algorithms.sort_by_cached_key(|algorithm| {
            if is_recorded(&names.exact, algorithm) {
                0
            } else if names
                .bare
                .as_deref()
                .is_some_and(|bare| is_recorded(bare, algorithm))
            {
                1
            } else {
                2
            }
        });
        algorithms
    }

    /// Файл с добавленной записью. Остальные строки не меняются, кроме
    /// недостающего перевода строки в конце.
    fn with_key(&self, names: &ServerNames, key: &[u8]) -> Result<Vec<u8>, String> {
        let mut text = self.text.clone().unwrap_or_default();
        if text.last().is_some_and(|byte| *byte != b'\n') {
            text.push(b'\n');
        }
        text.extend_from_slice(new_line(names, key)?.as_bytes());
        Ok(text)
    }

    /// Файл, где вместо прежних ключей этого имени записан `key`.
    ///
    /// Убираются ключи всех типов: после переустановки сервера меняются все, и
    /// оставшийся вызвал бы новое предупреждение. Из строки с несколькими
    /// именами уходит только одно. Прежний ключ, записанный шаблоном, — ошибка:
    /// его правка затронула бы другие серверы.
    fn with_replaced_key(&self, names: &ServerNames, key: &[u8]) -> Result<Vec<u8>, String> {
        let mut kept = Vec::new();
        for (index, line) in self.lines().enumerate() {
            let Some(entry) = parse_line(line).filter(|entry| entry.marker == Marker::None) else {
                kept.extend_from_slice(line);
                continue;
            };
            match match_names(entry.names, &names.exact) {
                NameMatch::No => kept.extend_from_slice(line),
                NameMatch::Pattern => {
                    return Err(format!(
                        "The old key of {} is saved for a group of servers in line {} of {DISPLAY_NAME}. Edit that line by hand.",
                        names.exact,
                        index + 1
                    ))
                }
                NameMatch::Exact => kept.extend_from_slice(&without_name(line, entry.names, &names.exact)),
            }
        }
        Self { text: Some(kept) }.with_key(names, key)
    }

    /// Записывает ключ, который пользователь принял при первом знакомстве.
    /// Если за время вопроса файл изменился и больше не считает сервер новым,
    /// ничего не записывается.
    pub(crate) fn accept(path: &Path, host: &str, port: u16, key: &[u8]) -> Result<(), String> {
        let known = Self::load(path)?;
        match known.verdict(host, port, key) {
            Verdict::Trusted => Ok(()),
            Verdict::Unknown => {
                known.store(path, &known.with_key(&ServerNames::new(host, port), key)?)
            }
            Verdict::Changed(_) | Verdict::Revoked => Err(changed_meanwhile(host)),
        }
    }

    /// Заменяет прежние ключи сервера ключом, с которым согласился
    /// пользователь.
    pub(crate) fn replace(path: &Path, host: &str, port: u16, key: &[u8]) -> Result<(), String> {
        let known = Self::load(path)?;
        match known.verdict(host, port, key) {
            Verdict::Trusted => Ok(()),
            Verdict::Changed(_) => known.store(
                path,
                &known.with_replaced_key(&ServerNames::new(host, port), key)?,
            ),
            Verdict::Unknown | Verdict::Revoked => Err(changed_meanwhile(host)),
        }
    }

    /// Подменяет файл целиком, если он всё ещё такой, каким был прочитан.
    /// Права сохраняются, ссылка остаётся ссылкой. Между сверкой и подменой
    /// есть короткое окно: блокировки у этого файла нет и в OpenSSH.
    fn store(&self, path: &Path, text: &[u8]) -> Result<(), String> {
        let failed = |error: std::io::Error| format!("Could not save {DISPLAY_NAME}: {error}");
        let target = match fs::symlink_metadata(path) {
            Ok(_) => fs::canonicalize(path).map_err(failed)?,
            Err(_) => path.to_path_buf(),
        };
        let folder = target
            .parent()
            .ok_or_else(|| format!("Could not save {DISPLAY_NAME}: it has no folder"))?;
        create_private_folder(folder).map_err(failed)?;
        let temporary = folder.join(format!(".known_hosts-{}", uuid::Uuid::new_v4()));
        let result = write_private_file(&temporary, text)
            .and_then(|()| match fs::metadata(&target) {
                Ok(metadata) => fs::set_permissions(&temporary, metadata.permissions()),
                Err(error) if error.kind() == ErrorKind::NotFound => Ok(()),
                Err(error) => Err(error),
            })
            .map_err(failed)
            .and_then(|()| {
                if Self::load(&target)?.text != self.text {
                    return Err(format!(
                        "{DISPLAY_NAME} changed while it was being edited, so nothing was written. Connect again."
                    ));
                }
                fs::rename(&temporary, &target).map_err(failed)
            });
        if result.is_err() {
            let _ = fs::remove_file(&temporary);
        }
        result
    }
}

/// Ошибка для случая, когда ответ файла изменился, пока пользователь думал.
fn changed_meanwhile(host: &str) -> String {
    format!(
        "The saved SSH host key for {host} changed before your decision could be written. Connect again to review it."
    )
}

/// Строка без одного имени. Пустой результат — в строке не осталось имён;
/// исключения без имён тоже ничего не значат.
fn without_name(line: &[u8], names: &[u8], name: &str) -> Vec<u8> {
    let left = names
        .split(|byte| *byte == b',')
        .filter(|item| !item.eq_ignore_ascii_case(name.as_bytes()))
        .collect::<Vec<_>>();
    if names.starts_with(b"|") || left.iter().all(|item| item.starts_with(b"!")) {
        return Vec::new();
    }
    // Поле имён — первое в строке без пометки, его положение известно точно.
    let start = line
        .iter()
        .position(|byte| !byte.is_ascii_whitespace())
        .unwrap_or_default();
    let mut result = line[..start].to_vec();
    result.extend_from_slice(&left.join(&b','));
    result.extend_from_slice(&line[start + names.len()..]);
    result
}

/// Создаёт `~/.ssh`, если её нет: доступ только владельцу, как требует
/// OpenSSH.
fn create_private_folder(folder: &Path) -> std::io::Result<()> {
    let mut builder = fs::DirBuilder::new();
    builder.recursive(true);
    #[cfg(unix)]
    std::os::unix::fs::DirBuilderExt::mode(&mut builder, 0o700);
    builder.create(folder)
}

/// Создаёт новый файл, доступный только владельцу, и дожидается записи на
/// диск.
fn write_private_file(path: &PathBuf, text: &[u8]) -> std::io::Result<()> {
    let mut options = fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    let mut file = options.open(path)?;
    file.write_all(text)?;
    file.sync_all()
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// Имя и его вид после `ssh-keygen -H` (OpenSSH 10.6).
    const HASHED: (&str, &str) = (
        "[127.0.0.1]:2231",
        "|1|MeZ7w0aWzAu/P/rEVkT1RA7ZU6k=|5zm4zQNsCYcNzZQqye2814m2cfU=",
    );

    /// Ключ этого типа; `seed` отличает ключи одного типа друг от друга.
    pub(crate) fn key(algorithm: &str, seed: u8) -> Vec<u8> {
        let mut key = (algorithm.len() as u32).to_be_bytes().to_vec();
        key.extend_from_slice(algorithm.as_bytes());
        key.extend_from_slice(&[0, 0, 0, 4, seed, seed, seed, seed]);
        key
    }

    /// Строка файла без перевода строки.
    pub(crate) fn line(names: &str, key: &[u8]) -> String {
        let algorithm = key_algorithm(key).unwrap();
        format!("{names} {algorithm} {}", STANDARD.encode(key))
    }

    /// Файл с таким текстом.
    fn known(text: &str) -> KnownHosts {
        KnownHosts {
            text: Some(text.as_bytes().to_vec()),
        }
    }

    /// Ключ Ed25519.
    fn ed(seed: u8) -> Vec<u8> {
        key("ssh-ed25519", seed)
    }

    /// Ответ файла с такими строками о ключе `key` сервера `web`.
    fn verdict(lines: &[String], port: u16, key: &[u8]) -> Verdict {
        known(&lines.join("\n")).verdict("web", port, key)
    }

    /// Отпечатки и типы прежних ключей.
    fn changed(keys: &[&[u8]]) -> Verdict {
        Verdict::Changed(
            keys.iter()
                .map(|key| format!("{} {}", key_algorithm(key).unwrap(), fingerprint(key)))
                .collect(),
        )
    }

    /// Порт 22 и остальные порты: своя запись решает, запись порта 22 может
    /// только подтвердить ключ.
    #[test]
    fn ports_are_told_apart() {
        assert_eq!(
            verdict(&[line("web", &ed(1))], 22, &ed(1)),
            Verdict::Trusted
        );
        assert_eq!(
            verdict(&[line("web", &ed(1))], 22, &ed(2)),
            changed(&[&ed(1)])
        );
        assert_eq!(
            verdict(&[line("web", &ed(1))], 2222, &ed(2)),
            Verdict::Unknown
        );
        assert_eq!(
            verdict(&[line("web", &ed(1))], 2222, &ed(1)),
            Verdict::Trusted
        );
        assert_eq!(
            verdict(&[line("[web]:2222", &ed(1))], 22, &ed(1)),
            Verdict::Unknown
        );
        let both = [line("[web]:2222", &ed(1)), line("web", &ed(2))];
        assert_eq!(verdict(&both, 2222, &ed(1)), Verdict::Trusted);
        assert_eq!(verdict(&both, 2222, &ed(2)), changed(&[&ed(1)]));
        assert_eq!(verdict(&[], 22, &ed(1)), Verdict::Unknown);
    }

    /// Подходит любой из записанных ключей; потеря записанного типа — смена.
    #[test]
    fn any_recorded_key_is_enough() {
        let ecdsa = key("ecdsa-sha2-nistp256", 1);
        let lines = [
            line("web", &ed(1)),
            line("web", &ed(2)),
            line("web", &ecdsa),
        ];
        assert_eq!(verdict(&lines, 22, &ed(2)), Verdict::Trusted);
        assert_eq!(verdict(&lines, 22, &ecdsa), Verdict::Trusted);
        assert_eq!(verdict(&lines[..1], 22, &ecdsa), changed(&[&ed(1)]));
        assert_eq!(
            verdict(&lines, 22, &ed(3)),
            changed(&[&ed(1), &ed(2), &ecdsa])
        );
    }

    /// Отозванный ключ не принимается, где бы ни стояла пометка.
    #[test]
    fn a_revoked_key_is_never_trusted() {
        for names in ["web", "[web]:2222", "*", "WEB,other"] {
            let lines = [
                line("[web]:2222", &ed(1)),
                format!("@revoked {}", line(names, &ed(1))),
            ];
            assert_eq!(verdict(&lines, 2222, &ed(1)), Verdict::Revoked, "{names}");
        }
        // Отозван другой ключ или ключ другого сервера.
        let lines = [
            line("web", &ed(1)),
            format!("@revoked {}", line("web", &ed(2))),
            format!("@revoked {}", line("db", &ed(1))),
        ];
        assert_eq!(verdict(&lines, 22, &ed(1)), Verdict::Trusted);
        // Одна пометка доверия не даёт.
        assert_eq!(verdict(&lines[1..2], 22, &ed(1)), Verdict::Unknown);
    }

    /// Непонятные строки, центры сертификации и типы, которые нельзя
    /// запросить, не мешают и не дают доверия.
    #[test]
    fn lines_that_do_not_apply_are_skipped() {
        let hybrid = key("ssh-mldsa44-ed25519", 1);
        let dsa = key("ssh-dss", 1);
        let noise = [
            "garbage".to_string(),
            "# comment".to_string(),
            String::new(),
            "web ssh-ed25519 !!!".to_string(),
            format!("web ssh-rsa {}", STANDARD.encode(ed(1))),
            format!("@future {}", line("web", &ed(1))),
            format!("@cert-authority {}", line("*", &ed(1))),
            line("web", &hybrid),
            line("web", &dsa),
        ];
        assert_eq!(verdict(&noise, 22, &ed(1)), Verdict::Unknown);
        let mut lines = noise.to_vec();
        lines.push(line("web", &ed(1)) + " comment\r");
        assert_eq!(verdict(&lines, 22, &ed(1)), Verdict::Trusted);
        let broken = [b"\xff\xfe\n".to_vec(), line("web", &ed(1)).into_bytes()].concat();
        let known = KnownHosts { text: Some(broken) };
        assert_eq!(known.verdict("web", 22, &ed(1)), Verdict::Trusted);
    }

    /// Комментарий и соседнее имя в другой кодировке не прячут ни запись, ни
    /// пометку об отзыве, а при замене остаются байт в байт.
    #[test]
    fn other_encodings_do_not_hide_a_line() {
        let cp1251 = b" \xee\xf2\xee\xe7\xe2\xe0\xed\n";
        let own = [line("web", &ed(1)).as_bytes(), cp1251].concat();
        let revoked = [b"@revoked ".as_slice(), &own].concat();
        let read = |text: Vec<u8>| KnownHosts { text: Some(text) };
        assert_eq!(
            read(own.clone()).verdict("web", 22, &ed(2)),
            changed(&[&ed(1)])
        );
        let both = read([own, revoked].concat());
        assert_eq!(both.verdict("web", 22, &ed(1)), Verdict::Revoked);

        let rest = [line("", &ed(1)).as_bytes(), cp1251].concat();
        let shared = read([b"\xee\xf2,web".as_slice(), &rest].concat());
        let replaced = shared
            .with_replaced_key(&ServerNames::new("web", 22), &ed(2))
            .unwrap();
        assert!(replaced.starts_with(&[b"\xee\xf2".as_slice(), &rest].concat()));
    }

    /// Шаблоны, исключения и регистр — как в OpenSSH.
    #[test]
    fn names_follow_the_openssh_rules() {
        for (names, name, expected) in [
            ("web,db", "db", NameMatch::Exact),
            ("WEB", "web", NameMatch::Exact),
            ("*.example.org", "a.b.example.org", NameMatch::Pattern),
            ("*.example.org", "example.org", NameMatch::No),
            ("10.0.0.?", "10.0.0.5", NameMatch::Pattern),
            ("10.0.0.?", "10.0.0.55", NameMatch::No),
            ("[10.0.0.*]:*", "[10.0.0.5]:2222", NameMatch::Pattern),
            ("*,!db", "db", NameMatch::No),
            ("!db,*", "web", NameMatch::Pattern),
            ("web,w*", "web", NameMatch::Pattern),
            ("web", "webs", NameMatch::No),
            ("", "web", NameMatch::No),
            ("*a*b*", "xxaxxbxx", NameMatch::Pattern),
            ("*a*b", "ababa", NameMatch::No),
        ] {
            assert_eq!(
                match_names(names.as_bytes(), name),
                expected,
                "{names} / {name}"
            );
        }
        assert_eq!(
            known(&line("web", &ed(1))).verdict("WEB", 22, &ed(1)),
            Verdict::Trusted
        );
        for (host, port, name) in [("[::1]", 22, "::1"), ("[::1]", 2222, "[::1]:2222")] {
            assert_eq!(
                known(&line(name, &ed(1))).verdict(host, port, &ed(1)),
                Verdict::Trusted
            );
        }
    }

    /// Имена, которые хешировал `ssh-keygen -H` (OpenSSH 10.6).
    #[test]
    fn hashed_names_are_recognized() {
        let (plain, hashed) = HASHED;
        assert_eq!(match_names(hashed.as_bytes(), plain), NameMatch::Exact);
        assert_eq!(
            match_names(hashed.as_bytes(), "[127.0.0.1]:2232"),
            NameMatch::No
        );
        for broken in ["|1|", "|1|a|b", "|2|x|y", "|1|AAAA"] {
            assert_eq!(
                match_names(broken.as_bytes(), plain),
                NameMatch::No,
                "{broken}"
            );
        }
    }

    /// Записанные типы запрашиваются первыми, сертификаты — никогда.
    #[test]
    fn recorded_types_are_requested_first() {
        let supported = [
            "ssh-ed25519-cert-v01@openssh.com",
            "ssh-ed25519",
            "ecdsa-sha2-nistp256",
            "rsa-sha2-512",
            "rsa-sha2-256",
            "ssh-rsa",
        ];
        let order = |lines: &[String], port| {
            known(&lines.join("\n")).preferred_algorithms("web", port, &supported)
        };
        assert_eq!(order(&[], 22), supported[1..]);
        let rsa = line("web", &key("ssh-rsa", 1));
        let rsa_first = [
            "rsa-sha2-512",
            "rsa-sha2-256",
            "ssh-rsa",
            "ssh-ed25519",
            "ecdsa-sha2-nistp256",
        ];
        assert_eq!(order(std::slice::from_ref(&rsa), 22), rsa_first);
        assert_eq!(order(std::slice::from_ref(&rsa), 2222), rsa_first);
        // Порядок строк не важен: устаревший RSA не заслоняет Ed25519.
        let both = [rsa.clone(), line("web", &ed(1))];
        assert_eq!(order(&both, 22)[..2], ["ssh-ed25519", "rsa-sha2-512"]);
        // Запись самого порта важнее записи хоста.
        let own = line("[web]:2222", &key("ecdsa-sha2-nistp256", 1));
        assert_eq!(order(&[rsa, own], 2222)[0], "ecdsa-sha2-nistp256");
    }

    /// Временный каталог с файлом; удаляется вместе со значением.
    struct TempFile {
        dir: PathBuf,
        path: PathBuf,
    }

    impl TempFile {
        /// Создаёт файл с этим текстом.
        fn new(text: &str) -> Self {
            let dir =
                std::env::temp_dir().join(format!("servmgrbox-test-{}", uuid::Uuid::new_v4()));
            fs::create_dir(&dir).unwrap();
            let path = dir.join("known_hosts");
            fs::write(&path, text).unwrap();
            Self { dir, path }
        }

        /// Текущий текст файла.
        fn text(&self) -> String {
            fs::read_to_string(&self.path).unwrap()
        }
    }

    impl Drop for TempFile {
        /// Удаляет каталог.
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.dir);
        }
    }

    /// Новая запись не приклеивается к последней строке без перевода.
    #[test]
    fn an_accepted_key_gets_its_own_line() {
        let first = line("db", &ed(1));
        let file = TempFile::new(&first);
        KnownHosts::accept(&file.path, "Web", 2222, &ed(2)).unwrap();
        let expected = format!(
            "{first}\n{} added by servmgrbox\n",
            line("[web]:2222", &ed(2))
        );
        assert_eq!(file.text(), expected);
        // Второе согласие с тем же ключом ничего не добавляет.
        KnownHosts::accept(&file.path, "web", 2222, &ed(2)).unwrap();
        assert_eq!(file.text(), expected);
        // Пока пользователь думал, для сервера записали другой ключ.
        assert!(KnownHosts::accept(&file.path, "web", 2222, &ed(3)).is_err());
        assert!(KnownHosts::accept(&file.path, "a b", 22, &ed(3)).is_err());
        assert_eq!(file.text(), expected);
    }

    /// Замена убирает все ключи этого имени и не трогает остальное.
    #[test]
    fn a_replacement_changes_only_its_own_names() {
        let others = [
            "# my servers".to_string(),
            String::new(),
            line("[web]:22222", &ed(1)),
            line("web", &ed(1)) + " alice@laptop",
            format!("@cert-authority {}", line("*", &ed(1))),
            format!("@revoked {}", line("[web]:2222", &ed(9))),
            "garbage".to_string(),
        ]
        .join("\n");
        let hashed_like = line("[web]:2222", &key("ssh-rsa", 1));
        let shared = line("db,[WEB]:2222,cache", &ed(1)) + " shared";
        let file = TempFile::new(&format!(
            "{}\n{others}\n{hashed_like}\n  {shared}\r\n",
            line("[web]:2222", &ed(1))
        ));
        KnownHosts::replace(&file.path, "web", 2222, &ed(2)).unwrap();
        assert_eq!(
            file.text(),
            format!(
                "{others}\n  {} shared\r\n{} added by servmgrbox\n",
                line("db,cache", &ed(1)),
                line("[web]:2222", &ed(2))
            )
        );
    }

    /// Хешированная запись заменяется целиком: других имён в ней нет.
    #[test]
    fn a_hashed_entry_is_replaced() {
        let (_, hashed) = HASHED;
        let file = TempFile::new(&format!("{}\n", line(hashed, &ed(1))));
        KnownHosts::replace(&file.path, "127.0.0.1", 2231, &ed(2)).unwrap();
        let expected = format!("{} added by servmgrbox\n", line("[127.0.0.1]:2231", &ed(2)));
        assert_eq!(file.text(), expected);
    }

    /// Шаблон, отозванный и новый ключ не дают ничего заменить.
    #[test]
    fn a_shared_or_revoked_key_is_not_replaced() {
        let text = format!(
            "# note\n{}\n@revoked {}\n",
            line("w*", &ed(1)),
            line("web", &ed(3))
        );
        let file = TempFile::new(&text);
        let error = KnownHosts::replace(&file.path, "web", 22, &ed(2)).unwrap_err();
        assert!(error.contains("line 2"), "{error}");
        assert!(KnownHosts::replace(&file.path, "web", 22, &ed(3)).is_err());
        assert!(KnownHosts::accept(&file.path, "db", 22, &ed(3)).is_ok());
        assert!(file.text().starts_with(&text));
    }

    /// Чужая правка, сделанная после чтения, не теряется, и временный файл не
    /// остаётся.
    #[test]
    fn a_concurrent_change_is_kept() {
        let file = TempFile::new("# before\n");
        let known = KnownHosts::load(&file.path).unwrap();
        fs::write(&file.path, "# before\n# by ssh\n").unwrap();
        let error = known.store(&file.path, b"# mine\n").unwrap_err();
        assert!(error.contains("changed while"), "{error}");
        assert_eq!(file.text(), "# before\n# by ssh\n");
        assert_eq!(fs::read_dir(&file.dir).unwrap().count(), 1);
    }

    /// Права и ссылка сохраняются, а новые файл и каталог закрыты от других.
    #[cfg(unix)]
    #[test]
    fn permissions_and_links_are_kept() {
        use std::os::unix::fs::{symlink, PermissionsExt};
        let mode = |path: &Path| fs::metadata(path).unwrap().permissions().mode() & 0o777;
        let file = TempFile::new("# mine\n");
        fs::set_permissions(&file.path, fs::Permissions::from_mode(0o644)).unwrap();
        let link = file.dir.join("link");
        symlink(&file.path, &link).unwrap();
        KnownHosts::accept(&link, "web", 22, &ed(1)).unwrap();
        assert!(fs::symlink_metadata(&link).unwrap().is_symlink());
        assert!(file.text().contains("web ssh-ed25519"));
        assert_eq!(mode(&file.path), 0o644);

        let fresh = file.dir.join("new/.ssh/known_hosts");
        KnownHosts::accept(&fresh, "web", 22, &ed(1)).unwrap();
        assert_eq!(
            (mode(&fresh), mode(fresh.parent().unwrap())),
            (0o600, 0o700)
        );

        // Ссылка в никуда — ошибка, а не новый файл вместо неё.
        let dangling = file.dir.join("dangling");
        symlink(file.dir.join("nowhere"), &dangling).unwrap();
        assert!(KnownHosts::accept(&dangling, "web", 22, &ed(1)).is_err());
        assert!(fs::symlink_metadata(&dangling).unwrap().is_symlink());
    }
}
