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

/// Делит строку на поля по пробелам и табуляции. Внутри двойных кавычек
/// разделители поле не разрывают: так записываются параметры вроде
/// `command="a b"`.
fn fields(text: &[u8]) -> Vec<&[u8]> {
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
                fields.push(&text[from..index]);
            }
        } else if start.is_none() {
            start = Some(index);
        }
    }
    if let Some(from) = start {
        fields.push(&text[from..]);
    }
    fields
}

/// Имя типа, записанное в начале данных ключа: четыре байта длины и строка.
fn embedded_type(blob: &[u8]) -> Option<&[u8]> {
    let length = u32::from_be_bytes(blob.get(..4)?.try_into().ok()?) as usize;
    blob.get(4..4usize.checked_add(length)?)
}

/// Находит в строке ключ. Строка считается ключом, только если в ней есть
/// поле с типом ключа, а за ним данные в base64, внутри которых записан тот
/// же тип. Комментарии, пустые строки и любой другой текст ключом не
/// считаются. Перед типом могут стоять параметры.
pub(super) fn parse_key_line(line: &[u8]) -> Option<KeyLine> {
    let text = line_text(line).trim_ascii();
    if text.is_empty() || text.starts_with(b"#") {
        return None;
    }
    let fields = fields(text);
    for (index, field) in fields.iter().enumerate() {
        let looks_like_a_type = [&b"ssh-"[..], b"ecdsa-", b"sk-"]
            .iter()
            .any(|prefix| field.starts_with(prefix));
        if !looks_like_a_type {
            continue;
        }
        let Some(blob) = fields
            .get(index + 1)
            .and_then(|data| STANDARD.decode(data).ok())
        else {
            continue;
        };
        if embedded_type(&blob) != Some(field) {
            continue;
        }
        let comment = fields[index + 2..]
            .iter()
            .map(|part| String::from_utf8_lossy(part))
            .collect::<Vec<_>>()
            .join(" ");
        return Some(KeyLine {
            kind: String::from_utf8_lossy(field).to_string(),
            fingerprint: format!("SHA256:{}", STANDARD_NO_PAD.encode(Sha256::digest(&blob))),
            comment,
        });
    }
    None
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

    /// Строка с ключом типа, для которого нет настоящего образца: данные
    /// собраны вручную, внутри записан тот же тип.
    fn synthetic(kind: &str) -> String {
        let mut blob = (kind.len() as u32).to_be_bytes().to_vec();
        blob.extend_from_slice(kind.as_bytes());
        blob.extend_from_slice(&[7; 40]);
        format!("{kind} {} token", STANDARD.encode(blob))
    }

    /// Отпечатки совпадают с выводом `ssh-keygen -lf`.
    #[test]
    fn fingerprints_match_ssh_keygen() {
        for (line, print, kind, comment) in [
            (ED, ED_PRINT, "ssh-ed25519", "alice@laptop"),
            (RSA, RSA_PRINT, "ssh-rsa", "bob@desk"),
            (EC, EC_PRINT, "ecdsa-sha2-nistp256", "dan@host"),
        ] {
            let parsed = parse_key_line(line.as_bytes()).unwrap();
            assert_eq!(parsed.fingerprint, print);
            assert_eq!(parsed.kind, kind);
            assert_eq!(parsed.comment, comment);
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
        }
        let hardware = synthetic("sk-ssh-ed25519@openssh.com");
        assert_eq!(
            parse_key_line(hardware.as_bytes()).unwrap().kind,
            "sk-ssh-ed25519@openssh.com"
        );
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
