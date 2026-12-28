//! Типы файрвола: что бэкенд отвечает интерфейсу и что получает от него. Пара к
//! ним — `models.ts`.

use serde::{Deserialize, Serialize};

/// Откуда взят порт SSH, который должен остаться открытым.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum SshPortSource {
    /// Порт, на который сервер принял текущее соединение.
    Connection,
    /// Порт из профиля: сервер свой порт не сообщил, это предположение.
    Profile,
}

/// Что будет сделано при включении файрвола. Показывается пользователю до
/// подтверждения; на сервере план ничего не меняет.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FirewallEnablePlan {
    pub provider: FirewallProvider,
    pub ssh_port: u16,
    pub ssh_port_source: SshPortSource,
    /// Для порта SSH уже есть разрешающее правило; оно не меняется.
    pub rule_exists: bool,
    /// Команда, которая добавит правило для порта SSH перед включением.
    pub rule_to_add: Option<String>,
    /// Через сколько секунд сервер сам выключит файрвол, если доступ по SSH
    /// не подтвердится.
    pub rollback_seconds: u32,
}

/// Результат включения или выключения файрвола.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(
    tag = "status",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum FirewallActionResult {
    /// Действие выполнено; при включении доступ по SSH подтверждён.
    Done,
    /// Файрвол уже был включён: ничего не сделано и доступ не проверялся.
    AlreadyEnabled,
    /// Файрвол был включён и снова выключен: новое SSH-соединение не прошло.
    RolledBack { reason: String },
    /// Файрвол включён, но подтвердить доступ и откатить включение не
    /// удалось. Сервер выключит его сам не позже чем через `rollback_seconds`.
    Unverified {
        reason: String,
        rollback_seconds: u32,
    },
}

/// Правило для порта, которое просит поставить пользователь.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NewFirewallRule {
    pub effect: RuleEffect,
    /// Номер порта; проверяет бэкенд.
    pub port: u32,
    pub protocol: RuleProtocol,
    /// Адрес или сеть, для которых действует правило; без него — для всех.
    pub source: Option<String>,
}

/// Что новое правило делает с соединением.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum RuleEffect {
    Allow,
    Deny,
}

/// Протокол нового правила.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum RuleProtocol {
    Tcp,
    Udp,
}

/// Правило, прошедшее проверку до отправки на сервер.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FirewallRuleCheck {
    /// Источник так, как его запишет файрвол: `10.1.2.3/8` станет
    /// `10.0.0.0/8`. `None` — правило для всех адресов.
    pub source: Option<String>,
}

/// Чем закончилось добавление или удаление правила.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(
    tag = "status",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum FirewallRuleResult {
    /// Изменение сделано и найдено в прочитанном заново списке. `id` —
    /// добавленное правило. `shadowed`: разрешение добавлено, но не
    /// действует из-за запрета для всех.
    Done { id: Option<String>, shadowed: bool },
    /// Такое правило уже есть; ничего не изменено.
    AlreadyPresent { id: String },
    /// Изменение касается порта текущего SSH-соединения. Ничего не изменено,
    /// нужно отдельное согласие.
    NeedsConsent { ssh_port: u16 },
    /// Изменение сделано и отменено: новое SSH-соединение не прошло.
    RolledBack { reason: String },
    /// Изменение сделано, но подтвердить доступ и отменить его не удалось.
    /// Сервер вернёт прежние правила сам не позже чем через
    /// `rollback_seconds`.
    Unverified {
        reason: String,
        rollback_seconds: u32,
    },
    /// Правило firewalld действует, но в постоянные настройки не записано:
    /// после перезапуска всё будет по-прежнему.
    RuntimeOnly { detail: String },
    /// Изменение сделано, но прочитать после него правила не удалось.
    Unread { detail: String },
}

/// Файрвол, с которым умеет работать приложение.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum FirewallProvider {
    Ufw,
    Firewalld,
}

