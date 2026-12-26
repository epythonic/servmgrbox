//! Полон ли журнал systemd для пользователя соединения; общее для журналов и
//! «Служб».
//!
//! Без прав `journalctl` показывает только записи своего пользователя, отвечает
//! нулём и об остальных молчит. Поэтому полноту решают права на файлы журнала, а не
//! вывод программы.

/// Функция `journal_access`: её текст стоит перед скриптами, которым она нужна.
pub(crate) const SCRIPT: &str = include_str!("scripts/journal_access.sh");

/// Видны ли все записи, по слову скрипта. Незнакомое слово — «не все»: обещать
/// полноту без признака нельзя.
pub(crate) fn is_full(word: &str) -> bool {
    word.trim() == "full"
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Полным журнал называет только прямой ответ.
    #[test]
    fn only_a_direct_answer_means_a_full_journal() {
        assert!(is_full("full\n"));
        for word in ["own", "", "fuller"] {
            assert!(!is_full(word), "{word:?}");
        }
    }
}
