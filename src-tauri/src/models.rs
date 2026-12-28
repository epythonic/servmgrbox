//! Сервер, как его знает приложение, и типы, которые нужны нескольким слоям.
//! Остальные типы принадлежат своим разделам.

use crate::credentials::SecretChanges;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, Default)]
#[serde(rename_all = "camelCase")]
pub enum AuthMethod {
    #[default]
    Password,
    PrivateKey,
    /// Ключом, который хранит ssh-agent.
    Agent,
}

impl AuthMethod {
    /// Слово, которым способ записан в базе.
    pub fn word(&self) -> &'static str {
        match self {
            Self::Password => "password",
            Self::PrivateKey => "privateKey",
            Self::Agent => "agent",
        }
    }

    /// Способ по слову из базы; `None`, если слово незнакомо.
    pub fn from_word(word: &str) -> Option<Self> {
        [Self::Password, Self::PrivateKey, Self::Agent]
            .into_iter()
            .find(|method| method.word() == word)
    }
}

/// Карточка сервера: то, что о нём знает только владелец. Пустая строка — не
/// указано. Хранится без шифрования, паролям здесь не место.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct ServerCard {
    /// Кто отвечает за сервер.
    pub responsible: String,
    /// Где сервер арендован и как оплачивается.
    pub hosting: String,
    /// Где лежат резервные копии.
    pub backup_place: String,
    /// День последней проверки копий, `ГГГГ-ММ-ДД`.
    pub backup_checked_on: String,
    /// О чём помнить, работая с сервером: видно в любом его разделе.
    pub caution: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ServerProfile {
    pub id: String,
    pub name: String,
    pub host: String,
    pub username: String,
    pub port: u16,
    pub auth_method: AuthMethod,
    pub key_path: Option<String>,
    /// Открытый ключ для входа через агент: вид, данные и имя одной строкой.
    pub agent_key: Option<String>,
    /// Адрес агента; `None` — тот же, что у команды `ssh`.
    pub agent_path: Option<String>,
    pub jump_host_id: Option<String>,
    pub group_name: Option<String>,
    pub tags: Vec<String>,
    pub notes: String,
    #[serde(default)]
    pub card: ServerCard,
    pub favorite: bool,
    pub created_at: String,
    pub updated_at: String,
    pub last_connected_at: Option<String>,
}

/// Сервер из формы.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ServerDraft {
    /// Идентификатор нового сервера выбирает интерфейс: повтор после потерянного
    /// ответа тогда не создаёт второго.
    pub id: String,
    pub is_new: bool,
    pub name: String,
    pub host: String,
    pub username: String,
    // Тип шире диапазона портов, чтобы проверка вернула понятную ошибку,
    // а не сбой десериализации для порта вне диапазона.
    pub port: u32,
    #[serde(default)]
    pub auth_method: AuthMethod,
    #[serde(default)]
    pub key_path: Option<String>,
    #[serde(default)]
    pub agent_key: Option<String>,
    #[serde(default)]
    pub agent_path: Option<String>,
    #[serde(default)]
    pub jump_host_id: Option<String>,
    #[serde(default)]
    pub group_name: Option<String>,
    #[serde(default)]
    pub tags: Vec<String>,
    #[serde(default)]
    pub notes: String,
    #[serde(default)]
    pub card: ServerCard,
    #[serde(default)]
    pub favorite: bool,
    #[serde(default)]
    pub secrets: SecretChanges,
    /// Сервер, с которого снимают копию: оставленные секреты берутся у него.
    #[serde(default)]
    pub secrets_from: Option<String>,
}

/// Насколько проблема серьёзна.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ProblemLevel {
    /// Сведения: действовать можно, когда удобно.
    Notice,
    Attention,
    Critical,
}

impl ProblemLevel {
    /// Слово, которым уровень записан в базе.
    pub fn word(self) -> &'static str {
        match self {
            Self::Notice => "notice",
            Self::Attention => "attention",
            Self::Critical => "critical",
        }
    }

    /// Уровень по слову из базы; `None` — слово написала другая версия.
    pub fn parse(word: &str) -> Option<Self> {
        [Self::Notice, Self::Attention, Self::Critical]
            .into_iter()
            .find(|level| level.word() == word)
    }
}

/// Куда подключались, когда получили сводку. За другим адресом может быть другая
/// машина.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SummaryAddress {
    pub host: String,
    pub port: u16,
    pub jump_host_id: Option<String>,
}

impl From<&ServerProfile> for SummaryAddress {
    fn from(server: &ServerProfile) -> Self {
        Self {
            host: server.host.clone(),
            port: server.port,
            jump_host_id: server.jump_host_id.clone(),
        }
    }
}
