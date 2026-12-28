//! Разбор строки `authorized_keys`: где в ней ключ, какой он и чем строка
//! отличается от остальных.
//!
//! Список, подсчёт оставшихся ключей и удаление опираются на один разбор
//! (`parse_key_line`), поэтому «ключ» везде значит одно и то же. Программы на
//! сервере для этого не нужны: отпечаток считается здесь.

use crate::remote_write::sha256_hex;
use base64::{
    engine::general_purpose::{STANDARD, STANDARD_NO_PAD},
    Engine as _,
};
use sha2::{Digest, Sha256};

/// Ключ, найденный в строке файла.
#[derive(Debug, PartialEq, Eq)]
pub(super) struct KeyLine {
    /// Тип ключа, например `ssh-ed25519`.
    pub kind: String,
    /// Отпечаток в том виде, в каком его печатает `ssh-keygen -l`.
    pub fingerprint: String,
    /// Комментарий после ключа; байты не в UTF-8 заменены при показе.
    pub comment: String,
    /// Размер в битах, каким его называет `ssh-keygen -l`; `None` для вида,
    /// устройства которого приложение не знает.
    pub bits: Option<u32>,
    /// Всё, что стоит перед видом ключа, как записано.
    pub options: String,
    /// Перед видом ключа больше одного поля: параметры разорваны пробелом, и
    /// sshd ключа в строке не найдёт.
    pub split_options: bool,
    /// Данные ключа. Одинаковые данные — один и тот же ключ, какими бы ни были
    /// комментарий и параметры.
    pub blob: Vec<u8>,
}

/// Почему в тексте нет годного ключа.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum NotAKey {
    /// На ключ текст не похож.
    Other,
    /// Ключ есть, но данные повреждены: обычно скопированы не целиком.
    Truncated,
    /// Это сертификат: из файла ключей sshd его не читает.
    Certificate,
}

/// Строки файла вместе с их переводами строки.
pub(super) fn key_lines(file: &[u8]) -> impl Iterator<Item = &[u8]> {
    file.split_inclusive(|byte| *byte == b'\n')
}

/// Строка без завершающего перевода строки, в том числе в виде CRLF.
pub(super) fn line_text(line: &[u8]) -> &[u8] {
    let line = line.strip_suffix(b"\n").unwrap_or(line);
    line.strip_suffix(b"\r").unwrap_or(line)
}

/// Идентификатор строки: SHA-256 её байтов без перевода строки. По нему
/// интерфейс называет ключ при удалении, поэтому пробелы по краям и байты
/// не в UTF-8 ничему не мешают.
pub(super) fn line_id(line: &[u8]) -> String {
    sha256_hex(line_text(line))
}

/// Делит строку на поля по пробелам и табуляции; у каждого указано место в
/// строке. Внутри двойных кавычек разделители поле не разрывают: так
/// записываются параметры вроде `command="a b"`.
fn fields(text: &[u8]) -> Vec<(usize, &[u8])> {
    let mut fields = Vec::new();
    let mut start = None;
    let mut quoted = false;
    for (index, byte) in text.iter().enumerate() {
        let escaped = index > 0 && text[index - 1] == b'\\';
        if *byte == b'"' && !escaped {
            quoted = !quoted;
        }
        if matches!(byte, b' ' | b'\t') && !quoted {
            if let Some(from) = start.take() {
                fields.push((from, &text[from..index]));
            }
        } else if start.is_none() {
            start = Some(index);
        }
    }
    if let Some(from) = start {
        fields.push((from, &text[from..]));
    }
    fields
}

/// Отделяет от данных ключа первую часть: четыре байта длины и содержимое.
/// `None`, если данные обрываются раньше.
pub(super) fn split_part(data: &[u8]) -> Option<(&[u8], &[u8])> {
    let (length, rest) = data.split_first_chunk::<4>()?;
    rest.split_at_checked(usize::try_from(u32::from_be_bytes(*length)).ok()?)
}

/// Все части данных ключа; `None`, если последняя оборвана.
fn blob_parts(mut blob: &[u8]) -> Option<Vec<&[u8]>> {
    let mut parts = Vec::new();
    while !blob.is_empty() {
        let (part, rest) = split_part(blob)?;
        parts.push(part);
        blob = rest;
    }
    Some(parts)
}

