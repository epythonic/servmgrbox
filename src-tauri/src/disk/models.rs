//! Типы дисков: что бэкенд отвечает интерфейсу и что получает от него. Пара к
//! ним — `models.ts`.

use crate::container_usage::ContainerUsageKind;
use crate::sudo::MeasureGap;
use serde::Serialize;

/// Ответ на измерение папки.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase", tag = "status")]
pub enum MeasureOutcome {
    Measured {
        measurement: Box<DiskMeasurement>,
    },
    /// Папки нет, или войти в неё нельзя.
    NoFolder,
}

/// Чем занята папка: самое большое в ней и чего измерить не удалось.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DiskMeasurement {
    pub folder: String,
    /// Папки и файлы от больших к меньшим. Мелких здесь нет; сама папка есть,
    /// если обход закончен.
    pub entries: Vec<DiskEntry>,
    /// Записи, имя которых нельзя передать одной строкой.
    pub unnamed: Vec<UnnamedEntry>,
    /// Сколько файлов и папок обойдено.
    pub walked: u64,
    /// Сколько папок не прочитано.
    pub unread: u64,
    /// Обход прерван по сроку: чего в нём нет, то не измерено.
    pub cut: bool,
    /// Записей было больше, чем показано.
    pub capped: bool,
    /// Измерена вся файловая система, и найденное можно сверить с занятым.
    pub whole: bool,
    /// Вид файловой системы, если папка — место подключения.
    pub file_system: Option<String>,
    /// Занято на файловой системе после обхода.
    pub used_bytes: Option<u64>,
    /// Удалённые файлы, которые держат процессы, со всех дисков сервера.
    pub held: Vec<HeldFile>,
    /// Почему обход шёл без root; `None` — он шёл от root.
    pub gap: Option<MeasureGap>,
}

/// Папка или файл и занятое ими место.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DiskEntry {
    pub path: String,
    /// Занятое место; у папки — вместе с содержимым.
    pub bytes: u64,
    pub kind: DiskEntryKind,
    /// Секунды эпохи Unix; `None`, если запись исчезла после обхода.
    pub modified_at: Option<i64>,
    /// Длина файла: у разреженного она больше занятого места.
    pub length_bytes: Option<u64>,
}

/// Что занимает место.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum DiskEntryKind {
    Folder,
    File,
    /// Ни файл, ни папка, или сервер вида не сообщил.
    Other,
}

/// Запись, в имени которой есть перевод строки.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UnnamedEntry {
    /// Папка, где она лежит.
    pub folder: String,
    /// Путь до перевода строки; он не настоящий.
    pub beginning: String,
    pub bytes: u64,
}

/// Удалённый файл, место которого ещё занято.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct HeldFile {
    /// Путь до удаления.
    pub path: String,
    pub bytes: u64,
    /// Где подключён его диск, главное место первым; пусто, если соединению его не
    /// видно.
    pub mounts: Vec<String>,
    /// Процессы, у которых он открыт, не больше двадцати.
    pub processes: Vec<HeldProcess>,
    /// Сколько процессов держат его всего.
    pub holders: u64,
}

/// Процесс, который держит удалённый файл.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct HeldProcess {
    pub pid: u32,
    pub name: Option<String>,
}

/// Место, занятое контейнерами, словами самой программы.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ContainerDiskUsage {
    /// `docker` или `podman`.
    pub program: String,
    pub kinds: Vec<ContainerUsageKind>,
}
