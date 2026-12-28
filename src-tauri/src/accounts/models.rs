//! Типы пользователей и групп: что бэкенд отвечает интерфейсу и что получает от него. Пара к
//! ним — `models.ts`.

use crate::sudo::RightsGap;
use serde::{Deserialize, Serialize};
use zeroize::Zeroize as _;

/// Пускает ли оболочка учётной записи.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum ShellState {
    Login,
    /// Программа, которая входа не даёт: `nologin`, `false`.
    NoLogin,
    /// Такой программы на сервере нет: sshd не пустит и по ключу.
    Missing,
}

/// Последний вход по журналу сервера.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase", tag = "status")]
pub enum LastLogin {
    /// Журнала нет или его строка не разобрана.
    Unknown,
    /// Журнал есть, записи в нём нет. Это не значит «не входил»: `lastlog`
    /// пропускает входы без терминала.
    Absent,
    /// Время по RFC 3339 и адрес, если он записан.
    Known { at: String, from: Option<String> },
}

/// Почему запись нельзя удалить и заблокировать.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum AccountProtection {
    /// UID 0 под любым именем.
    Root,
    /// Пользователь, под которым открыто соединение.
    Active,
}

/// Учётная запись Linux в списке раздела.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AccountUser {
    pub name: String,
    pub uid: u32,
    pub gid: u32,
    pub home: String,
    pub shell: String,
    pub shell_state: ShellState,
    /// Имя основной группы; пусто, если её номеру не соответствует ни одна.
    pub primary_group: Option<String>,
    /// С этим списком открывается форма групп.
    pub supplementary_groups: Vec<String>,
    pub last_login: LastLogin,
    /// UID вне диапазона обычных пользователей: из приложения не удаляется.
    pub system: bool,
    /// Есть ли запись в `/etc/passwd`; остальные приходят из LDAP или SSSD.
    pub local: bool,
    pub protection: Option<AccountProtection>,
}

/// Группа сервера.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AccountGroup {
    pub name: String,
    pub gid: u32,
    pub members: Vec<String>,
    /// Пользователи, для которых группа основная: в `members` их обычно нет.
    pub primary_of: Vec<String>,
    /// GID вне диапазона обычных групп: такую обычно создаёт пакет.
    pub system: bool,
    pub local: bool,
}

/// Учётные записи и группы сервера; читаются без root.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AccountList {
    pub users: Vec<AccountUser>,
    pub groups: Vec<AccountGroup>,
    /// Оболочки из `/etc/shells`, которые есть на сервере.
    pub shells: Vec<String>,
    /// Имя пользователя соединения.
    pub active: String,
    /// Есть ли на сервере программа, которая меняет оболочку.
    pub can_change_shell: bool,
}

/// Пустит ли сервер пользователя, если судить по паролю и сроку записи.
/// Оболочка сюда не входит: она видна и без root (`ShellState`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum LoginState {
    /// Пароль задан. Разрешает ли sshd вход по паролю, это не говорит.
    Open,
    /// Пароля нет или он закрыт, а ключ пускает.
    KeyOnly,
    /// Закрыт блокировкой и для пароля, и для ключа.
    Locked,
    /// Закрыт сроком записи.
    Expired,
    /// Поле пароля пустое.
    NoPassword,
    /// Неизвестно, пустит ли сервер SSH мимо закрытого пароля.
    Unknown,
}

/// Состояние входа одной записи.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AccountLogin {
    pub name: String,
    pub state: LoginState,
    /// Пароль закрыт блокировкой: разблокировка его вернёт, а новый пароль —
    /// нет. Ключ при этом может пускать.
    pub password_locked: bool,
    /// Срок записи уже истёк.
    pub expired: bool,
    /// День, с которого запись закрыта: `ГГГГ-ММ-ДД`.
    pub expires_on: Option<String>,
}

/// Ответ на чтение состояния входа.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase", tag = "status")]
pub enum AccountLogins {
    Read { logins: Vec<AccountLogin> },
    Unknown { reason: RightsGap, detail: String },
}

/// Почему домашний каталог останется на сервере.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum HomeObstacle {
    /// Лежит прямо в корне, как `/srv`.
    Shallow,
    Link,
    Missing,
    NotFolder,
    /// Путь к нему ведёт через ссылку.
    PathLink,
    System,
    NotOwned,
    /// Точки монтирования на сервере не проверить.
    MountsUnknown,
    Mounted,
    /// Общий с другим пользователем, лежит внутри его каталога или содержит его.
    Shared,
    /// Стирание началось и не удалось.
    Failed,
}

/// Что удалится вместе с учётной записью. Интерфейс возвращает имя, UID и
/// каталог с согласием: если запись успела измениться, удаления не будет.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AccountRemovalPlan {
    pub name: String,
    pub uid: u32,
    pub home: String,
    /// Почему каталог стирать нельзя; пусто, если можно.
    pub home_kept: Option<HomeObstacle>,
    /// С кем каталог общий, если дело в этом.
    pub home_shared_with: Option<String>,
    /// Есть ли у пользователя задания cron: они останутся.
    pub crontab: bool,
}

/// Чего не хватает созданному пользователю.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum NewAccountPart {
    Password,
    Groups,
    Home,
    /// Вход по ключу открыть не удалось.
    Access,
}

/// Чем кончилось изменение учётной записи или группы. Отказ до начала
/// изменений приходит ошибкой `accountFailed`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(
    rename_all = "camelCase",
    rename_all_fields = "camelCase",
    tag = "status"
)]
pub enum AccountOutcome {
    /// Выполнено и найдено в прочитанном заново состоянии.
    Done,
    /// Блокировка закрыла только пароль: по ключу сервер может пускать.
    PasswordOnly,
    /// Разблокирован, но пароля у записи не было: вход только по ключу.
    KeyOnly,
    /// Пароль сменён, а запись осталась закрытой.
    StillClosed,
    /// Меняется пароль пользователя соединения: нужно согласие, ничего не
    /// изменено.
    OwnPassword,
    /// Без этих групп пользователь соединения теряет права root. Состав групп
    /// прежний, нужно согласие.
    AdminAccessAtRisk { groups: Vec<String> },
    /// После изменения сервер перестал пускать, поэтому возвращено прежнее.
    RolledBack { detail: String },
    /// Запись удалена, а домашний каталог остался или стёрт не до конца.
    HomeKept {
        path: String,
        reason: HomeObstacle,
        detail: String,
    },
    /// Изменена только часть групп; `groups` — то, что получилось.
    PartlyChanged { groups: Vec<String>, detail: String },
    /// Пользователь создан, но чего-то не хватает.
    CreatedPartly {
        missing: Vec<NewAccountPart>,
        detail: String,
    },
    /// Связь прервалась после начала изменения, либо вернуть прежнее не
    /// удалось: что стало, неизвестно.
    Unverified { detail: String },
}

/// Новая учётная запись. Пустые каталог и оболочка — как принято на сервере.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NewAccount {
    pub name: String,
    pub home: String,
    pub shell: String,
    pub groups: Vec<String>,
    /// Пусто — вход только по SSH-ключу.
    pub password: Option<String>,
}

impl Drop for NewAccount {
    fn drop(&mut self) {
        self.password.zeroize();
    }
}
