//! Причина, по которой сервер не переведён с пароля на SSH-ключ. Вход при любой
//! из них остаётся прежним; что могло остаться на сервере, говорит `left`.

use crate::authorized_keys::{KeyObstacle, KeyVerdict};
use crate::ssh::ConnectionFailure;
use serde::Serialize;

/// Почему вход остался по паролю.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) enum KeyLoginReason {
    /// Настройки сервера изменились, пока шёл переход, или вход уже не по паролю.
    SettingsChanged,
    /// Файл ключа не прочитан, или в нём не закрытый ключ.
    NoKey,
    /// Открытой половины нет ни в файле ключа, ни рядом с ним.
    NoPublicHalf,
    /// Ключ старого вида с фразой: проверить её заранее нечем.
    OldFormat,
    /// Ключ защищён фразой, а она не введена и не сохранена.
    PhraseNeeded,
    PhraseWrong,
    /// Новый ключ не записан на этот компьютер; слова системы в `detail`.
    NotCreated,
    /// Сервер не примет ни одного ключа из файла; почему — в `obstacle`.
    Obstacle,
    /// Серверу мало одного ключа: после него он спросит что-то ещё.
    NeedsMore,
    /// Ключ такого вида или размера сервер не принимает; почему — в `verdict`.
    Unfit,
    /// Ключ уже есть на сервере, но с ограничениями; какими — в `verdict`.
    Restricted,
    /// Файл ключей в это время менял кто-то ещё.
    FileChanged,
    /// Связь пропала во время записи ключа.
    WriteLost,
    /// Проверочный вход не удался; почему — в `connection`.
    LoginFailed,
    /// Сервер впустил, но команду не выполнил.
    NoShell,
    /// Вход проверен, а настройки сервера не записаны.
    NotSaved,
}

/// Строка ключа, которую переход добавил и не убрал.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct LeftKey {
    /// Файл ключей на сервере.
    pub path: String,
    /// Строка точно там; иначе связь пропала, и узнать это нельзя.
    pub sure: bool,
}

/// Отказ перевести сервер на ключ.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct KeyLoginFailure {
    pub reason: KeyLoginReason,
    /// Что мешает серверу принять ключ. При неудачном входе — догадка: настройки
    /// сервера неизвестны, и помеха это лишь при обычных.
    pub obstacle: Option<KeyObstacle>,
    pub verdict: Option<KeyVerdict>,
    pub connection: Option<ConnectionFailure>,
    pub left: Option<LeftKey>,
    /// Слова системы или сервера без изменений; пусто, если их нет.
    pub detail: String,
}

impl KeyLoginFailure {
    /// Отказ, которому хватает причины и слов о ней.
    pub(crate) fn new(reason: KeyLoginReason, detail: impl ToString) -> Self {
        Self {
            reason,
            obstacle: None,
            verdict: None,
            connection: None,
            left: None,
            detail: detail.to_string().trim().to_string(),
        }
    }
}
