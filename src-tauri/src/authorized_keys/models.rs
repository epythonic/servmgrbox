//! Типы SSH-ключей: что бэкенд отвечает интерфейсу и что получает от него. Пара к
//! ним — `models.ts`.

use serde::{Deserialize, Serialize};

/// Программа, которая принимает SSH-соединения сервера. Узнаётся из её
/// приветствия.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum SshProgram {
    #[serde(rename = "openssh")]
    OpenSsh,
    Dropbear,
    Other,
}

/// Пустит ли sshd обладателя ключа.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(
    tag = "kind",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum KeyVerdict {
    /// Пустит обычным входом.
    Works,
    /// Пустит, но выполнит только команду из параметров.
    CommandOnly,
    /// Это центр сертификации: пускают подписанные им сертификаты, а не он сам.
    Authority,
    /// Срок ключа прошёл.
    Expired,
    /// Параметры перед ключом записаны с ошибкой.
    BadOptions,
    /// Срок записан так, что sshd его не понимает.
    BadExpiry,
    /// Ключ RSA короче, чем требует sshd.
    TooShort { required: u32 },
    /// Настройки sshd не принимают ключи такого вида.
    Algorithm,
    /// Сказать нельзя: не хватает настроек, часов или знания параметра.
    Unknown,
}

/// Что мешает sshd принять любой ключ из файла.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(
    tag = "kind",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum KeyObstacle {
    /// Писать по этому пути может кто-то ещё.
    Writable { path: String },
    /// Путь принадлежит не пользователю и не root.
    Owner { path: String },
    /// Настройки называют другие файлы ключей.
    OtherFile { files: Vec<String> },
    /// Вход по ключу выключен для этого пользователя.
    PubkeyOff,
}

/// Срок ключа, как его прочтёт sshd.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct KeyExpiry {
    /// `2099-01-01T00:00:00` без пояса.
    pub at: String,
    /// Время по UTC, а не по часам сервера.
    pub utc: bool,
}

/// Ограничения из параметров ключа.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct KeyLimits {
    /// Адреса, с которых ключ принимается, как записаны.
    pub from: Option<String>,
    /// Единственная команда, которую выполнит вход этим ключом.
    pub command: Option<String>,
    /// Самый ранний из указанных сроков.
    pub expires: Option<KeyExpiry>,
    pub authority: bool,
    /// Терминал и пересылки выключены словом `restrict`.
    pub restricted: bool,
}

/// Ключ ли это, которым подключено само приложение.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum OwnKey {
    Yes,
    No,
    /// Приложение вошло по ключу, но открытую половину его узнать не удалось.
    Unknown,
}

/// Ключ из `~/.ssh/authorized_keys`. Порядок в списке — как в файле; одинаковые
/// строки показаны один раз.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AuthorizedKey {
    pub id: String,
    /// Вид, как записан: `ssh-ed25519`.
    pub kind: String,
    /// Размер в битах; `None` для вида, незнакомого приложению.
    pub bits: Option<u32>,
    /// Одинаков у строк с одним и тем же ключом.
    pub fingerprint: String,
    pub comment: String,
    /// Параметры, как записаны.
    pub options: String,
    pub limits: KeyLimits,
    /// Параметры, которых приложение не знает.
    pub unknown_options: Vec<String>,
    pub verdict: KeyVerdict,
    /// На ключ можно рассчитывать: с адреса этого подключения он пустит обычным
    /// входом, насколько это известно.
    pub sure: bool,
    pub own: OwnKey,
}

/// Файл ключей подключённого пользователя и то, как его поймёт sshd.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct KeyList {
    pub keys: Vec<AuthorizedKey>,
    pub program: SshProgram,
    pub obstacle: Option<KeyObstacle>,
    /// Строки, в которых что-то написано, но ключа нет.
    pub other_lines: usize,
    /// Ключи сверх показанных.
    pub hidden: usize,
    /// Файла ключей ещё нет.
    pub missing: bool,
}

/// Настройки sshd, какими они действуют для подключённого пользователя.
/// Интерфейс возвращает их без изменений вместе с чтением и правкой ключей.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SshdSettings {
    /// Файлы ключей, как записаны: с `%h`, `%u` или от домашнего каталога.
    pub key_files: Vec<String>,
    /// Ключи выдаёт ещё и программа (`AuthorizedKeysCommand`).
    pub key_command: bool,
    pub pubkey: bool,
    /// Одного ключа хватает для входа (`AuthenticationMethods`).
    pub key_alone: bool,
    /// Этот пользователь может войти по паролю: sshd разрешает, и пароль у него
    /// есть. `None`, если есть ли пароль, узнать не удалось.
    pub password: Option<bool>,
    pub strict_modes: bool,
    pub required_rsa_size: u32,
    /// Принимаемые алгоритмы; в именах бывают `*` и `?`. Пусто, если неизвестны.
    pub algorithms: Vec<String>,
}

/// Почему настройки sshd неизвестны.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum SettingsGap {
    /// Их видит только root, а получить его не удалось.
    NeedsRoot,
    /// То же: sudo просит пароль, а в подключении его нет.
    PasswordMissing,
    /// То же: sudo не принял сохранённый пароль.
    PasswordRejected,
    /// Сервером SSH работает не OpenSSH.
    NotOpenSsh,
    /// Программа sshd не найдена или не ответила.
    Failed,
}

/// Ответ на чтение настроек sshd.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "status", rename_all = "camelCase")]
pub enum KeySettings {
    Read {
        settings: SshdSettings,
    },
    Unknown {
        reason: SettingsGap,
        /// Сообщение сервера без изменений; пусто, если его нет.
        detail: String,
    },
}

/// Ключ, который пользователь ещё не отправил на сервер.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct KeyPreview {
    pub kind: String,
    pub bits: Option<u32>,
    pub fingerprint: String,
    pub comment: String,
    pub options: String,
    pub limits: KeyLimits,
    pub unknown_options: Vec<String>,
}

/// Чем опасно удаление ключа. Пользователь соглашается с каждой опасностью.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum KeyRisk {
    /// Этим ключом подключено само приложение, или узнать это не удалось.
    Own,
    /// После удаления не останется ключа, который пустит отсюда наверняка.
    Last,
}

/// Результат добавления ключа.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "status", rename_all = "camelCase")]
pub enum KeyAddResult {
    Done {
        id: String,
    },
    /// Этот ключ уже есть в строке `id`, может быть с другим комментарием.
    AlreadyPresent {
        id: String,
    },
    /// Файл изменился на сервере за время правки. Ничего не записано.
    Changed,
}

/// Результат удаления ключа.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "status", rename_all = "camelCase")]
pub enum KeyRemoveResult {
    Done,
    /// Такой строки в файле уже нет.
    NotFound,
    /// Файл изменился на сервере за время правки. Ничего не записано.
    Changed,
    /// Ничего не записано: пользователь согласился не со всем.
    NeedsConsent {
        own: OwnKey,
        last: bool,
        /// Останутся ключи, но пустят ли они отсюда, сказать нельзя.
        doubtful: bool,
        /// Пустят ли после этого по паролю; `None`, если настройки неизвестны.
        password: Option<bool>,
    },
}