/// Что удалось узнать о файрволе сервера.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(
    tag = "status",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum FirewallState {
    /// Состояние и правила прочитаны.
    Read { firewall: Box<Firewall> },
    /// Файрвол установлен, но его состояние прочитать не удалось. Это не
    /// значит, что он выключен.
    Unknown {
        installed: Vec<FirewallProvider>,
        reason: FirewallGap,
        /// Ответ сервера, если он есть.
        detail: String,
    },
    /// Ни UFW, ни firewalld на сервере нет.
    Absent,
}

/// Почему состояние файрвола неизвестно.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum FirewallGap {
    /// Файрвол отвечает только root, а прав нет.
    NeedsRoot,
    /// sudo просит пароль, а в подключении он не сохранён.
    PasswordMissing,
    /// sudo не принял сохранённый пароль.
    PasswordRejected,
    /// Программа файрвола ответила ошибкой.
    Failed,
}

/// Файрвол сервера и его правила.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Firewall {
    pub provider: FirewallProvider,
    /// Установлен и второй файрвол; показан работающий.
    pub other: bool,
    pub enabled: bool,
    pub unlisted: UnlistedPorts,
    pub ssh: SshPort,
    /// Зона firewalld, в которую попадает SSH-соединение. У UFW зон нет.
    pub zone: Option<FirewallZone>,
    pub rules: Vec<FirewallRule>,
}

/// Что файрвол делает с входящими соединениями на порты, которых нет в
/// правилах.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum UnlistedPorts {
    Allow,
    Deny,
    Unknown,
}

/// Порт текущего SSH-соединения и то, чем он открыт.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SshPort {
    pub port: u16,
    pub source: SshPortSource,
    pub access: SshAccess,
}

/// Открыт ли порт SSH-соединения правилами файрвола. Адрес источника правила
/// с адресом клиента не сверяется.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(
    tag = "kind",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum SshAccess {
    /// Открыт этими правилами.
    Rules { ids: Vec<String> },
    /// Правила для порта нет, но всё неназванное разрешено.
    Policy,
    /// Правила нет или порт запрещён.
    Closed,
    /// Есть правила, которые приложение не разобрало.
    Unknown,
}

/// Зона firewalld, правила которой показаны.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FirewallZone {
    pub name: String,
    /// Остальные действующие зоны сервера.
    pub others: Vec<String>,
}

/// Правило файрвола.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FirewallRule {
    /// Правило словами файрвола без комментария; по нему оно ищется перед
    /// удалением.
    pub id: String,
    pub comment: Option<String>,
    pub action: RuleAction,
    pub direction: RuleDirection,
    /// Порты назначения в записи файрвола: `22`, `80,443`, `1000:2000`.
    pub ports: Option<String>,
    /// `tcp`, `udp`, `any` или другое имя протокола.
    pub protocol: String,
    /// Профиль приложения UFW или служба firewalld.
    pub service: Option<RuleService>,
    /// Откуда: адрес или сеть. Без него правило действует для всех.
    pub source: Option<String>,
    /// Адрес сервера, для которого действует правило.
    pub destination: Option<String>,
    pub interface: Option<String>,
    pub scope: RuleScope,
    /// Приложение разобрало правило; иначе известен только его текст.
    pub parsed: bool,
    /// Приложение может удалить правило.
    pub removable: bool,
    /// Разрешающее входящее правило, которое называет порт SSH-соединения.
    pub opens_ssh: bool,
}

/// Что правило делает с соединением.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum RuleAction {
    Allow,
    Deny,
    Reject,
    /// Разрешает, но ограничивает частоту соединений.
    Limit,
    Other,
}

/// К каким соединениям относится правило.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum RuleDirection {
    In,
    Out,
    Forward,
}

/// В каких настройках firewalld записано правило. У UFW всегда `both`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum RuleScope {
    Both,
    /// Только в работающих: исчезнет после перезапуска firewalld.
    Runtime,
    /// Только в постоянных: начнёт действовать после перезапуска.
    Permanent,
}

/// Профиль приложения или служба и порты, которые она называет.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RuleService {
    pub name: String,
    /// Порты с протоколом: `22/tcp`, `80,443/tcp`.
    pub ports: Vec<String>,
}
