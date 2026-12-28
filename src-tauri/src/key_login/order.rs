//! Порядок перехода: что за чем следует и что убрать, если не вышло. О том, как
//! выполняется каждый шаг, здесь не известно ничего, поэтому порядок проверяется
//! без сервера.

use crate::app_error::Refusal;
use crate::authorized_keys::KeyAddResult;
use crate::key_failure::{KeyFailure, KeyReason};
use crate::key_login_failure::{KeyLoginFailure, KeyLoginReason, LeftKey};
use crate::servers::ServerSaveResult;
use crate::AppError;

/// Шаги перехода на одном сервере.
pub(super) trait Steps {
    /// Узнаёт всё, что известно заранее, и отказывает, если войти не выйдет.
    /// Ничего не меняет.
    fn foresee(&mut self) -> Result<(), AppError>;
    /// Записывает открытую половину ключа.
    fn add(&mut self) -> Result<KeyAddResult, AppError>;
    /// Входит этим ключом новым соединением и выполняет команду.
    fn log_in(&mut self) -> Result<(), AppError>;
    /// Меняет способ входа в настройках сервера.
    fn save(&mut self) -> Result<ServerSaveResult, AppError>;
    /// Убирает строку, которую записал `add`.
    fn take_back(&mut self, id: &str) -> Result<(), AppError>;
    /// Путь к файлу ключей.
    fn key_file(&self) -> String;
}

/// Переводит сервер на ключ. При любой ошибке вход остаётся прежним, а строка,
/// которую добавил этот переход, убрана; если не вышло и это, ошибка так и говорит.
pub(super) fn run(steps: &mut impl Steps) -> Result<ServerSaveResult, AppError> {
    steps.foresee()?;
    let added = match steps.add() {
        Ok(KeyAddResult::Done { id }) => Some(id),
        // Ключ был здесь до перехода: он не наш, и убирать его нельзя.
        Ok(KeyAddResult::AlreadyPresent { .. }) => None,
        Ok(KeyAddResult::Changed) => {
            return Err(KeyLoginFailure::new(KeyLoginReason::FileChanged, "").into())
        }
        Err(error) => return Err(not_added(error)),
    };
    let error = match steps.log_in().and_then(|()| steps.save()) {
        Ok(saved) => return Ok(saved),
        Err(error) => error,
    };
    let left = added
        .and_then(|id| steps.take_back(&id).err())
        .map(|undone| LeftKey {
            path: steps.key_file(),
            sure: is_refusal(&undone),
        });
    Err(explained(error, left))
}

/// Отказал ли в правке файла сам сервер: тогда файл точно прежний. Любая другая
/// ошибка — пропавшая связь, и чем кончилась правка, неизвестно.
fn is_refusal(error: &AppError) -> bool {
    KeyFailure::of(error).is_some_and(|failure| failure.reason != KeyReason::Unknown)
}

/// Ошибка записи ключа. Если связь пропала посреди неё, строка могла остаться.
fn not_added(error: AppError) -> AppError {
    match KeyFailure::of(&error) {
        Some(failure) if failure.reason == KeyReason::Unknown => KeyLoginFailure {
            left: Some(LeftKey {
                path: failure.target.clone(),
                sure: false,
            }),
            ..KeyLoginFailure::new(KeyLoginReason::WriteLost, &failure.detail)
        }
        .into(),
        _ => error,
    }
}

