//! Проверка своей учётной записи новым соединением.
//!
//! Смена групп или оболочки пользователя соединения может закрыть ему вход или
//! отнять root. Открытое соединение от этого не рвётся и сохраняет прежние
//! права (проверено на Debian и Alpine), поэтому прежнее возвращается через
//! него, если новое соединение не прошло.

use super::server::{unverified, Server};
use crate::models::AccountOutcome;
use crate::ssh::{error_text, ConnectionFailure, ConnectionStep};
use crate::sudo::root_gap;
use std::time::Duration;

/// Сколько раз пробовать соединиться: сеть могла моргнуть.
const ATTEMPTS: u32 = 2;
/// Пауза между попытками.
const PAUSE: Duration = Duration::from_secs(1);

/// Открывает новое соединение и отвечает, доступен ли на нём root. Ошибка —
/// сервер не пускает или оболочка не выполняет команд.
pub(super) fn probe(server: &Server) -> Result<bool, String> {
    let (profile, store) = (server.profile, server.store);
    let mut attempt = 1;
    loop {
        // Соединение не берётся из кэша: проверяется новый вход.
        let error = match server.client.connect_again(profile, store) {
            Ok(mut fresh) => {
                let answer = root_gap(&mut fresh, profile, store).map(|gap| gap.is_none());
                let _ = fresh.disconnect();
                return answer;
            }
            Err(error) => error,
        };
        // Отказ во входе повторять нельзя: OpenSSH штрафует за него адрес.
        let refused = ConnectionFailure::parse(&error).is_some_and(|failure| {
            matches!(
                failure.step,
                ConnectionStep::Authentication | ConnectionStep::Penalized
            )
        });
        if refused || attempt == ATTEMPTS {
            return Err(error);
        }
        attempt += 1;
        std::thread::sleep(PAUSE);
    }
}

/// Решает по ответу `probe`, остаётся ли изменение; `None` — остаётся.
///
/// `lost` — группы, без которых пропал root: без `consent` это вопрос к
/// пользователю, а не исход. `undo` возвращает прежнее и отвечает ошибкой,
/// если не вышло.
pub(super) fn settle(
    probed: Result<bool, String>,
    consent: bool,
    lost: Vec<String>,
    undo: impl FnOnce() -> Result<(), String>,
) -> Option<AccountOutcome> {
    let outcome = match probed {
        Ok(root) if root || consent => return None,
        Ok(_) => AccountOutcome::AdminAccessAtRisk { groups: lost },
        Err(reason) => AccountOutcome::RolledBack {
            detail: error_text(&reason),
        },
    };
    Some(match undo() {
        Ok(()) => outcome,
        Err(reason) => unverified(&reason),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Исход и то, возвращалось ли прежнее.
    fn settled(
        probed: Result<bool, String>,
        consent: bool,
        undone: Result<(), String>,
    ) -> (Option<AccountOutcome>, bool) {
        let mut called = false;
        let outcome = settle(probed, consent, vec!["ops".to_string()], || {
            called = true;
            undone
        });
        (outcome, called)
    }

    /// Прежнее возвращается, если сервер не пускает (согласие тут не помогает)
    /// или пропал root без согласия.
    #[test]
    fn a_change_stays_only_while_the_server_lets_in() {
        let shut = || Err("shut".to_string());
        assert_eq!(settled(Ok(true), false, Ok(())), (None, false));
        assert_eq!(settled(Ok(false), true, Ok(())), (None, false));
        assert_eq!(
            settled(Ok(false), false, Ok(())),
            (
                Some(AccountOutcome::AdminAccessAtRisk {
                    groups: vec!["ops".to_string()]
                }),
                true
            )
        );
        for consent in [false, true] {
            assert_eq!(
                settled(shut(), consent, Ok(())),
                (
                    Some(AccountOutcome::RolledBack {
                        detail: "shut".to_string()
                    }),
                    true
                )
            );
        }
        // Вернуть не вышло: сказать «возвращено» нельзя.
        assert!(matches!(
            settled(shut(), false, Err("gone".to_string())).0,
            Some(AccountOutcome::Unverified { detail }) if detail == "gone"
        ));
    }
}
