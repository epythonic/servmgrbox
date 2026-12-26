//! Текст из потока байт, который приходит порциями: терминал, живые журналы,
//! вывод сохранённых команд.

/// Забирает из `pending` готовый текст. Символ, пришедший не целиком, остаётся
/// ждать следующей порции; неверные байты заменяются.
pub(crate) fn take_text(pending: &mut Vec<u8>) -> String {
    let mut output = String::new();
    let mut consumed = 0;
    loop {
        match std::str::from_utf8(&pending[consumed..]) {
            Ok(valid) => {
                output.push_str(valid);
                consumed = pending.len();
                break;
            }
            Err(error) => {
                let valid_end = consumed + error.valid_up_to();
                output.push_str(
                    std::str::from_utf8(&pending[consumed..valid_end]).unwrap_or_default(),
                );
                let Some(invalid_length) = error.error_len() else {
                    consumed = valid_end;
                    break;
                };
                output.push('\u{FFFD}');
                consumed = valid_end + invalid_length;
            }
        }
    }
    pending.drain(..consumed);
    output
}

/// Забирает всё, что осталось, в конце потока.
pub(crate) fn take_rest(pending: &mut Vec<u8>) -> String {
    String::from_utf8_lossy(&std::mem::take(pending)).into_owned()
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
}