/// Размер большого числа в битах, без нулей в начале.
fn number_bits(number: &[u8]) -> u32 {
    let zeros = number.iter().take_while(|byte| **byte == 0).count();
    let number = &number[zeros..];
    let bits = number
        .first()
        .map_or(0, |first| number.len() * 8 - first.leading_zeros() as usize);
    u32::try_from(bits).unwrap_or(u32::MAX)
}

/// Проверяет данные ключа и называет его размер. `None` — данные не от этого
/// вида ключа, оборваны или длиннее нужного: sshd такой ключ не прочтёт.
/// `Some(None)` — вид незнаком, и размер неизвестен.
fn key_bits(kind: &str, blob: &[u8]) -> Option<Option<u32>> {
    let parts = blob_parts(blob)?;
    let (name, parts) = parts.split_first()?;
    if *name != kind.as_bytes() {
        return None;
    }
    // Точка кривой: байт вида и две координаты.
    let curve = |curve: &[u8], point: &[u8]| {
        let bits = match curve {
            b"nistp256" => 256,
            b"nistp384" => 384,
            b"nistp521" => 521,
            _ => return None,
        };
        let coordinates = usize::try_from(2 * u32::div_ceil(bits, 8)).ok()?;
        (point.len() == coordinates + 1).then_some(Some(bits))
    };
    match (kind, parts) {
        ("ssh-ed25519", [key]) | ("sk-ssh-ed25519@openssh.com", [key, _]) => {
            (key.len() == 32).then_some(Some(256))
        }
        ("ssh-rsa", [_, modulus]) => Some(Some(number_bits(modulus))),
        ("ssh-dss", [prime, _, _, _]) => Some(Some(number_bits(prime))),
        ("sk-ecdsa-sha2-nistp256@openssh.com", [name @ b"nistp256", point, _]) => {
            curve(name, point)
        }
        (_, [name, point]) if kind.as_bytes().strip_prefix(b"ecdsa-sha2-") == Some(name) => {
            curve(name, point)
        }
        (
            "ssh-ed25519"
            | "ssh-rsa"
            | "ssh-dss"
            | "sk-ssh-ed25519@openssh.com"
            | "sk-ecdsa-sha2-nistp256@openssh.com"
            | "ecdsa-sha2-nistp256"
            | "ecdsa-sha2-nistp384"
            | "ecdsa-sha2-nistp521",
            _,
        ) => None,
        (_, []) => None,
        _ => Some(None),
    }
}

/// Отпечаток данных ключа в том виде, в каком его печатает `ssh-keygen -l`.
fn fingerprint(blob: &[u8]) -> String {
    format!("SHA256:{}", STANDARD_NO_PAD.encode(Sha256::digest(blob)))
}

/// Начинаются ли данные в base64 с имени этого вида ключа. Так узнаётся ключ,
/// у которого потерян конец.
fn begins_like(kind: &[u8], data: &[u8]) -> bool {
    let mut name = u32::try_from(kind.len())
        .unwrap_or_default()
        .to_be_bytes()
        .to_vec();
    name.extend_from_slice(kind);
    // Знак на стыке имени и следующей части зависит от обеих: он не сверяется.
    let expected = STANDARD_NO_PAD.encode(&name[..name.len() / 3 * 3]);
    data.iter()
        .zip(expected.as_bytes())
        .all(|(left, right)| left == right)
}

