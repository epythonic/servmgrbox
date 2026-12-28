//! Текст из потока байт, который приходит порциями: терминал, живые журналы,
//! вывод сохранённых команд.

/// Забирает из `pending` готовый текст. Символ, пришедший не целиком, остаётся
/// ждать следующей порции; неверные байты заменяются.
pub(crate) fn take_text(pending: &mut Vec<u8>) -> String {
    let unfinished = pending.split_off(pending.len() - unfinished_length(pending));
    text_of(std::mem::replace(pending, unfinished))
}

/// Забирает всё, что осталось, в конце потока.
pub(crate) fn take_rest(pending: &mut Vec<u8>) -> String {
    text_of(std::mem::take(pending))
}

/// Сколько байт в конце — начало символа, продолжение которого ещё идёт. Начало
/// узнаётся по самому байту, а до продолжения его не больше трёх.
fn unfinished_length(bytes: &[u8]) -> usize {
    let tail = &bytes[bytes.len().saturating_sub(3)..];
    tail.iter()
        .rposition(|byte| *byte >= 0b1100_0000)
        .map(|start| &tail[start..])
        .filter(|last| std::str::from_utf8(last).is_err_and(|error| error.error_len().is_none()))
        .map_or(0, <[u8]>::len)
}

/// Текст из байт; неверные заменены. Верный текст не копируется.
fn text_of(bytes: Vec<u8>) -> String {
    String::from_utf8(bytes)
        .unwrap_or_else(|error| String::from_utf8_lossy(error.as_bytes()).into_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Разрезанный символ ждёт продолжения, а неверный байт не держит остальных.
    #[test]
    fn a_split_character_waits_for_its_end() {
        let bytes = "дом".as_bytes();
        let mut pending = bytes[..3].to_vec();
        assert_eq!(take_text(&mut pending), "д");
        pending.extend_from_slice(&bytes[3..]);
        assert_eq!(take_text(&mut pending), "ом");
        assert!(pending.is_empty());
        let mut broken = b"a\xffb\xd0".to_vec();
        assert_eq!(take_text(&mut broken), "a\u{FFFD}b");
        assert_eq!(take_rest(&mut broken), "\u{FFFD}");
        assert!(broken.is_empty());
    }

    /// Где бы ни разрезали поток, текст выходит тот же, что из целого, и ни одна
    /// порция не показывает замену вместо символа, который ещё идёт.
    #[test]
    fn a_stream_cut_anywhere_reads_the_same() {
        let whole = "a дом €😀\u{10FFFF}".as_bytes();
        let broken =
            b"\xf0\x9f\x98a\xe2\x82\xd0\xff\xc3\xa9\xa9\x80z\xed\xa0\x80\xf0\x9f".as_slice();
        for bytes in [whole, broken] {
            for first in 0..=bytes.len() {
                for second in first..=bytes.len() {
                    let mut pending = Vec::new();
                    let mut text = String::new();
                    for part in [&bytes[..first], &bytes[first..second], &bytes[second..]] {
                        pending.extend_from_slice(part);
                        text += &take_text(&mut pending);
                        assert!(pending.len() < 4);
                        assert!(bytes == broken || !text.contains('\u{FFFD}'));
                    }
                    text += &take_rest(&mut pending);
                    assert_eq!(text, String::from_utf8_lossy(bytes), "{first} {second}");
                }
            }
        }
    }
}