/// Добавляет к ошибке то, что осталось на сервере. Вопрос приложения остаётся
/// собой, только если не осталось ничего: ответ на него начинает переход сначала.
fn explained(error: AppError, left: Option<LeftKey>) -> AppError {
    match (error, left) {
        (AppError::KeyLoginFailed(failure), left) => KeyLoginFailure { left, ..*failure }.into(),
        (error, None) => error,
        (error, left) => KeyLoginFailure {
            left,
            ..KeyLoginFailure::new(KeyLoginReason::NotSaved, error)
        }
        .into(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::storage::tests::{draft, save, TempStore};

    /// Шаги с заданными ответами; пишет, что и в каком порядке сделано.
    struct Fake {
        foreseen: Result<(), AppError>,
        added: Result<KeyAddResult, AppError>,
        login: Result<(), AppError>,
        saved: Result<ServerSaveResult, AppError>,
        undone: Result<(), AppError>,
        done: Vec<String>,
    }

    impl Fake {
        /// Всё удаётся.
        fn new() -> Self {
            let temp = TempStore::new();
            Self {
                foreseen: Ok(()),
                added: Ok(KeyAddResult::Done {
                    id: "ours".to_string(),
                }),
                login: Ok(()),
                saved: Ok(ServerSaveResult {
                    server: save(&temp.store, &draft("web")),
                    invalidated_server_ids: vec!["web".to_string()],
                }),
                undone: Ok(()),
                done: Vec::new(),
            }
        }

        /// Проходит переход и возвращает его исход вместе со сделанным.
        fn run(mut self) -> (Result<ServerSaveResult, AppError>, String) {
            let outcome = run(&mut self);
            (outcome, self.done.join(" "))
        }

        /// То же, когда ждут отказа.
        fn refused(self) -> (KeyLoginFailure, String) {
            let (outcome, done) = self.run();
            let error = outcome.unwrap_err();
            let failure = KeyLoginFailure::of(&error).unwrap_or_else(|| panic!("{error}"));
            (failure.clone(), done)
        }
    }

    impl Steps for Fake {
        fn foresee(&mut self) -> Result<(), AppError> {
            self.done.push("foresee".to_string());
            self.foreseen.clone()
        }

        fn add(&mut self) -> Result<KeyAddResult, AppError> {
            self.done.push("add".to_string());
            self.added.clone()
        }

        fn log_in(&mut self) -> Result<(), AppError> {
            self.done.push("login".to_string());
            self.login.clone()
        }

        fn save(&mut self) -> Result<ServerSaveResult, AppError> {
            self.done.push("save".to_string());
            self.saved.clone()
        }

        fn take_back(&mut self, id: &str) -> Result<(), AppError> {
            self.done.push(format!("undo:{id}"));
            self.undone.clone()
        }

        fn key_file(&self) -> String {
            "/home/u/.ssh/authorized_keys".to_string()
        }
    }

    /// Отказ с этой причиной.
    fn failed(reason: KeyLoginReason) -> AppError {
        KeyLoginFailure::new(reason, "no").into()
    }

    /// Способ входа меняется только после проверенного входа, и убирать нечего.
    #[test]
    fn the_login_changes_only_after_the_check() {
        let (outcome, done) = Fake::new().run();
        assert_eq!(outcome.unwrap().invalidated_server_ids, ["web"]);
        assert_eq!(done, "foresee add login save");
    }

    /// Известная помеха и отказ в записи ничего за собой не оставляют.
    #[test]
    fn nothing_is_done_after_an_early_refusal() {
        let mut fake = Fake::new();
        fake.foreseen = Err(failed(KeyLoginReason::NeedsMore));
        assert_eq!(fake.run().1, "foresee");

        let mut fake = Fake::new();
        fake.added = Ok(KeyAddResult::Changed);
        let (failure, done) = fake.refused();
        assert_eq!(failure.reason, KeyLoginReason::FileChanged);
        assert_eq!((failure.left, done.as_str()), (None, "foresee add"));

        let mut fake = Fake::new();
        let refusal: AppError = KeyFailure::new(KeyReason::ReadOnly).into();
        fake.added = Err(refusal.clone());
        let (outcome, done) = fake.run();
        assert_eq!(
            (outcome.unwrap_err(), done.as_str()),
            (refusal, "foresee add")
        );
    }

    /// Неудача после записи убирает свою строку, и только свою.
    #[test]
    fn a_failure_takes_back_only_its_own_line() {
        for (reason, done) in [
            (KeyLoginReason::LoginFailed, "foresee add login"),
            (KeyLoginReason::NotSaved, "foresee add login save"),
        ] {
            for ours in [true, false] {
                let mut fake = Fake::new();
                if reason == KeyLoginReason::LoginFailed {
                    fake.login = Err(failed(reason));
                } else {
                    fake.saved = Err(failed(reason));
                }
                if !ours {
                    fake.added = Ok(KeyAddResult::AlreadyPresent {
                        id: "theirs".to_string(),
                    });
                }
                let (failure, steps) = fake.refused();
                assert_eq!((failure.reason, failure.left), (reason, None));
                let undo = if ours { " undo:ours" } else { "" };
                assert_eq!(steps, format!("{done}{undo}"));
            }
        }
    }

    /// Об оставшейся строке сказано, и уверенность в этом зависит от причины.
    #[test]
    fn a_line_that_stayed_is_named() {
        let refusal = |reason| -> AppError { KeyFailure::new(reason).into() };
        for (undone, sure) in [
            (refusal(KeyReason::NoSpace), true),
            (refusal(KeyReason::Unknown), false),
            (AppError::from("Broken pipe"), false),
        ] {
            let mut fake = Fake::new();
            fake.login = Err(failed(KeyLoginReason::LoginFailed));
            fake.undone = Err(undone);
            let (failure, _) = fake.refused();
            assert_eq!(failure.reason, KeyLoginReason::LoginFailed);
            let path = "/home/u/.ssh/authorized_keys".to_string();
            assert_eq!(failure.left, Some(LeftKey { path, sure }));
        }
        // Связь пропала уже при записи: убирать не по чему, но строка могла остаться.
        let mut fake = Fake::new();
        fake.added = Err(KeyFailure::at(KeyReason::Unknown, "/k", "timeout").into());
        let (failure, done) = fake.refused();
        assert_eq!(failure.reason, KeyLoginReason::WriteLost);
        assert_eq!(failure.detail, "timeout");
        assert!(failure
            .left
            .is_some_and(|left| left.path == "/k" && !left.sure));
        assert_eq!(done, "foresee add");
    }

    /// Вопрос о мастер-пароле доходит до пользователя, только если на сервере
    /// ничего не осталось: ответ на него повторит весь переход.
    #[test]
    fn a_question_is_passed_on_when_nothing_is_left() {
        let mut fake = Fake::new();
        fake.saved = Err(AppError::VAULT_LOCKED);
        let (outcome, done) = fake.run();
        assert_eq!(outcome.unwrap_err(), AppError::VAULT_LOCKED);
        assert_eq!(done, "foresee add login save undo:ours");

        let mut fake = Fake::new();
        fake.saved = Err(AppError::VAULT_LOCKED);
        fake.undone = Err("gone".into());
        let (failure, _) = fake.refused();
        assert_eq!(failure.reason, KeyLoginReason::NotSaved);
        assert!(failure.left.is_some());
    }
}