/// Находит в строке ключ. Строка считается ключом, только если в ней есть
/// поле с видом ключа, а за ним данные в base64 от ключа этого же вида, целые
/// и без лишнего. Комментарии, пустые строки и любой другой текст ключом не
/// считаются. Перед видом могут стоять параметры.
///
/// Метка порядка байтов в начале файла прилипает к первому полю, и ключа в
/// такой строке нет: sshd его тоже не находит.
pub(super) fn find_key(line: &[u8]) -> Result<KeyLine, NotAKey> {
    let text = line_text(line).trim_ascii();
    if text.is_empty() || text.starts_with(b"#") {
        return Err(NotAKey::Other);
    }
    let mut problem = NotAKey::Other;
    let fields = fields(text);
    for (index, (place, field)) in fields.iter().enumerate() {
        let looks_like_a_type = [&b"ssh-"[..], b"ecdsa-", b"sk-"]
            .iter()
            .any(|prefix| field.starts_with(prefix));
        let Some(kind) = std::str::from_utf8(field)
            .ok()
            .filter(|_| looks_like_a_type)
        else {
            continue;
        };
        if kind.ends_with("-cert-v01@openssh.com") {
            return Err(NotAKey::Certificate);
        }
        let Some((_, data)) = fields.get(index + 1) else {
            // Один вид без данных: скопировано только начало.
            if index == 0 {
                problem = NotAKey::Truncated;
            }
            continue;
        };
        // Данные без дополнения «=» sshd не принимает, и здесь они не проходят.
        let found = STANDARD
            .decode(data)
            .ok()
            .and_then(|blob| key_bits(kind, &blob).map(|bits| (blob, bits)));
        let Some((blob, bits)) = found else {
            if begins_like(field, data) {
                problem = NotAKey::Truncated;
            }
            continue;
        };
        let comment = fields[index + 2..]
            .iter()
            .map(|(_, part)| String::from_utf8_lossy(part))
            .collect::<Vec<_>>()
            .join(" ");
        return Ok(KeyLine {
            kind: kind.to_string(),
            fingerprint: fingerprint(&blob),
            comment,
            bits,
            options: String::from_utf8_lossy(text[..*place].trim_ascii()).to_string(),
            split_options: index > 1,
            blob,
        });
    }
    Err(problem)
}

/// Ключ в строке или `None`, если строка — не ключ.
#[cfg(test)]
pub(super) fn parse_key_line(line: &[u8]) -> Option<KeyLine> {
    find_key(line).ok()
}

