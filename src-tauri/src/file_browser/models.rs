//! Типы файлов на сервере: что бэкенд отвечает интерфейсу и что получает от него. Пара к
//! ним — `models.ts`.

use serde::{Deserialize, Serialize};

/// Вид записи папки по её собственным свойствам: ссылка остаётся ссылкой.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum EntryKind {
    File,
    Directory,
    Symlink,
    /// Сокет, канал, устройство.
    Other,
}

/// Что лежит на том конце символической ссылки.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum LinkEnd {
    Directory,
    File,
    /// Ссылка ведёт на путь, которого нет или который нельзя прочитать.
    Broken,
}

/// Куда ведёт символическая ссылка.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LinkTarget {
    /// Текст ссылки как он записан на сервере, без разворачивания.
    pub target: String,
    pub end: LinkEnd,
}

/// Запись папки сервера. Чего сервер не сообщил, того в записи нет: интерфейс
/// показывает «нет данных», а не ноль.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FolderEntry {
    pub name: String,
    pub path: String,
    pub kind: EntryKind,
    pub size_bytes: Option<u64>,
    /// Время изменения, секунды Unix.
    pub modified_at: Option<i64>,
    /// Права: младшие двенадцать бит режима, с setuid, setgid и sticky.
    pub mode: Option<u32>,
    pub uid: Option<u32>,
    pub gid: Option<u32>,
    /// Имя владельца; `None`, если сервер такого номера не знает.
    pub owner: Option<String>,
    pub group: Option<String>,
    pub hidden: bool,
    /// Есть только у ссылок на отданной странице.
    pub link: Option<LinkTarget>,
}

/// Столбец, по которому упорядочен список папки.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum FolderSort {
    #[default]
    Name,
    Size,
    Modified,
}

/// Какую страницу папки показать.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FolderRequest {
    pub path: String,
    #[serde(default)]
    pub show_hidden: bool,
    #[serde(default)]
    pub sort: FolderSort,
    #[serde(default)]
    pub descending: bool,
    /// Часть имени, без учёта регистра; пустая строка — все записи.
    #[serde(default)]
    pub filter: String,
    #[serde(default)]
    pub offset: usize,
    pub limit: usize,
}

/// Страница папки и счёт по всей папке.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FolderPage {
    pub items: Vec<FolderEntry>,
    pub has_more: bool,
    /// Сколько записей подходит под показ скрытых и поиск.
    pub total: usize,
    /// Сколько скрытых записей в папке, показаны они или нет.
    pub hidden_count: usize,
    /// Папка больше предела чтения: порядок и счёт относятся к прочитанной части.
    pub truncated: bool,
    /// Сколько записей пропущено: их имена не в UTF-8 или система этого
    /// компьютера их не принимает.
    pub unnamed: usize,
}

/// Чем кончилось действие над несколькими путями. Возвращается значением:
/// частичный итог — данные, а не ошибка, которую текст сервера мог бы
/// изобразить успехом.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BatchOutcome {
    /// Над сколькими путями действие выполнено целиком.
    pub done: usize,
    pub total: usize,
    /// Пути, к которым действие неприменимо: права ссылки не меняются.
    pub skipped: Vec<String>,
    /// На чём действие остановилось; `None`, если дошло до конца.
    pub stopped: Option<crate::file_failure::FileFailure>,
}
