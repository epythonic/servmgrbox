//! Состояние входа: пустит ли сервер пользователя, если судить по паролю и
//! сроку записи (`scripts/account_logins.sh`). Нужен root. Правила сверены с
//! настоящими соединениями (таблица в `openspec`, изменение `users-screen`).

use super::server::Server;
use crate::accounts::{AccountLogin, AccountLogins, LoginState};
use crate::script_output::{new_mark, sections};
use crate::sudo::RightsGap;
use crate::sudo::{execute_privileged_posix_script_bounded, root_gap, RootGap};
use crate::AppError;
use chrono::{Days, NaiveDate};

/// Скрипт состояния; хеши паролей он наружу не отдаёт.
const LOGINS_SCRIPT: &str = include_str!("../scripts/account_logins.sh");
/// Предел вывода: по короткой строке на запись.
const OUTPUT_LIMIT: usize = 4 * 1024 * 1024;

/// Что стоит в поле пароля.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum PasswordField {
    Set,
    /// Хеш или «*» за восклицательным знаком.
    Locked,
    /// Одни восклицательные знаки: пароль не задавали.
    Bare,
    /// Поле, которому не равен ни один пароль.
    None,
    Empty,
}

impl PasswordField {
    /// Читает слово скрипта.
    fn parse(word: &str) -> Option<Self> {
        Some(match word {
            "set" => Self::Set,
            "locked" => Self::Locked,
            "bare" => Self::Bare,
            "none" => Self::None,
            "empty" => Self::Empty,
            _ => return None,
        })
    }
}

/// Пустит ли сервер. `pam` — спрашивает ли sshd модули PAM: с ними он не
/// смотрит на восклицательный знак и пускает по ключу; `None` — неизвестно.
fn state(field: PasswordField, expired: bool, pam: Option<bool>) -> LoginState {
    use PasswordField::{Bare, Empty, Locked, None as NoPassword, Set};
    match (field, expired, pam) {
        (Locked | Bare, true, _) => LoginState::Locked,
        (_, true, _) => LoginState::Expired,
        (Set, ..) => LoginState::Open,
        (Empty, ..) => LoginState::NoPassword,
        (NoPassword, ..) | (Locked | Bare, _, Some(true)) => LoginState::KeyOnly,
        (Locked | Bare, _, Some(false)) => LoginState::Locked,
        (Locked | Bare, _, None) => LoginState::Unknown,
    }
}

/// Разбирает ответ скрипта. Строки не того вида пропускаются.
fn parse_logins(output: &str, mark: &str) -> Vec<AccountLogin> {
    let parts = sections(output, mark);
    let first = |name: &str| parts.get(name).and_then(|lines| lines.first()).copied();
    let pam = match first("pam") {
        Some("yes") => Some(true),
        Some("no") => Some(false),
        _ => None,
    };
    let today: Option<u64> = first("today").and_then(|day| day.parse().ok());
    let passwords = parts.get("passwords").map(Vec::as_slice);
    passwords
        .unwrap_or_default()
        .iter()
        .filter_map(|line| {
            let mut fields = line.splitn(3, ' ');
            let field = PasswordField::parse(fields.next()?)?;
            let expires: Option<u64> = fields.next()?.parse().ok();
            let expired = expires.zip(today).is_some_and(|(day, today)| today >= day);
            Some(AccountLogin {
                name: fields.next()?.to_string(),
                state: state(field, expired, pam),
                password_locked: field == PasswordField::Locked,
                expired,
                expires_on: expires
                    .and_then(|day| NaiveDate::default().checked_add_days(Days::new(day)))
                    .map(|date| date.format("%Y-%m-%d").to_string()),
            })
        })
        .collect()
}