/// Строка, в которой ничего нет: пустая или комментарий.
pub(super) fn is_blank(line: &[u8]) -> bool {
    let text = line_text(line).trim_ascii();
    text.is_empty() || text.starts_with(b"#")
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;

    // Настоящие ключи, созданные `ssh-keygen`; отпечатки взяты из `ssh-keygen -lf`.
    pub(in crate::authorized_keys) const ED: &str = "ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAILEIqt8+aS6DEPGXviwxgn7zpnL/FcV9WGXOmsnbMwJp alice@laptop";
    pub(in crate::authorized_keys) const ED_PRINT: &str =
        "SHA256:2jKFA86Fz1F5jlx8QiNjFggaS2/xuhd6oyQTkGxLStw";
    pub(in crate::authorized_keys) const RSA: &str = "ssh-rsa AAAAB3NzaC1yc2EAAAADAQABAAAAgQDGTIH/hnVqtXWuRbojEUqTMUwkPWQF4PvsnhE3qmPOc2o+Xe6Q4XSlt+2TPTsK4Tl+eh5QYtgnvQZ3COXUbyYR5uVqe3uAgEahFSdOjf5i+cefMQKa7usWp3y0QHZKEev6WPXnhBDq8L/jOGZJPtn+cUU95fm1hCuHHSfXYo2mnQ== bob@desk";
    pub(in crate::authorized_keys) const RSA_PRINT: &str =
        "SHA256:kVzpGY4I+gldlORng6hbpcnrv1VF6FQb29xnFVzAZT8";
    pub(in crate::authorized_keys) const EC: &str = "ecdsa-sha2-nistp256 AAAAE2VjZHNhLXNoYTItbmlzdHAyNTYAAAAIbmlzdHAyNTYAAABBBFwcyZdTZ8OtSgiq8nNPQIAfh2CxQIj29mYBcPHlt90VlHte1rGibrjfDDTgQb9zC8A+VNLa0dGMwTE0rL7yjVA= dan@host";
    pub(in crate::authorized_keys) const EC_PRINT: &str =
        "SHA256:PITzQmELtjpMVHksX6ZzR2Je+Ex5NKeQcUMWNJWomg0";
    pub(in crate::authorized_keys) const NEW: &str = "ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIJuhzRNfih2YHLj28h7+8HwGHsq1SQaI/OB43+RlMUQ7 carol@phone";

    pub(in crate::authorized_keys) const RSA_3072: &str = "ssh-rsa AAAAB3NzaC1yc2EAAAADAQABAAABgQC4gc4oXsbb1xGX+O16+XWhNDMQkRkCObuCY7Z6bXXs/IybgIWptIxtmj8kfAjqxdMsbF5btLpPZMrEkev9nm9xO7E2bgGExwMmWGrdEX7vM+/y9ki5ldIkkSN7vZ6lcdIC2Rneo9RA/xi5EzDrOIEp2TwaH5ItnUakiVsygGk8/3LfDqxY4fD+e8M0WRNQQNfpVcsrwDNMGqCv78rW+YizSp7K2lDROdJxqe74SwH6SeE6Rz6QY2dEZQWm0R+hFy1ectZyttndsbQmano8T0pVDlBoFREPvPXe7fcc590P4Drpha/APZZDl2VZVLIwn95VaB1aFIme/PV+HVERrPSuxnTni2r9A9wVQon5COQvTAcPXkfnCxiNr+nmd1cw3fXuYQ4t3ducbk+iQ73I99MHBLFppyOEYGINx3aPW9aD1MgRYfXxYro9iN1gRm6Z2KQpESwnBcB4gzNrUOZPsWJndI1DimiH8rGVQ/BvG1oKs+h0dj8YpYZn4NG3ksb4ZSc= rsa3072";
    /// Ключ на брелоке FIDO.
    const HARDWARE: &str = "sk-ssh-ed25519@openssh.com AAAAGnNrLXNzaC1lZDI1NTE5QG9wZW5zc2guY29tAAAAIAECAwQFBgcICQoLDA0ODxAREhMUFRYXGBkaGxwdHh8gAAAABHNzaDo= yubikey";
    const EC_384: &str = "ecdsa-sha2-nistp384 AAAAE2VjZHNhLXNoYTItbmlzdHAzODQAAAAIbmlzdHAzODQAAABhBFt0HaTlc6BVNI8iYla11ZCtUKj1B/1mRE5mkS0OPzj1aR1e1LUNSHyXKQHcfmf2IEV5tR7W02L8P9cvyOSlL+GbSip3Qj5vLo5DWeSl8Gx3t7w5xr7NuYv9R6tSsrMlIA== ec384";
    const EC_521: &str = "ecdsa-sha2-nistp521 AAAAE2VjZHNhLXNoYTItbmlzdHA1MjEAAAAIbmlzdHA1MjEAAACFBAG0cmxZBYAD1ZOet8zPs+WrcjwhQ67DLpUzaSDva7D5q5bbR9NSKd4q8BCDogaskHs4wnEF4yyO4IFj7S1nLmftzwDJtzRwVB4aX1EJd9YE6hXxbT0O2sATR7nfSH2SdgYQCdUgvCCTDQiJ0uBbcIjzCQ0TVwHOVwOvJ3hD5Bh9MuPS2Q== ec521";

    /// Отпечатки совпадают с выводом `ssh-keygen -lf`.
    #[test]
    fn fingerprints_match_ssh_keygen() {
        for (line, print, kind, comment, bits) in [
            (ED, ED_PRINT, "ssh-ed25519", "alice@laptop", 256),
            (RSA, RSA_PRINT, "ssh-rsa", "bob@desk", 1024),
            (EC, EC_PRINT, "ecdsa-sha2-nistp256", "dan@host", 256),
            (
                RSA_3072,
                "SHA256:Q7gR+eBXZaf1EUkL5EbOE7wqD6Wufu7b22Wda9NxR04",
                "ssh-rsa",
                "rsa3072",
                3072,
            ),
            (
                EC_384,
                "SHA256:z7uif8C6TPsWSvtfRIeYJii1BFCNxR41/7KPXodc1dQ",
                "ecdsa-sha2-nistp384",
                "ec384",
                384,
            ),
            (
                EC_521,
                "SHA256:35ud4QJWyyN7B5WSszMuc8Vhra/h0VZDsXlJfTRJ5Lk",
                "ecdsa-sha2-nistp521",
                "ec521",
                521,
            ),
            (
                HARDWARE,
                "SHA256:nX0hpi5mKbTIJ10yBq5/sLQhiI1Y0RBAqN0drDdgJWs",
                "sk-ssh-ed25519@openssh.com",
                "yubikey",
                256,
            ),
        ] {
            let parsed = parse_key_line(line.as_bytes()).unwrap();
            assert_eq!(parsed.fingerprint, print);
            assert_eq!(parsed.kind, kind);
            assert_eq!(parsed.comment, comment);
            assert_eq!(parsed.bits, Some(bits), "{kind}");
            assert_eq!(parsed.options, "");
        }
    }

    /// Параметры перед ключом пропускаются, даже с пробелами в кавычках.
    #[test]
    fn options_before_the_key_are_skipped_even_with_spaces_in_quotes() {
        for options in [
            "from=\"10.0.0.1\"",
            "command=\"/usr/bin/backup  --all\",no-pty",
            "command=\"echo \\\"ssh-rsa x\\\" y\"",
            "no-pty\tno-agent-forwarding",
        ] {
            let parsed = parse_key_line(format!("{options} {RSA}").as_bytes()).unwrap();
            assert_eq!(parsed.kind, "ssh-rsa", "{options}");
            assert_eq!(parsed.fingerprint, RSA_PRINT, "{options}");
            assert_eq!(parsed.comment, "bob@desk", "{options}");
            assert_eq!(parsed.options, options);
            // Табуляция разрывает параметры, как и пробел.
            assert_eq!(parsed.split_options, options.contains('\t'), "{options}");
        }
    }

    /// Параметры, разорванные пробелом, видны целиком и отмечены.
    #[test]
    fn options_split_by_a_space_are_marked() {
        let parsed = find_key(format!("no-pty, no-user-rc {ED}").as_bytes()).unwrap();
        assert!(parsed.split_options);
        assert_eq!(parsed.options, "no-pty, no-user-rc");
    }

    /// Данные, которые sshd не прочтёт, ключом не считаются, а причина
    /// отличается от постороннего текста.
    #[test]
    fn damaged_data_is_told_from_other_text() {
        let data = ED.split(' ').nth(1).unwrap();
        for text in [
            "ssh-ed25519".to_string(),
            format!("ssh-ed25519 {}", &data[..30]),
            format!("ssh-ed25519 {}", &data[..60]),
            format!("ssh-ed25519 {data}AAAA"),
            format!("no-pty ssh-ed25519 {}", &data[..60]),
            // Без дополнения «=» ключ не принял ни один sshd.
            EC.replace('=', ""),
        ] {
            assert_eq!(
                find_key(text.as_bytes()).unwrap_err(),
                NotAKey::Truncated,
                "{text}"
            );
        }
        for text in ["hello", "ssh-ed25519 hello", "# ssh-ed25519", "me ssh-rsa"] {
            assert_eq!(
                find_key(text.as_bytes()).unwrap_err(),
                NotAKey::Other,
                "{text}"
            );
        }
    }

    /// Метка порядка байтов в начале файла прячет первый ключ, как и от sshd.
    #[test]
    fn a_byte_order_mark_hides_the_first_key() {
        assert_eq!(parse_key_line(format!("\u{feff}{ED}").as_bytes()), None);
        assert!(!is_blank(format!("\u{feff}{ED}").as_bytes()));
        assert!(is_blank(b"  # note\r\n") && is_blank(b" \t\n"));
    }

    /// Ключ незнакомого вида остаётся ключом без размера.
    #[test]
    fn a_key_of_an_unknown_kind_has_no_size() {
        let mut blob = Vec::new();
        for part in [&b"ssh-new"[..], &[7; 40]] {
            blob.extend_from_slice(&u32::try_from(part.len()).unwrap().to_be_bytes());
            blob.extend_from_slice(part);
        }
        let line = format!("ssh-new {} token", STANDARD.encode(blob));
        let parsed = parse_key_line(line.as_bytes()).unwrap();
        assert_eq!((parsed.kind.as_str(), parsed.bits), ("ssh-new", None));
    }

    /// Посторонний текст ключом не считается.
    #[test]
    fn text_that_is_not_a_key_is_not_a_key() {
        for line in [
            "",
            "   ",
            "# ssh-ed25519 AAAA comment",
            "not a key line",
            "not-a-key ssh-rsa",
            "ssh-rsa",
            "ssh-rsa not-base64!",
            // Данные настоящие, но тип в строке другой.
            &ED.replace("ssh-ed25519", "ssh-rsa"),
            // Обрывок перенесённой строки.
            "Xe6Q4XSlt+2TPTsK4Tl+eh5QYtgnvQZ3COXUbyYR5uVqe3uAgEahFSdOjf5i== bob@desk",
        ] {
            assert_eq!(parse_key_line(line.as_bytes()), None, "{line:?}");
        }
    }
}
