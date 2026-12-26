//! Запустится ли сервер SSH со своими настройками; общее для «Служб» и
//! «Обслуживания».
//!
//! Перезапуск службы и перезагрузка заставляют sshd прочесть настройки заново. С
//! ошибкой в них он не запустится, и подключиться к серверу будет нельзя.
//! Проверка говорит только об этом: пустит ли он пользователя, она не знает.

use crate::models::{ServerProfile, SshConfigVerdict};
use crate::ssh::{sanitize_remote_message, SshClient};
use crate::storage::Store;
use crate::sudo::execute_privileged_posix_script_bounded;

/// Скрипт проверки; его же проверяют сценарии в `scripts/access/`.
const SCRIPT: &str = include_str!("scripts/ssh_config_check.sh");
/// Предел ответа: sshd называет каждую неверную строку.
const LIMIT: usize = 256 * 1024;
/// Сколько строк sshd показать.
const TOLD_LINES: usize = 10;

/// Проверяет настройки от root. Ничего не меняет. Ошибка — нет root или связи.
pub(crate) fn check(
    client: &mut SshClient,
    profile: &ServerProfile,
    store: &Store,
) -> Result<SshConfigVerdict, String> {
    execute_privileged_posix_script_bounded(client, profile, store, SCRIPT, &[], LIMIT)
        .map(|answer| verdict(&answer))
}

/// Читает ответ скрипта. Незнакомый ответ — «неизвестно», а не «верны».
fn verdict(answer: &str) -> SshConfigVerdict {
    let mut lines = answer.lines();
    match lines.next().map(str::trim) {
        Some("valid") => SshConfigVerdict::Valid,
        Some("invalid") => SshConfigVerdict::Invalid {
            detail: sanitize_remote_message(&lines.take(TOLD_LINES).collect::<Vec<_>>().join("\n")),
        },
        _ => SshConfigVerdict::Unknown,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Слова sshd доходят до экрана, а непонятный ответ верным не считается.
    #[test]
    fn an_answer_is_read_by_its_first_line() {
        assert_eq!(verdict("valid\n"), SshConfigVerdict::Valid);
        assert_eq!(
            verdict("invalid\n/etc/ssh/sshd_config: line 1: Bad configuration option: Nonsense\nvalid\n"),
            SshConfigVerdict::Invalid {
                detail:
                    "/etc/ssh/sshd_config: line 1: Bad configuration option: Nonsense\nvalid"
                        .to_string()
            }
        );
        for answer in ["", "unknown\n", "Welcome\nvalid\n"] {
            assert_eq!(verdict(answer), SshConfigVerdict::Unknown, "{answer:?}");
        }
    }
}