impl Server<'_> {
    /// Читает состояние входа всех записей. Root уже должен быть доступен.
    fn logins(&mut self) -> Result<Vec<AccountLogin>, AppError> {
        let mark = new_mark();
        let output = execute_privileged_posix_script_bounded(
            self.client,
            self.profile,
            self.store,
            LOGINS_SCRIPT,
            &[&mark],
            OUTPUT_LIMIT,
        )?;
        Ok(parse_logins(&output, &mark))
    }

    /// Состояние одной записи; `None`, если её нет.
    pub(super) fn login_of(&mut self, name: &str) -> Result<Option<LoginState>, AppError> {
        Ok(self
            .logins()?
            .iter()
            .find(|login| login.name == name)
            .map(|login| login.state))
    }
}

/// Состояние входа для экрана. Недоступность root — не ошибка чтения, а ответ
/// «неизвестно» с причиной.
pub(super) fn read(server: &mut Server) -> Result<AccountLogins, AppError> {
    let unknown = |reason, detail| Ok(AccountLogins::Unknown { reason, detail });
    match root_gap(server.client, server.profile, server.store)? {
        None => Ok(AccountLogins::Read {
            logins: server.logins()?,
        }),
        Some(RootGap::NeedsRoot(detail)) => unknown(RightsGap::NeedsRoot, detail),
        Some(RootGap::PasswordMissing) => unknown(RightsGap::PasswordMissing, String::new()),
        Some(RootGap::PasswordRejected) => unknown(RightsGap::PasswordRejected, String::new()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Каждая строка таблицы: PAM решает только о восклицательном знаке.
    #[test]
    fn the_state_follows_the_rules_of_sshd() {
        use PasswordField::{Bare, Empty, Locked, None as NoPassword, Set};
        for (field, expired, pam, wanted) in [
            (Set, false, Some(true), LoginState::Open),
            (Set, false, None, LoginState::Open),
            (Set, true, Some(false), LoginState::Expired),
            (NoPassword, false, Some(false), LoginState::KeyOnly),
            (NoPassword, true, Some(true), LoginState::Expired),
            (Locked, false, Some(true), LoginState::KeyOnly),
            (Locked, false, Some(false), LoginState::Locked),
            (Locked, false, None, LoginState::Unknown),
            (Locked, true, Some(true), LoginState::Locked),
            (Bare, false, Some(true), LoginState::KeyOnly),
            (Bare, false, Some(false), LoginState::Locked),
            (Bare, true, None, LoginState::Locked),
            (Empty, false, Some(true), LoginState::NoPassword),
        ] {
            assert_eq!(
                state(field, expired, pam),
                wanted,
                "{field:?} {expired} {pam:?}"
            );
        }
    }

    /// Срок переводится в дату; имя с пробелом не обрезается, чужие строки
    /// пропускаются.
    #[test]
    fn an_answer_is_parsed() {
        let text = "M passwords\nset - ann\nlocked 1 bob\nset 21000 late\nset 20812 today\nset 20813 tomorrow\nnone - a b\nodd - x\nset\nM today\n20812\nM pam\nyes\n";
        let logins = parse_logins(text, "M");
        let of = |name: &str| {
            let login = logins.iter().find(|login| login.name == name).unwrap();
            (login.state, login.expires_on.as_deref())
        };
        assert_eq!(of("ann"), (LoginState::Open, None));
        assert_eq!(of("bob"), (LoginState::Locked, Some("1970-01-02")));
        assert_eq!(of("late"), (LoginState::Open, Some("2027-07-01")));
        assert_eq!(of("today"), (LoginState::Expired, Some("2026-12-25")));
        assert_eq!(of("tomorrow").0, LoginState::Open);
        assert_eq!(of("a b"), (LoginState::KeyOnly, None));
        assert_eq!(logins.len(), 6);
        let closed = |name: &str| {
            let login = logins.iter().find(|login| login.name == name).unwrap();
            (login.password_locked, login.expired)
        };
        assert_eq!(closed("ann"), (false, false));
        assert_eq!(closed("bob"), (true, true));
        assert_eq!(closed("today"), (false, true));
    }
}
