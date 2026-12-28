use crate::credentials::{Secret, SecretKind};
use crate::cron_failure::CronFailure;
use crate::cron_schedule::{CronKind, CronSummary};
use crate::server_failure::{ServerField, ServerReason};
use crate::ssh::ConnectionFailure;
use crate::ssh_agent::KeyUse;
use crate::tunnel_failure::TunnelFailure;
use serde::{Deserialize, Serialize};
use zeroize::Zeroize as _;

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

/// Сохранённый сервер и серверы, соединения которых закрыты: они относились к
/// прежним настройкам.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ServerSaveResult {
    pub server: ServerProfile,
    pub invalidated_server_ids: Vec<String>,
}

/// Итог удаления сервера.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ServerDeleteResult {
    pub invalidated_server_ids: Vec<String>,
    /// `false` — секреты ещё в зашифрованном файле: хранилище заперто, и сотрёт их
    /// следующее отпирание.
    pub secrets_erased: bool,
}

/// Сервер из файла со списком. Всё написано не здесь: показывать только текстом.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ListServer {
    pub name: String,
    pub host: String,
    /// Как в файле, хоть бы такого порта и не было.
    pub port: u32,
    pub username: String,
}

/// Сервер из файла, который на этом компьютере уже есть.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct KnownListServer {
    #[serde(flatten)]
    pub server: ListServer,
    /// Как он называется здесь.
    pub name_here: String,
    /// В файле он описан иначе; загрузка его всё равно не меняет.
    pub differs: bool,
}

/// Сервер из файла, который загрузить нельзя.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RefusedListServer {
    #[serde(flatten)]
    pub server: ListServer,
    pub(crate) reason: ServerReason,
    pub(crate) field: Option<ServerField>,
}

/// Что в файле со списком серверов и что с этим сделает загрузка.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ServerListPreview {
    /// Отпечаток файла: загрузка сверит, что он всё тот же.
    pub fingerprint: String,
    /// День выгрузки, `ГГГГ-ММ-ДД`.
    pub exported_on: String,
    /// Новые: их добавит загрузка.
    pub added: Vec<ListServer>,
    /// Уже есть: останутся как были.
    pub known: Vec<KnownListServer>,
    pub refused: Vec<RefusedListServer>,
}

/// Что сделать с сохранённым секретом.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(tag = "kind", content = "value", rename_all = "camelCase")]
pub enum SecretChange {
    #[default]
    Keep,
    Set(Secret),
    Clear,
}

/// Выбор по каждому секрету сервера. Прежние значения интерфейсу не отдаются,
/// поэтому «оставить» — отдельный ответ, а не пустая строка.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct SecretChanges {
    pub password: SecretChange,
    pub key_passphrase: SecretChange,
    pub sudo_password: SecretChange,
}

impl SecretChanges {
    /// Выбор вместе с видом секрета.
    pub(crate) fn each(&self) -> [(SecretKind, &SecretChange); 3] {
        [
            (SecretKind::Password, &self.password),
            (SecretKind::KeyPassphrase, &self.key_passphrase),
            (SecretKind::SudoPassword, &self.sudo_password),
        ]
    }
}

/// Какие секреты сервера сохранены.
#[derive(Debug, Clone, Copy, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SavedSecrets {
    pub password: bool,
    pub key_passphrase: bool,
    pub sudo_password: bool,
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

/// Закрытый ключ из `~/.ssh`, с которым можно подключиться.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SshKey {
    pub path: String,
    pub name: String,
    /// Тип ключа так, как его называет OpenSSH; `None`, если файл его не говорит.
    pub algorithm: Option<String>,
    /// Ключ открывается фразой.
    pub encrypted: bool,
}

/// Что за файл указан закрытым ключом.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum KeyFileState {
    Ready,
    /// Закрытый ключ с фразой.
    Encrypted,
    /// Открытая половина ключа: войти с ней нельзя.
    PublicKey,
    /// Формат PuTTY, приложение его не читает.
    Putty,
    /// Ключ в аппаратном брелоке: войти с ним можно только через агент.
    Hardware,
    NotAKey,
    Missing,
    /// Файл есть, но прочитать его не дают.
    Forbidden,
}

/// Ответ о файле ключа. Содержимого в нём нет.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct KeyFileCheck {
    pub state: KeyFileState,
    /// Тип ключа так, как его называет OpenSSH.
    pub algorithm: Option<String>,
}

/// Что ответил агент на вопрос о ключах.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum AgentState {
    Listed,
    /// Система адреса агента не назвала.
    NoAddress,
    /// По адресу никто не отвечает или отвечает не агент.
    Unavailable,
    /// Агент молчал до конца срока.
    Silent,
}

/// Ключ агента для выбора в форме.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AgentKeyChoice {
    /// Открытый ключ строкой: она и сохраняется в сервере.
    pub public_key: String,
    pub name: String,
    pub algorithm: String,
    pub fingerprint: String,
    pub usage: KeyUse,
}

/// Ключи агента или причина, по которой их не видно.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AgentKeys {
    pub state: AgentState,
    /// К кому обращались; `None`, если адреса нет.
    pub address: Option<String>,
    /// Слова системы; пусто, если их нет.
    pub detail: String,
    pub keys: Vec<AgentKeyChoice>,
    /// Ключ, о котором спросила форма: её сохранённого у агента может и не быть.
    pub known: Option<AgentKeyChoice>,
}

/// Что для формы сервера нашлось в `~/.ssh`.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SshSources {
    pub keys: Vec<SshKey>,
    pub entries: Vec<SshConfigEntry>,
}

/// Имя из `~/.ssh/config` с настройками, с которыми к нему подключился бы `ssh`.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SshConfigEntry {
    pub alias: String,
    /// Без `HostName` адресом служит само имя.
    pub host: String,
    pub username: Option<String>,
    pub port: u16,
    pub key_path: Option<String>,
    /// Вход через агент, если запись ведёт к нему.
    pub agent: Option<SshConfigAgent>,
    pub jump: Option<SshConfigJump>,
    /// В файле есть то, что приложение не вычисляет: условия `Match`, своя
    /// программа подключения, недоступный файл. Настройки могут отличаться.
    pub partial: bool,
}

/// Каким агентом и ключом входит запись `~/.ssh/config`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SshConfigAgent {
    /// Адрес из `IdentityAgent`; `None` — системный агент.
    pub path: Option<String>,
    /// Открытый ключ, на который указывает `IdentityFile`; без него ключ
    /// выбирает пользователь.
    pub key: Option<String>,
}

/// Промежуточный сервер из `ProxyJump`.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SshConfigJump {
    /// Как он записан в файле.
    pub name: String,
    pub host: String,
    pub username: Option<String>,
    pub port: u16,
    /// Промежуточных серверов несколько, этот из них последний.
    pub several: bool,
}

/// Состояние хранилища паролей.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CredentialStatus {
    /// Файл хранилища есть; до первого секрета его не бывает.
    pub configured: bool,
    pub unlocked: bool,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ServerCapabilities {
    pub distro: Option<String>,
    pub package_manager: Option<String>,
    pub init_system: Option<String>,
    pub systemd: bool,
    pub docker: bool,
    pub podman: bool,
    pub sudo: bool,
    pub journalctl: bool,
    pub logread: bool,
    pub cron: bool,
    /// Архитектура по `uname -m`; `None`, если сервер её не назвал.
    pub architecture: Option<String>,
    pub coreutils_variant: String,
    pub root: bool,
}

/// Удачное подключение к серверу и то, что на нём есть.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ServerConnection {
    pub server_id: String,
    pub connected_at: String,
    /// От этого зависит, какие разделы открываются; узнаётся сразу после входа.
    pub capabilities: ServerCapabilities,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MemoryStats {
    pub used_bytes: u64,
    pub free_bytes: u64,
    pub total_bytes: u64,
    pub percent: f64,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SwapStats {
    pub used_bytes: u64,
    pub total_bytes: u64,
    pub percent: f64,
}

/// Файловая система сервера: одна запись, сколько бы раз она ни была подключена.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FileSystem {
    /// Главное место подключения.
    pub mount: String,
    /// Остальные папки, где она подключена.
    pub other_mounts: Vec<String>,
    /// Устройство, папка на другом сервере или другое имя источника.
    pub source: String,
    /// Вид, как его называет ядро: `ext4`, `btrfs`, `nfs4`.
    pub file_system: String,
    pub kind: FileSystemKind,
    /// `None` — сервер размера не сообщил.
    pub space: Option<SpaceUsage>,
    /// `None` — файловая система inode не считает.
    pub inodes: Option<InodeUsage>,
    /// Не ответила в срок.
    pub silent: bool,
}

/// Где лежат данные файловой системы.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum FileSystemKind {
    Disk,
    /// На другом сервере: чтение идёт через сеть и может не закончиться.
    Network,
    /// В оперативной памяти.
    Memory,
}

/// Место на файловой системе.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SpaceUsage {
    pub total_bytes: u64,
    pub used_bytes: u64,
    /// Доступно обычному пользователю.
    pub available_bytes: u64,
    /// Оставлено для root и служебных данных: размер минус занятое и доступное.
    pub reserved_bytes: u64,
    /// Доля занятого, как в `df`: без оставленного для root.
    pub percent: f64,
}

/// Число файлов, которое файловая система ещё может создать.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct InodeUsage {
    pub total: u64,
    pub used: u64,
    pub percent: f64,
}

/// Сетевой интерфейс в обзоре. Имени нет, когда сервер назвал только адреса
/// (`hostname -I` без программы `ip`).
#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct OverviewInterface {
    pub name: Option<String>,
    pub addresses: Vec<String>,
}

/// Счётчики времени процессора из `/proc/stat` с начала работы сервера. Их
/// разница между двумя чтениями даёт загрузку за этот промежуток.
#[derive(Debug, Clone, Copy, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct CpuTicks {
    /// Время не в простое: всё, кроме idle и iowait.
    pub busy: u64,
    pub total: u64,
}

/// Процессор в обзоре. Каждое поле — то, что сервер сообщил; `None` значит,
/// что он этого не сообщил.
#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct CpuOverview {
    pub ticks: Option<CpuTicks>,
    /// Загрузка за четверть секунды внутри одного чтения, в процентах. Нужна,
    /// пока нет второго чтения; дальше интерфейс считает по `ticks`.
    pub percent: Option<f64>,
    pub cores: Option<u32>,
    pub model: Option<String>,
}

/// Обзор сервера одним ответом. Чего сервер не сообщил, того в ответе нет:
/// `None` или пустой список, а не ноль и не слово-заглушка.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ServerOverview {
    pub server_id: String,
    /// Когда приложение получило ответ, по своим часам.
    pub collected_at: String,
    pub hostname: Option<String>,
    pub os: Option<String>,
    pub kernel: Option<String>,
    pub architecture: Option<String>,
    pub cpu: CpuOverview,
    /// `None` — память прочитать не удалось.
    pub memory: Option<MemoryStats>,
    /// `None` — сведений нет; нулевой объём — подкачка не настроена.
    pub swap: Option<SwapStats>,
    pub disks: Vec<FileSystem>,
    pub uptime_seconds: Option<u64>,
    /// Средняя нагрузка за 1, 5 и 15 минут.
    pub load_averages: Option<[f64; 3]>,
    pub interfaces: Vec<OverviewInterface>,
}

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

/// Почему измерение шло с правами пользователя.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MeasureGap {
    pub reason: RightsGap,
    /// Слова sudo; пусто, если их нет.
    pub detail: String,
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

/// Образы, контейнеры, тома или кэш сборки.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ContainerUsageKind {
    /// Название вида, как его пишет программа: `Images`, `Local Volumes`.
    pub name: String,
    pub count: Option<u64>,
    /// Сколько из них используется.
    pub active: Option<u64>,
    /// Округлённый размер, например `1.2GB`.
    pub size: String,
    pub reclaimable: String,
}

/// Состояние процесса по букве ядра.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum ProcessState {
    Running,
    Sleeping,
    /// Ждёт диска или сети и до конца ожидания не замечает даже KILL.
    Waiting,
    Stopped,
    /// Уже завершён; запись уберёт родитель.
    Zombie,
    /// Главный поток завершился, остальные работают.
    Headless,
    Idle,
    Other,
}

/// Процесс сервера. Узнаётся по паре «номер, время запуска»: один номер по
/// очереди достаётся разным процессам.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ProcessInfo {
    pub pid: u32,
    /// Время запуска в тиках от включения сервера.
    pub started_ticks: u64,
    pub parent: u32,
    pub name: String,
    /// Начало командной строки; `None`, если её нет или ей нельзя верить.
    pub command: Option<String>,
    pub user_id: u32,
    /// Имя пользователя; `None`, если сервер его не знает.
    pub user: Option<String>,
    pub state: ProcessState,
    pub kernel: bool,
    pub threads: u32,
    /// Сколько тиков процессора процесс занял с запуска.
    pub cpu_ticks: u64,
    /// То же полсекунды назад, если счётчики читались дважды.
    pub earlier_cpu_ticks: Option<u64>,
    /// Занятая память вместе с общей; у потоков ядра её нет.
    pub memory_bytes: Option<u64>,
    /// Через процесс идёт это подключение.
    pub guards_access: bool,
}

/// Процессы сервера и то, без чего их счётчики ничего не значат.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ProcessList {
    pub processes: Vec<ProcessInfo>,
    /// Время работы сервера в секундах, когда прочитаны счётчики.
    pub uptime_seconds: f64,
    /// То же для `earlier_cpu_ticks`.
    pub earlier_uptime_seconds: Option<f64>,
    pub ticks_per_second: u32,
    pub cores: Option<u32>,
    pub memory_total_bytes: Option<u64>,
    /// Сервер показывает пользователю только его собственные процессы.
    pub own_only: bool,
}

/// Контейнер, в котором работает процесс.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ProcessContainer {
    pub engine: ContainerEngine,
    /// Начало идентификатора.
    pub id: String,
}

/// Сведения о процессе, которых нет в списке.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ProcessDetails {
    /// Полная командная строка; `None`, если её нет.
    pub command: Option<String>,
    /// Рабочая папка и файл программы; чужие видны не всем.
    pub folder: Option<String>,
    pub program: Option<String>,
    pub unit: Option<SystemdUnit>,
    pub container: Option<ProcessContainer>,
}

/// Чем закончилось завершение процесса.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum SignalOutcome {
    Ended,
    /// Через три секунды процесс ещё работает.
    Running,
    /// Завершён, но родитель ещё не убрал запись.
    Zombie,
}

/// Загружен ли юнит службы и почему нет.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum LoadState {
    Loaded,
    /// Файла юнита нет; служба в списке только потому, что упала.
    NotFound,
    Masked,
    /// Файл юнита есть, но прочитать его systemd не смог.
    Error,
    /// Слово, которого приложение не знает.
    Other,
}

/// Что служба делает сейчас.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ActiveState {
    Active,
    Inactive,
    Failed,
    Activating,
    Deactivating,
    Reloading,
    /// Слово, которого приложение не знает.
    Other,
}

/// Запускается ли служба при загрузке сервера и можно ли этим управлять.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Autostart {
    Enabled,
    Disabled,
    /// Включить и выключить нельзя: у юнита нет раздела установки (`static`),
    /// он создан другим (`indirect`, `alias`, `generated`) или временный.
    Unmanaged,
    Masked,
    /// Включён до перезагрузки сервера.
    Runtime,
    /// Слово, которого приложение не знает; оно лежит в `autostart_raw`.
    Other,
}

/// Служба systemd в списке. Чего сервер не сообщил, того в записи нет.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ServiceUnit {
    pub name: String,
    pub description: Option<String>,
    pub load: LoadState,
    pub active: ActiveState,
    /// Подсостояние как его назвал systemd (`running`, `exited`, `dead`…):
    /// их набор зависит от вида службы.
    pub sub: String,
    pub autostart: Option<Autostart>,
    /// Состояние файла юнита словом systemd, когда `autostart` — `Other`.
    pub autostart_raw: Option<String>,
    /// Через эту службу приложение подключено к серверу: остановить или
    /// выключить её значит потерять доступ.
    pub guards_access: bool,
}

/// Все службы сервера: упавшие первыми.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ServiceList {
    pub units: Vec<ServiceUnit>,
    /// Служб больше предела чтения: показаны не все.
    pub truncated: bool,
}

/// Сведения об одной службе. Чего сервер не сообщил, того в записи нет: у
/// остановленной службы нет ни процесса, ни памяти.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ServiceProfile {
    pub unit: ServiceUnit,
    /// С какого времени служба в нынешнем состоянии, секунды с начала эпохи.
    pub since: Option<i64>,
    pub main_pid: Option<u32>,
    pub memory_bytes: Option<u64>,
    pub tasks: Option<u64>,
    /// Команда запуска, как её записал systemd.
    pub command: Option<String>,
    pub unit_file: Option<String>,
    /// Итог последнего запуска словом systemd (`success`, `exit-code`…).
    pub result: Option<String>,
    /// Код выхода главного процесса последнего запуска.
    pub exit_status: Option<i32>,
    /// Умеет ли служба перечитывать настройки без перезапуска.
    pub can_reload: bool,
    /// Последние строки журнала службы; `None`, если на сервере нет
    /// `journalctl`.
    pub journal: Option<Vec<String>>,
    /// В `journal` только записи пользователя соединения: остальные ему не видны.
    pub journal_partial: bool,
}

/// Действие со службой.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ServiceAction {
    Start,
    Stop,
    Restart,
    Reload,
    Enable,
    Disable,
}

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

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TransferProgress {
    pub transfer_id: String,
    pub direction: String,
    pub path: String,
    pub completed_bytes: u64,
    pub total_bytes: u64,
    pub completed_files: u64,
    pub total_files: u64,
    pub done: bool,
    pub error: Option<String>,
}

/// Состояние контейнера. Слова Docker и Podman, которые значат одно и то же,
/// сведены вместе.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ContainerState {
    Running,
    /// Падает и запускается снова по политике перезапуска.
    Restarting,
    Paused,
    Exited,
    /// Создан, но ни разу не запускался.
    Created,
    /// Останавливается или удаляется.
    Removing,
    Dead,
    /// Слово, которого приложение не знает; оно лежит рядом.
    Other,
}

/// Итог проверки здоровья. У контейнера без проверки его нет.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ContainerHealth {
    Healthy,
    Unhealthy,
    /// Проверка ещё не дала ответа.
    Starting,
}

/// Контейнер в списке. Чего программа не сообщила, того нет.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Container {
    /// Полный идентификатор.
    pub id: String,
    pub name: String,
    pub image: String,
    pub state: ContainerState,
    /// Слово программы, если приложение его не знает.
    pub state_raw: Option<String>,
    pub health: Option<ContainerHealth>,
    /// Когда запущен в последний раз, секунды Unix.
    pub started_at: Option<i64>,
    pub finished_at: Option<i64>,
    /// Сколько секунд работает, по часам сервера; у неработающего этого нет.
    pub running_seconds: Option<i64>,
    /// Код последнего завершения; у работающего его нет.
    pub exit_code: Option<i32>,
    /// Завершился с ошибкой, и системе при этом не хватило отведённой ему памяти.
    pub out_of_memory: bool,
    /// Порты в записи программы: `0.0.0.0:8080->80/tcp`.
    pub ports: Vec<String>,
    pub restart_policy: Option<String>,
    /// Создан с `--rm`: остановка удалит его вместе с безымянными томами.
    pub auto_remove: bool,
    /// Проект Compose, который создал контейнер.
    pub project: Option<String>,
}

/// Чем кончилось действие, которое программа выполнила без ошибки.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(
    rename_all = "camelCase",
    rename_all_fields = "camelCase",
    tag = "kind"
)]
pub enum ContainerOutcome {
    /// Контейнер на месте, и вот его состояние.
    Present { container: Box<Container> },
    /// Контейнера больше нет: его удалили или он удалил себя сам.
    Gone,
    /// Действие выполнено, но состояние после него прочитать не удалось.
    /// Повторять его нельзя, поэтому это не ошибка.
    Unknown { detail: String },
}

/// Нагрузка одного работающего контейнера.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ContainerLoad {
    /// Идентификатор, обычно сокращённый: начало полного.
    pub id: String,
    pub cpu_percent: Option<f64>,
    pub memory_percent: Option<f64>,
    pub memory_usage_bytes: Option<u64>,
    pub memory_limit_bytes: Option<u64>,
}

/// Весь список ресурсов одного вида.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ResourceList<T> {
    /// Программа, которая ответила: `docker` или `podman`.
    pub runtime: String,
    pub items: Vec<T>,
    /// Записей больше предела чтения, и показаны не все.
    pub truncated: bool,
}

/// Метка образа. Образ с двумя метками занимает две записи.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ContainerImage {
    pub id: String,
    /// Имя без метки; `None` у безымянного образа.
    pub repository: Option<String>,
    pub tag: Option<String>,
    pub size_bytes: Option<u64>,
    /// Когда собран, секунды Unix.
    pub created_at: Option<i64>,
}

/// Том.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ContainerVolume {
    pub name: String,
    pub driver: Option<String>,
    /// Папка тома на сервере.
    pub mountpoint: Option<String>,
    /// Пользуется ли томом хоть один контейнер, в том числе остановленный;
    /// `None` — программа этого не сообщила.
    pub in_use: Option<bool>,
}

/// Сеть.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ContainerNetwork {
    pub id: String,
    pub name: String,
    pub driver: Option<String>,
    pub scope: Option<String>,
    /// Встроенная сеть: удалить её программа не даёт.
    pub builtin: bool,
}

/// Подключённая к контейнеру папка или том.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ContainerMount {
    /// Имя тома или путь на сервере.
    pub source: String,
    pub destination: String,
    pub read_only: bool,
}

/// Сведения о контейнере. Значений переменных окружения здесь нет намеренно:
/// в них бывают пароли.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ContainerProfile {
    pub container: Container,
    /// Точка входа и команда одной строкой.
    pub command: Option<String>,
    pub mounts: Vec<ContainerMount>,
    pub networks: Vec<String>,
    /// Имена переменных окружения.
    pub environment: Vec<String>,
    pub memory_limit_bytes: Option<u64>,
    pub cpu_limit: Option<String>,
    /// Последние строки журнала, stdout и stderr вместе; `None` — программа
    /// журнал не отдала, причина в `journal_error`.
    pub journal: Option<Vec<String>>,
    pub journal_error: Option<String>,
}

/// Действие с контейнером.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ContainerAction {
    Start,
    Stop,
    Restart,
    Pause,
    Unpause,
    Remove,
}

/// Вид ресурса, у которого есть имя и который можно создать или удалить.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ResourceKind {
    Container,
    Image,
    Volume,
    Network,
}

/// Когда контейнер запускается снова сам.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum RestartPolicy {
    #[default]
    No,
    Always,
    UnlessStopped,
    OnFailure,
}

/// Новый контейнер. Он всегда работает в фоне.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct ContainerDraft {
    pub image: String,
    pub name: String,
    /// Аргументы образа одной строкой, с кавычками как в оболочке.
    pub command: String,
    pub ports: Vec<String>,
    /// Записи `ИМЯ=значение`.
    pub environment: Vec<String>,
    pub volumes: Vec<String>,
    pub network: String,
    pub restart_policy: RestartPolicy,
    pub remove_on_exit: bool,
    pub memory: String,
    pub cpus: String,
}

/// Чем открыть терминал внутри контейнера: команда для сеанса на сервере.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ContainerExec {
    pub command: String,
    /// Оболочка, которая нашлась в контейнере.
    pub shell: String,
}

/// Протокол открытого порта или соединения.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum SocketProtocol {
    Tcp,
    Udp,
}

/// На каких адресах ждёт порт. Пускает ли к нему файрвол, отсюда не видно.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum ListenScope {
    /// Только сам сервер.
    Loopback,
    /// Один адрес сервера.
    Address,
    /// Все адреса.
    All,
}

/// Состояние соединения TCP; у UDP бывает только `Established`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum SocketState {
    Established,
    SynSent,
    SynReceived,
    FinWait1,
    FinWait2,
    TimeWait,
    CloseWait,
    LastAck,
    Closing,
    Closed,
}

/// Сколько соединений с одним адресом в этом состоянии.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PeerState {
    pub state: SocketState,
    pub count: u64,
}

/// Соединения с одним удалённым адресом, сложенные вместе.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Peer {
    pub protocol: SocketProtocol,
    pub address: String,
    /// Удалённый порт; у клиентов открытого порта он случайный и не назван.
    pub port: Option<u16>,
    pub count: u64,
    pub states: Vec<PeerState>,
}

/// Полный счёт соединений, даже если адреса перечислены не все.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SocketCount {
    pub active: u64,
    pub opening: u64,
    pub closing: u64,
    /// Число разных удалённых адресов.
    pub addresses: u64,
}

/// Чем запущен контейнер.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ContainerEngine {
    Docker,
    Podman,
}

/// Контейнер, которому принадлежит порт.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SocketContainer {
    pub engine: ContainerEngine,
    /// Начало идентификатора; известно, если контейнер живёт в сети сервера.
    pub id: Option<String>,
    /// Адрес и порт контейнера; известны, если порт опубликовал Docker. По
    /// адресу различаются контейнеры на одном порту разных адресов сервера.
    pub address: Option<String>,
    pub port: Option<u16>,
}

/// Служба или сокет systemd, которым принадлежит порт или процесс.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SystemdUnit {
    pub name: String,
    /// Служба пользователя, а не системы: в «Службах» её нет.
    pub user: bool,
}

/// Учётная запись, от имени которой открыт порт.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SocketOwner {
    pub id: u32,
    pub name: Option<String>,
}

/// Открытый порт на одном адресе.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Listener {
    pub protocol: SocketProtocol,
    pub address: String,
    pub port: u16,
    pub scope: ListenScope,
    /// Принимает ли порт на `::` и IPv4; `None` — узнать не удалось.
    pub also_ipv4: Option<bool>,
    /// Номер сокета в ядре: пока порт открыт, он не меняется.
    pub socket: String,
    pub owner: SocketOwner,
    pub unit: Option<SystemdUnit>,
    pub container: Option<SocketContainer>,
    pub total: SocketCount,
    /// Самые частые адреса; все посчитаны в `total`.
    pub peers: Vec<Peer>,
}

/// Программа, которая держит открытый порт.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SocketProgram {
    pub socket: String,
    pub name: String,
    /// Процессы программы: один и тот же может держать несколько сокетов порта.
    pub pids: Vec<u32>,
    pub unit: Option<SystemdUnit>,
    pub container: Option<SocketContainer>,
}

/// Открытые порты и соединения сервера.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SocketList {
    pub listeners: Vec<Listener>,
    /// Куда подключается сам сервер; самые частые первыми.
    pub outgoing: Vec<Peer>,
    pub outgoing_total: SocketCount,
    /// Программы, которые видит пользователь соединения.
    pub programs: Vec<SocketProgram>,
    /// Читал root: других программ, чем в `programs`, уже не узнать.
    pub all_programs: bool,
    /// Порт, через который подключено приложение.
    pub ssh_port: Option<u16>,
}

/// Программы открытых портов, прочитанные от root.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase", tag = "status")]
pub enum SocketOwners {
    Read { programs: Vec<SocketProgram> },
    Unknown { reason: RightsGap, detail: String },
}

/// Откуда журнал.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase", tag = "kind")]
pub enum LogSource {
    /// Системный журнал: journald, а без него память или файл `syslogd`.
    System,
    /// Записи одной службы systemd.
    Service {
        name: String,
    },
    Container {
        name: String,
    },
    /// Запущенный проект Compose; `service` оставляет одну его службу.
    Compose {
        project: String,
        service: Option<String>,
    },
    /// Файл сервера, а с `container` — файл внутри контейнера.
    File {
        path: String,
        container: Option<String>,
    },
}

/// С какого времени показывать записи.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum LogPeriod {
    /// За последний час.
    Hour,
    /// С начала дня по часам сервера.
    Today,
}

/// Наименьшая важность записи.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum LogLevel {
    Error,
    Warning,
}

/// Какой журнал показать. Время и уровень действуют, только если источник их
/// понимает: время — у journald, контейнеров и Compose, уровень — у journald.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LogRequest {
    pub source: LogSource,
    /// Сколько последних строк показать до новых.
    pub lines: u32,
    pub since: Option<LogPeriod>,
    pub level: Option<LogLevel>,
}

/// Просьба следить за журналом.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LogStreamRequest {
    pub session_id: String,
    pub server_id: String,
    pub log: LogRequest,
}

/// Что на самом деле показано.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase", tag = "kind")]
pub enum LogOrigin {
    /// Журнал systemd.
    Journal,
    /// Память `syslogd`.
    Buffer,
    File {
        path: String,
    },
    /// Docker, Podman или Compose.
    Program,
}

/// Слежение началось.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LogStreamStarted {
    pub session_id: String,
    pub origin: LogOrigin,
    /// Показаны только записи пользователя соединения: остальные ему не видны.
    pub partial: bool,
}

/// Новые строки журнала. Следующие придут, когда интерфейс покажет эти.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LogOutput {
    pub session_id: String,
    pub text: String,
    /// Сколько строк перед этими отброшено: их было больше предела.
    pub dropped: u64,
}

/// Событие о конце слежения.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LogStreamClosed {
    pub session_id: String,
    pub end: SessionEnd,
}

/// Файл журнала из `/var/log`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LogFile {
    pub path: String,
    /// Байт.
    pub size: u64,
    /// Время изменения, секунды с начала эпохи.
    pub modified: i64,
    /// Может ли читать его тот, от чьего имени прочитан список.
    pub readable: bool,
}

/// Файлы журналов, свежие первыми.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LogFiles {
    pub files: Vec<LogFile>,
    /// Есть папки, в которые войти нельзя: файлы в них не названы.
    pub closed_folders: bool,
    /// Файлов больше предела.
    pub truncated: bool,
}

/// Просьба открыть терминал.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TerminalRequest {
    pub session_id: String,
    pub server_id: String,
    pub cols: u32,
    pub rows: u32,
    /// Команда вместо оболочки.
    pub command: Option<String>,
}

/// Терминал открыт.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TerminalStarted {
    pub session_id: String,
    pub server_id: String,
}

/// Новый размер экрана терминала, знакомест.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TerminalResize {
    pub session_id: String,
    pub cols: u32,
    pub rows: u32,
}

/// Вывод терминала. `size` интерфейс возвращает, когда показал его.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TerminalOutput {
    pub session_id: String,
    pub data: String,
    pub size: usize,
}

/// Чем закончился долгий сеанс: терминал или слежение за журналом.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase", tag = "kind")]
pub enum SessionEnd {
    /// Оболочка или команда закончилась; без кода, если он не пришёл или
    /// программу убил сигнал.
    Exited { status: Option<i32> },
    /// Связь потеряна: что стало с программой, неизвестно.
    Lost { detail: String },
    /// Закрыт приложением.
    Closed,
}

/// Событие о конце терминала.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TerminalClosed {
    pub session_id: String,
    pub end: SessionEnd,
}

/// Что сейчас работает в терминале.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase", tag = "state")]
pub enum TerminalJob {
    /// Ждёт только оболочка: закрытие ничего не оборвёт.
    Idle,
    /// Работает программа; имени нет, если сервер его не назвал.
    Running { name: Option<String> },
    /// Узнать не удалось.
    Unknown,
}

/// Работает ли программа cron.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) enum CronDaemon {
    Running,
    /// Процессы сервера видны, и cron среди них нет.
    Absent,
    /// Чужие процессы не видны или программа не узнана: ничего утверждать нельзя.
    Hidden,
}

/// Откуда задача.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub(crate) enum CronOrigin {
    /// Crontab подключённого пользователя; только такие задачи можно менять.
    User,
    /// Системный файл `path`.
    System { path: String, line: usize },
}

/// Почему cron этого сервера пропустит задачу.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) enum CronSkipReason {
    /// `crond` из BusyBox системных файлов не читает.
    BusyBox,
    /// Файл с таким именем в `/etc/cron.d` не читается.
    FileName,
    /// Владелец файла или ссылки на него — не root.
    Owner,
    /// Писать в файл может не только владелец.
    Writable,
    /// Файл исполняемый: такие не читает cronie.
    Executable,
    /// У файла есть другие имена (жёсткие ссылки).
    HardLinks,
    /// Пользователя из строки на сервере нет. В Debian из-за этого пропускается
    /// весь файл.
    NoUser,
    /// Строка негодна. В Debian из-за неё пропускается весь файл.
    BadLine,
    /// Пустая на вид строка содержит возврат каретки: файл сохранён в Windows.
    CarriageReturn,
    /// После последней строки нет перевода строки.
    NoNewline,
}

/// Пропуск задачи.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct CronSkip {
    pub reason: CronSkipReason,
    /// Строка файла, в которой дело, начиная с 1.
    pub line: Option<usize>,
}

/// Когда задача запустится.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub(crate) enum CronRun {
    /// Время по часам сервера в формате RFC 3339.
    Next { at: String },
    /// Вместе с программой cron.
    AtStart,
    /// Никогда: такой даты не бывает.
    Never,
    /// По поясу из файла, а не по часам сервера; время не считается.
    OtherZone { zone: String },
    /// Задача отключена.
    Disabled,
    /// Cron её пропустит.
    Skipped { skip: CronSkip },
    /// Расписание не понято или часы сервера не прочитаны.
    Unknown,
}

/// Задача cron.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct CronJob {
    pub id: String,
    pub origin: CronOrigin,
    /// От чьего имени выполняется.
    pub user: String,
    pub schedule: String,
    pub summary: CronSummary,
    pub command: String,
    pub enabled: bool,
    pub run: CronRun,
}

/// Список задач и всё, без чего его легко понять неверно.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct CronList {
    /// Часы сервера в формате RFC 3339.
    pub clock: Option<String>,
    pub program: CronKind,
    pub daemon: CronDaemon,
    pub jobs: Vec<CronJob>,
    /// Почему не прочитан crontab пользователя.
    pub user_failure: Option<CronFailure>,
    /// Системные файлы, которые нельзя прочитать.
    pub unread: Vec<String>,
    /// Файлы, показанные не целиком.
    pub cut: Vec<String>,
}

/// Ближайшие запуски расписания, которое ещё не сохранено.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct CronForecast {
    pub summary: CronSummary,
    pub run: CronRun,
    /// До трёх запусков подряд по часам сервера, RFC 3339.
    pub runs: Vec<String>,
}

/// Что сделать с задачей пользователя.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum CronAction {
    Enable,
    /// Задача остаётся в crontab закомментированной строкой.
    Disable,
    Delete,
}

/// Новая задача (без `id`) или правка существующей.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CronJobInput {
    pub id: Option<String>,
    pub schedule: String,
    pub command: String,
    #[serde(default)]
    pub enabled: bool,
}

/// Менеджер пакетов, с которым умеет работать приложение.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum PackageManager {
    Apt,
    Apk,
}

/// Новая версия установленного пакета.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PackageUpgrade {
    pub version: String,
    /// Закрывает ли обновление уязвимость; `None` — менеджер этого не говорит.
    pub security: Option<bool>,
}

/// Установленный пакет.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Package {
    /// Имя, которое понимает менеджер: у пакета чужой архитектуры — вместе с
    /// ней (`libc6:armhf`).
    pub name: String,
    pub version: String,
    pub architecture: String,
    pub description: String,
    /// Администратор удержал пакет на этой версии.
    pub held: bool,
    pub upgrade: Option<PackageUpgrade>,
}

/// Работает ли сейчас с пакетами какая-нибудь программа.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase", tag = "status")]
pub enum PackageWork {
    Idle,
    /// Работает; имя программы известно не всегда.
    Busy {
        program: Option<String>,
    },
    /// Сервер не показывает, кто держит замки.
    Unknown,
}

/// Состояние пакетов сервера.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PackageState {
    pub manager: PackageManager,
    pub packages: Vec<Package>,
    /// Прочитаны ли обновления. Если нет, то отсутствие `upgrade` у пакета
    /// ничего не значит.
    pub upgrades_known: bool,
    /// Что менеджер сказал о репозиториях; пусто, если всё в порядке.
    pub detail: String,
    /// Когда сервер обновлял списки репозиториев, секунды Unix; `None` — ни
    /// разу.
    pub lists_updated_at: Option<i64>,
    pub work: PackageWork,
    /// Ненастроенные пакеты. Пусто, пока с пакетами кто-то работает.
    pub unfinished: Vec<String>,
    /// Работа менеджера оборвана: без её окончания он ничего не изменит.
    pub interrupted: bool,
    /// Нужна ли серверу перезагрузка.
    pub reboot: RebootNeed,
}

/// Нужна ли серверу перезагрузка. `running` — версия работающего ядра; пусто,
/// если сервер её не назвал.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(
    tag = "state",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum RebootNeed {
    Needed {
        running: String,
        reason: RebootReason,
    },
    /// Так сказал сам сервер.
    NotNeeded { running: String },
    /// Признаков нет, но и узнать наверняка нечем.
    Unknown { running: String },
}

/// Почему серверу нужна перезагрузка.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(
    tag = "kind",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum RebootReason {
    /// Сервер отметил это сам; `packages` — кто попросил, если известно.
    Flag { packages: Vec<String> },
    /// Установлено ядро того же вида новее работающего.
    NewerKernel { installed: String },
    /// Файлов работающего ядра больше нет: на его месте другое.
    KernelRemoved,
    /// Так ответила программа `needs-restarting`.
    Tool,
}

/// Запустится ли сервер SSH со своими настройками.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "state", rename_all = "camelCase")]
pub enum SshConfigVerdict {
    Valid,
    /// Не запустится; `detail` — слова sshd.
    Invalid {
        detail: String,
    },
    /// Проверить нечем: соединение обслуживает другая программа.
    Unknown,
}

/// Что сделать с питанием сервера.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum PowerKind {
    Reboot,
    PowerOff,
}

/// Назначенное на сервере, кем бы оно ни было назначено.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PowerPlan {
    /// Вид; `None` — незнакомый приложению, его имя в `word`.
    pub kind: Option<PowerKind>,
    /// Вид словом logind.
    pub word: String,
    /// Срок в микросекундах Unix по часам сервера.
    pub at_micros: u64,
    /// Сообщение тому, кто работает на сервере; пусто, если его нет.
    pub message: String,
}

/// Что известно о назначенном.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "state", rename_all = "camelCase")]
pub enum PlanReading {
    Planned {
        plan: PowerPlan,
    },
    Nothing,
    /// Узнать не у кого: срок на этом сервере держит не logind.
    Unknown,
}

/// Признак загрузки: у новой загрузки он другой.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BootSign {
    /// `boot_id` ядра. В контейнере он общий с хозяином.
    pub boot_id: String,
    /// Когда запущен PID 1, в тактах ядра; пусто, если сервер это скрывает.
    pub init_started: String,
}

/// Кто работает на сервере за терминалом.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SignedIn {
    pub name: String,
    pub terminal: String,
    /// Откуда подключён; пусто, если сервер не сказал.
    pub from: String,
}

/// Программа, которая просит не выключать сервер.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ShutdownHolder {
    pub who: String,
    pub why: String,
}

/// Запустится ли служба доступа сама.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum AccessAutostart {
    Yes,
    No,
    Unknown,
}

/// Всё, что нужно знать до перезагрузки или выключения.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PowerState {
    /// Часы сервера, секунды Unix.
    pub server_time: i64,
    pub boot: BootSign,
    /// Может ли сервер держать срок.
    pub keeps_time: bool,
    pub plan: PlanReading,
    /// Обычным пользователям вход уже закрыт.
    pub login_closed: bool,
    /// `None` — сервер не умеет этого сказать.
    pub people: Option<Vec<SignedIn>>,
    pub holders: Vec<ShutdownHolder>,
    pub work: PackageWork,
    /// Установка пакетов оборвана.
    pub interrupted: bool,
    /// Служба, через которую пришло соединение; `None`, если не узнать.
    pub access_unit: Option<String>,
    pub autostart: AccessAutostart,
    pub reboot: RebootNeed,
}

/// Вернётся ли доступ к серверу после перезагрузки.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AccessForecast {
    pub config: SshConfigVerdict,
    pub access_unit: Option<String>,
    pub autostart: AccessAutostart,
}

/// Просьба перезагрузить или выключить сервер.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PowerRequest {
    pub kind: PowerKind,
    /// Через сколько минут; `None` — сразу.
    pub minutes: Option<u32>,
    /// Пользователь согласен, что доступ к серверу может пропасть.
    #[serde(default)]
    pub access_loss_accepted: bool,
}

/// Чем закончилась просьба.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "outcome", rename_all = "camelCase")]
pub enum PowerOutcome {
    /// Назначено: это прочитано с сервера.
    Planned { state: Box<PowerState> },
    /// Сервер начал перезагрузку или выключение, связь с ним прервётся.
    Started,
    /// Связь пропала раньше ответа. Команда не повторяется.
    Unknown { detail: String },
}

/// Готовая очистка.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(
    tag = "kind",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum CleanupJob {
    /// Старые файлы журнала systemd, пока он больше `keep_megabytes`.
    Journal { keep_megabytes: u32 },
    /// Скачанные файлы пакетов.
    Packages,
    /// Образы без имени и кэш сборки.
    Containers,
}

/// Сколько места могут освободить очистки.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CleanupSizes {
    /// Почему не прочитано то, что закрыто для пользователя соединения.
    pub gap: Option<MeasureGap>,
    /// `None` — журнала systemd здесь нет или он не прочитан.
    pub journal_bytes: Option<u64>,
    /// Менеджер пакетов; пусто, если его нет или он не прочитан.
    pub manager: String,
    /// `None` — менеджер не хранит скачанное, не поддержан или не прочитан.
    pub packages_bytes: Option<u64>,
    /// `None` — на сервере нет ни Docker, ни Podman, или они не ответили.
    pub containers: Option<ContainerLeftovers>,
    /// Docker или Podman есть, но отвечает только root, а он недоступен.
    pub containers_closed: bool,
    /// Почему не ответили Docker и Podman; пусто, если их нет.
    pub containers_detail: String,
}

/// Что осталось от сборок и замен образов.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ContainerLeftovers {
    pub program: String,
    /// Сколько образов без имени; `None`, если программа не ответила.
    pub images: Option<u32>,
    /// Размер кэша сборки словами программы; `None`, если его нет.
    pub build_cache: Option<String>,
}

/// Чем закончилась очистка.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(
    tag = "outcome",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum CleanupOutcome {
    /// Журнал или файлы пакетов: занятое до и после.
    Measured { before_bytes: u64, after_bytes: u64 },
    /// Образы и кэш сборки: освобождённое словами программы.
    Containers {
        images_removed: Option<u32>,
        images_freed: Option<String>,
        cache_freed: Option<String>,
        /// Что программа не смогла удалить; пусто, если ошибок не было.
        problem: String,
    },
    /// Связь пропала раньше ответа. Очистка не повторяется.
    Unknown { detail: String },
}

/// Пакет, найденный в репозиториях.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FoundPackage {
    pub name: String,
    pub description: String,
}

/// Итог поиска в репозиториях.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PackageSearch {
    pub packages: Vec<FoundPackage>,
    /// Найдено больше, чем показано.
    pub more: bool,
}

/// Сведения о пакете из репозитория или из базы установленных.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PackageDetails {
    pub version: String,
    /// Полное описание, абзацы разделены пустой строкой.
    pub description: String,
    pub homepage: Option<String>,
    pub installed_bytes: Option<u64>,
    pub depends: Vec<String>,
}

/// Что сделать с пакетами.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase", tag = "kind")]
pub enum PackageChange {
    Install {
        name: String,
    },
    Remove {
        name: String,
    },
    Upgrade {
        name: String,
    },
    /// Обновить всё, что можно, ничего не удаляя.
    UpgradeAll,
    /// Обновить только пакеты с исправлениями безопасности и то, без чего они не
    /// обновятся. Есть только у APT.
    UpgradeSecurity,
    /// Довести до конца оборванную установку.
    Finish,
}

/// Пакет в плане изменения.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PlannedPackage {
    pub name: String,
    /// Версия сейчас; `None` у нового пакета.
    pub from: Option<String>,
    /// Версия после изменения; `None` у удаляемого.
    pub to: Option<String>,
    pub security: Option<bool>,
}

/// Пакет, который «Обновить всё» оставит на прежней версии.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StayingPackage {
    pub name: String,
    pub held: bool,
}

/// План изменения: что с пакетами сделает менеджер сервера.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PackagePlan {
    pub installs: Vec<PlannedPackage>,
    pub upgrades: Vec<PlannedPackage>,
    pub removals: Vec<PlannedPackage>,
    pub staying: Vec<StayingPackage>,
    /// Менеджер сначала обновит себя, и состав обновлений может измениться.
    pub approximate: bool,
    /// Не удалось узнать, какому пакету принадлежит SSH-сервер или оболочка:
    /// удаление может отрезать доступ.
    pub access_unknown: bool,
    pub download_bytes: Option<u64>,
    /// Строки менеджера, из которых собран план. С ними сервер сверяет план
    /// перед самым изменением.
    pub lines: Vec<String>,
}

/// Чем закончилось изменение пакетов.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(
    rename_all = "camelCase",
    rename_all_fields = "camelCase",
    tag = "status"
)]
pub enum PackageOutcome {
    /// Состояние пакетов такое, как обещал план.
    Done {
        /// Файлы с новой версией настроек рядом с изменёнными
        /// администратором; `None` — ответ сервера потерян.
        new_settings: Option<Vec<String>>,
    },
    /// Сделано не всё: `remaining` не установлены, не обновлены, не удалены
    /// или не настроены.
    Partly {
        remaining: Vec<String>,
        /// Последние строки ответа менеджера.
        detail: String,
        new_settings: Option<Vec<String>>,
    },
    /// Приложение перестало ждать, а менеджер на сервере ещё работает.
    Continues,
    /// Узнать, что стало с пакетами, не удалось.
    Unknown { detail: String },
}

/// Итог обновления списков репозиториев.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ListsRefresh {
    /// Загружены ли списки всех репозиториев.
    pub complete: bool,
    /// Ответ менеджера, если не всех.
    pub detail: String,
}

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

/// Почему от root ничего не прочитать: состояние входа пользователей, чужие
/// программы, открывшие порты.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum RightsGap {
    NeedsRoot,
    PasswordMissing,
    PasswordRejected,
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

/// Проект Compose, как его называет интерфейс.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase", tag = "kind")]
pub enum ComposeTarget {
    /// Запущенный: у него на сервере есть контейнеры.
    Known { name: String },
    /// Ещё не запущенный: полный путь его основного файла.
    File { path: String },
}

/// Запущенный проект Compose. Имя, папка и файлы записала программа, когда его
/// запускали.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ComposeProject {
    pub name: String,
    /// Папка проекта; `None` — метки её не называют.
    pub directory: Option<String>,
    /// Полные пути файлов по порядку слияния.
    pub files: Vec<String>,
    /// Контейнеры проекта называют разные файлы: часть создана иначе.
    pub mixed_files: bool,
    /// Службы, у которых есть контейнеры, по имени.
    pub services: Vec<ComposeService>,
}

/// Служба запущенного проекта.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ComposeService {
    pub name: String,
    /// Копии службы по номеру; есть хотя бы одна.
    pub containers: Vec<Container>,
}

/// Запущенные проекты сервера.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ComposeList {
    /// Программа Compose; `None` — её на сервере нет.
    pub program: Option<String>,
    /// Программа умеет останавливать и удалять проект без его файлов.
    pub by_name: bool,
    pub projects: Vec<ComposeProject>,
    /// Контейнеров больше предела чтения, и показаны не все.
    pub truncated: bool,
}

/// Папка с файлом Compose.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ComposeFolder {
    pub directory: String,
    /// Основной файл: по нему проект называют до запуска.
    pub path: String,
    /// Другие файлы Compose в той же папке.
    pub others: Vec<String>,
}

/// Итог поиска файлов Compose на диске.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ComposeSearch {
    pub folders: Vec<ComposeFolder>,
    /// Папки, в которых искали.
    pub roots: Vec<String>,
    /// Поиск прерван по сроку, или файлов больше предела.
    pub truncated: bool,
}

/// Служба, как она описана в файлах проекта. Значений переменных здесь нет
/// намеренно: в них бывают пароли.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ComposeDefinition {
    pub name: String,
    pub image: Option<String>,
    /// Образ собирается из папки проекта.
    pub built: bool,
    pub depends_on: Vec<String>,
    /// Имена переменных окружения.
    pub environment: Vec<String>,
    /// Сколько копий назначено; `None` — одна.
    pub replicas: Option<u32>,
}

/// Что изменит применение файлов проекта. Службы названы по имени.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ComposeChanges {
    /// Программа позволяет узнать пересоздаваемые службы заранее.
    pub predictable: bool,
    /// Службы, контейнеров которых не хватает.
    pub created: Vec<String>,
    /// Службы, контейнеры которых будут удалены и созданы заново.
    pub recreated: Vec<String>,
    /// Службы, у которых копий больше, чем назначено: лишние будут удалены.
    pub reduced: Vec<String>,
    /// Службы с контейнерами, которых в файлах нет. Применение их не трогает.
    pub unlisted: Vec<String>,
}

/// Сведения о проекте из его файлов.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ComposeProfile {
    /// Имя проекта; `None` — программа не сообщила его до запуска.
    pub name: Option<String>,
    pub services: Vec<ComposeDefinition>,
    pub changes: ComposeChanges,
}

/// Действие с проектом или с одной его службой.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ComposeAction {
    /// Применить файлы: создать недостающее и пересоздать изменившееся.
    Up,
    Start,
    Stop,
    Restart,
    /// Скачать образы, ничего не перезапуская.
    Pull,
    /// Собрать образы и применить файлы.
    Rebuild,
    /// Удалить контейнеры и сети. Тома остаются.
    Down,
    /// Задать число копий службы.
    Scale,
}

/// Просьба о действии Compose.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ComposeActionRequest {
    pub target: ComposeTarget,
    pub action: ComposeAction,
    /// Служба; `None` — весь проект.
    pub service: Option<String>,
    /// Число копий для `Scale`.
    pub replicas: Option<u32>,
    /// Службы, на пересоздание которых согласился пользователь.
    #[serde(default)]
    pub agreed: Vec<String>,
    /// Пользователю показали точный список изменений, а не предупреждение, что
    /// предсказать их нельзя.
    #[serde(default)]
    pub foretold: bool,
}

/// Чем кончилось действие, которое программа выполнила без ошибки.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(
    rename_all = "camelCase",
    rename_all_fields = "camelCase",
    tag = "kind"
)]
pub enum ComposeOutcome {
    /// Проект на месте, и вот состояние его служб.
    Present { project: Box<ComposeProject> },
    /// Контейнеров у проекта больше нет.
    Gone,
    /// Действие выполнено, но состояние после него прочитать не удалось.
    /// Повторять его нельзя, поэтому это не ошибка.
    Unknown { detail: String },
}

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

/// Можно ли верить списку исправлений безопасности.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum SecurityAnswer {
    /// Списки загружены, источник исправлений среди них есть.
    Known,
    /// Менеджер не говорит, что закрывает уязвимости (`apk`).
    Untold,
    /// Сервер ни разу не загружал списки репозиториев.
    NoLists,
    /// Источника исправлений нет в настройках APT.
    NoSource,
    /// Обновления прочитать не удалось; почему — в `detail`.
    Unread,
}

/// Исправление, которое ждёт установки.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct WaitingFix {
    pub name: String,
    pub from: String,
    pub to: String,
    /// Администратор удержал пакет: само оно не поставится.
    pub held: bool,
}

/// Исправления безопасности и основания для ответа о них.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SecurityUpdates {
    pub answer: SecurityAnswer,
    pub fixes: Vec<WaitingFix>,
    /// Сколько ещё обновлений, не относящихся к безопасности. У `apk` — все.
    pub others: usize,
    /// Секунды эпохи Unix; `None` — списков нет.
    pub lists_updated_at: Option<i64>,
    /// Когда источник исправлений менялся последний раз; `None` — неизвестно.
    pub source_changed_at: Option<i64>,
    /// Слова менеджера: предупреждения или причина сбоя.
    pub detail: String,
}

/// До какого дня выпуск поддерживают. Дни вида `ГГГГ-ММ-ДД` сообщает сам сервер;
/// `None` — он этого не знает.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ReleaseSupport {
    /// Название системы словами сервера; пусто, если его нет.
    pub release: String,
    pub ends: Option<String>,
    /// Конец продлённой поддержки, которая входит в сам дистрибутив (Debian LTS).
    pub extended_ends: Option<String>,
}

/// Что мешает обновлениям ставиться самим.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase", tag = "kind")]
pub enum AutoProblem {
    /// Нет программы `unattended-upgrade`.
    ProgramMissing,
    /// Установка обновлений выключена.
    SwitchedOff,
    /// Выключено всё расписание APT.
    PeriodicOff,
    /// Списки сами не обновляются: ставить было бы нечего.
    ListsOff,
    /// Таймер systemd не идёт или не включён.
    TimerOff { name: String },
    /// Нет ни systemd, ни работающего cron.
    CronStopped,
    /// Нет задания, которое запускало бы обновления.
    ScheduleMissing,
    /// В настройках APT нет источника исправлений.
    NoSource,
    /// Программе не разрешён ни один источник исправлений.
    SourcesExcluded,
}

/// Автоматические обновления APT.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AutoUpdates {
    /// Программа, которая их ставит, есть.
    pub installed: bool,
    /// Действующие настройки их включают.
    pub switched_on: bool,
    /// Пусто — обновления ставятся сами.
    pub problems: Vec<AutoProblem>,
    /// Когда расписание последний раз закончило без ошибок, секунды эпохи Unix.
    pub last_run_at: Option<i64>,
    /// Перезагрузит ли сервер себя сам, если обновления этого просят.
    pub reboots: bool,
    /// Время суток для этого; `None` — сразу.
    pub reboot_time: Option<String>,
    /// Выпуски источников исправлений, которые программе не разрешены.
    pub skipped_sources: Vec<String>,
    /// Имена пакетов, которые она не обновляет: выражения, как в настройках.
    pub skipped_packages: Vec<String>,
    /// Имена, кроме которых она не обновляет ничего; пусто — любые.
    pub only_packages: Vec<String>,
}

/// Чем закончилось включение или выключение автоматических обновлений.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(
    rename_all = "camelCase",
    rename_all_fields = "camelCase",
    tag = "status"
)]
pub enum AutoUpdatesOutcome {
    /// Настройки записаны, а состояние прочитано снова.
    Read {
        auto_updates: AutoUpdates,
        /// Файл, из-за которого записанное не подействовало.
        overridden_by: Option<String>,
    },
    /// Ответ потерян: записано ли, неизвестно.
    Unknown { detail: String },
}

/// Состояние защиты сервера.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SecurityState {
    /// `None` — менеджер не поддерживается или его нет.
    pub manager: Option<PackageManager>,
    /// Имя менеджера словами сервера; пусто, если его нет.
    pub manager_name: String,
    /// `None` вместе с `manager`.
    pub updates: Option<SecurityUpdates>,
    pub support: ReleaseSupport,
    /// Есть только у APT.
    pub auto_updates: Option<AutoUpdates>,
    pub reboot: RebootNeed,
    /// Часы сервера в секундах эпохи Unix: по ним считается возраст.
    pub now: Option<i64>,
}

/// Кто запустил программу со старыми файлами.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase", tag = "kind")]
pub enum OutdatedOwner {
    /// Служба systemd: её можно перезапустить.
    Service { unit: SystemdUnit },
    /// Первый процесс и то, что без него не перезапустить: поможет перезагрузка.
    System,
    /// Сеанс пользователя: поможет новый вход.
    Session,
    /// Владелец неизвестен: на сервере нет systemd или программа запущена не им.
    Other,
}

/// Программа, которая работает с файлами, заменёнными при обновлении.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct OutdatedProgram {
    pub owner: OutdatedOwner,
    pub name: String,
    pub processes: u32,
    pub files: Vec<String>,
}

/// Все такие программы.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct OutdatedPrograms {
    /// Прочитаны ли все процессы. Если нет, пустой список ничего не значит.
    pub complete: bool,
    /// Почему чужие процессы не прочитаны от root.
    pub gap: Option<MeasureGap>,
    pub programs: Vec<OutdatedProgram>,
}

/// Сохранённая команда.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SavedCommand {
    pub id: String,
    /// Сервер, у которого она есть; `None` — у всех.
    pub server_id: Option<String>,
    pub name: String,
    pub command: String,
    /// Выполнять от root.
    pub as_root: bool,
    /// Спрашивать согласия перед запуском.
    pub ask: bool,
}

/// Поля формы команды; у новой нет `id`.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SavedCommandInput {
    pub id: Option<String>,
    pub server_id: Option<String>,
    pub name: String,
    pub command: String,
    pub as_root: bool,
    pub ask: bool,
}

/// Чем закончилась сохранённая команда.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(
    tag = "status",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum CommandOutcome {
    /// Закончилась сама. Код больше 128 оболочка даёт и команде, убитой
    /// сигналом. `background` — сколько процессов она оставила работать.
    Finished { exit_code: i32, background: usize },
    /// Остановлена по просьбе пользователя; `remains` — не вся.
    Stopped { remains: bool },
    /// Связь потеряна: команда могла и закончиться, и работать дальше.
    Unknown,
}

/// Законченный запуск сохранённой команды.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CommandRun {
    pub outcome: CommandOutcome,
    /// Конец вывода команды вместе с её ошибками.
    pub output: String,
    /// Сколько байт перед ним отброшено.
    pub dropped: usize,
}

/// Порция вывода команды, которая ещё выполняется.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CommandOutput {
    pub operation_id: String,
    pub text: String,
    /// Сколько байт пропущено между прошлой порцией и этой.
    pub skipped: usize,
}

/// Куда ведёт туннель.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum TunnelKind {
    /// Порт этого компьютера ведёт к цели, видной с сервера.
    Local,
    /// Порт сервера ведёт к цели, видной с этого компьютера.
    Remote,
    /// Прокси SOCKS5 на этом компьютере: цель называет программа.
    Socks,
}

impl TunnelKind {
    /// Слово, которым вид записан в базе.
    pub fn word(self) -> &'static str {
        match self {
            Self::Local => "local",
            Self::Remote => "remote",
            Self::Socks => "socks",
        }
    }

    /// Вид по слову из базы; `None`, если слово незнакомо.
    pub fn from_word(word: &str) -> Option<Self> {
        [Self::Local, Self::Remote, Self::Socks]
            .into_iter()
            .find(|kind| kind.word() == word)
    }
}

/// Сохранённый туннель.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TunnelConfig {
    pub id: String,
    pub server_id: String,
    pub name: String,
    pub kind: TunnelKind,
    /// Где принимаются соединения: на этом компьютере, у обратного — на сервере.
    pub bind_host: String,
    pub bind_port: u16,
    /// Цель; у SOCKS5 пуста.
    pub target_host: String,
    pub target_port: u16,
}

/// Поля формы туннеля; проверяет их `tunnels::check`.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TunnelInput {
    /// `None` у нового туннеля.
    pub id: Option<String>,
    pub server_id: String,
    pub name: String,
    pub kind: TunnelKind,
    pub bind_host: String,
    pub bind_port: u32,
    pub target_host: String,
    pub target_port: u32,
}

/// Почему соединение через работающий туннель не состоялось.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum TunnelRefusalReason {
    /// Пересылку запрещает sshd.
    Forbidden,
    /// Сервер не смог подключиться к цели: порт закрыт или имя не найдено.
    Unreachable,
    /// Ответа о цели нет слишком долго.
    Silent,
    /// Цель на этом компьютере не отвечает (обратный туннель).
    Local,
}

/// Последнее несостоявшееся соединение туннеля.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TunnelRefusal {
    /// Когда, в миллисекундах от 1970 года.
    pub at: i64,
    pub target: String,
    pub reason: TunnelRefusalReason,
    /// Сообщение системы; пусто, если его нет.
    pub detail: String,
}

/// Можно ли пользоваться туннелем.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(
    tag = "status",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub(crate) enum TunnelState {
    Stopped,
    Starting,
    /// Порт слушается, вход на сервер выполнен.
    Running {
        /// С какого времени, в миллисекундах от 1970 года.
        since: i64,
        /// Сколько соединений открыто.
        connections: usize,
        /// Адреса, на которых туннель слушает на самом деле; `None` — у
        /// обратного их узнать не удалось.
        listens: Option<Vec<String>>,
        /// Сервер слушает только у себя, хотя просили шире (`GatewayPorts`).
        narrowed: bool,
        last_refusal: Option<TunnelRefusal>,
    },
    /// Связь потеряна, порт этого компьютера занят, попытки продолжаются.
    Reconnecting {
        failure: TunnelFailure,
        /// Когда следующая попытка, в миллисекундах от 1970 года.
        retry_at: i64,
    },
    /// Не запустился или остановился сам.
    Failed {
        failure: TunnelFailure,
    },
}

/// Состояние туннеля с номером изменения.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct TunnelReport {
    pub id: String,
    pub server_id: String,
    /// Растёт с каждым изменением любого туннеля: по нему опоздавшее состояние
    /// отличается от нового.
    pub revision: u64,
    pub state: TunnelState,
}

/// Как заканчиваются строки в файле, открытом в редакторе. Сам редактор
/// всегда видит LF; это значение говорит, что записать обратно.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum LineEnding {
    Lf,
    Crlf,
}

/// Файл с сервера, открытый для правки. `sha256` обозначает прочитанную
/// версию и возвращается при сохранении.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RemoteFileContent {
    pub content: String,
    pub sha256: String,
    pub line_ending: LineEnding,
}

/// Почему запись отклонена до того, как файл был затронут. Назначается по
/// коду выхода скрипта записи, а не по его тексту.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum WriteRefusal {
    /// На сервере нет программы, без которой запись небезопасна.
    MissingProgram,
    /// Новое содержимое не дошло до сервера целиком.
    UploadIncomplete,
    /// Перед записью в тот же файл не удалось сохранить его копию.
    BackupFailed,
    /// Файл нельзя записать: нет прав, особые права не сохранить, цель не
    /// обычный файл. Что именно, объясняет сообщение скрипта.
    NotWritten,
    /// Оболочка сервера не выполнила скрипт записи.
    ScriptRejected,
}

/// Что произошло с файлом, который приложение пыталось записать. Передаётся
/// данными, а не строкой ошибки, чтобы текст с сервера не мог это изобразить.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(
    tag = "status",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum RemoteWriteResult {
    Saved {
        sha256: String,
        in_place: bool,
    },
    /// Файл изменился на сервере; `current` — его нынешняя сумма или `None`,
    /// если файл удалён. Ничего не записано.
    Changed {
        current: Option<String>,
    },
    /// Ничего не записано. `message` — объяснение скрипта записи как есть.
    Refused {
        reason: WriteRefusal,
        message: String,
    },
    Restored {
        backup: String,
    },
    Damaged {
        backup: String,
    },
    Unknown {
        message: String,
    },
}

/// Результат изменения crontab пользователя.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "status", rename_all = "camelCase")]
pub enum CronWriteResult {
    /// Новый crontab установлен.
    Done,
    /// Crontab изменился на сервере за время правки. Ничего не записано.
    Changed,
    /// Задачи в том виде, в каком её видел пользователь, больше нет. Ничего
    /// не записано.
    Gone,
}

/// Открытая вкладка: сервер и раздел, на котором её оставили.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WorkspaceTab {
    pub server_id: String,
    pub section: String,
}

/// Открытые вкладки по порядку и та, что выбрана.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WorkspaceState {
    pub tabs: Vec<WorkspaceTab>,
    pub active_server_id: Option<String>,
}

/// Язык интерфейса.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Language {
    Ru,
    En,
}

/// Тема оформления; `System` повторяет тему операционной системы.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Theme {
    Light,
    Dark,
    System,
}

/// Настройки вида. `None` значит, что пользователь ничего не выбирал.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AppSettings {
    pub language: Option<Language>,
    pub theme: Option<Theme>,
    /// Масштаб окна в процентах.
    pub scale: Option<u32>,
    pub sidebar_collapsed: Option<bool>,
    /// Раскрытые группы в дереве разделов.
    pub expanded_groups: Option<Vec<String>>,
    /// Высота нижней панели, точек.
    pub dock_height: Option<u32>,
    /// Через сколько минут простоя запереть хранилище паролей; 0 — никогда,
    /// `None` — не выбирали, и действует обычный срок.
    pub vault_lock_minutes: Option<u32>,
}

/// Почему приложение не смогло открыть свои данные при запуске.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(
    tag = "kind",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum StartupError {
    /// Базу обновила более новая версия приложения.
    DatabaseTooNew { path: String },
    /// База не открывается, повреждена или не обновилась.
    DatabaseUnreadable { path: String, detail: String },
    /// Хранилище паролей не открывается.
    CredentialsUnreadable { path: String, detail: String },
    /// Не удалось создать папку с данными.
    DataFolder { path: String, detail: String },
}

/// Какую часть признаков прочитать: у каждой свой период и своя причина сбоя.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ProblemPart {
    /// Память, нагрузка, диски, службы.
    System,
    Containers,
    /// Исправления безопасности и перезагрузка.
    Updates,
}

/// Факты, по которым интерфейс решает, что с сервером не так.
#[derive(Debug, Clone, Serialize)]
#[serde(tag = "part", rename_all = "camelCase")]
pub enum ProblemSignals {
    System(SystemSignals),
    Containers(ContainerSignals),
    Updates(UpdateSignals),
}

/// Частые признаки. `None` — сервер этого не сообщил.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SystemSignals {
    pub memory: Option<MemoryStats>,
    /// Средняя нагрузка за пять минут.
    pub load: Option<f64>,
    pub cores: Option<u32>,
    pub uptime_seconds: Option<u64>,
    pub disks: Vec<FileSystem>,
    pub services: FailedServices,
}

/// Службы systemd в состоянии сбоя.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "status", rename_all = "camelCase")]
pub enum FailedServices {
    /// На сервере нет systemd.
    Absent,
    /// systemd не ответил; почему — его словами.
    Unread {
        detail: String,
    },
    Known {
        names: Vec<String>,
    },
}

/// Что не так с контейнером.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum ContainerTrouble {
    /// Работает, но собственную проверку не проходит.
    Unhealthy,
    /// Завершается, и программа запускает его снова.
    Restarting,
}

/// Контейнер, с которым что-то не так.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TroubledContainer {
    pub name: String,
    pub trouble: ContainerTrouble,
}

/// Признаки контейнеров.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "status", rename_all = "camelCase")]
pub enum ContainerSignals {
    /// На сервере нет ни Docker, ни Podman.
    Absent,
    /// Среда доступна только root, а проверка по расписанию его не использует.
    NeedsRoot,
    /// Среда не ответила; почему — её словами.
    Failed { detail: String },
    Known {
        troubled: Vec<TroubledContainer>,
        /// Проверены ли все контейнеры: очень длинный список читается не весь.
        complete: bool,
    },
}

/// Редкие признаки. Поля те же, что у [`SecurityState`]: два места не должны
/// отвечать по-разному.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UpdateSignals {
    pub manager: Option<PackageManager>,
    pub manager_name: String,
    pub updates: Option<SecurityUpdates>,
    pub reboot: RebootNeed,
    pub now: Option<i64>,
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

/// Проблема, которую пользователь скрыл, и уровень, который она тогда имела.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct HiddenProblem {
    pub server_id: String,
    pub problem: String,
    pub level: ProblemLevel,
}

/// Самый заполненный диск в сводке сервера.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SummaryDisk {
    pub mount: String,
    pub percent: f64,
}

/// Последнее известное о состоянии сервера. `None` — сервер этого не сообщил.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ServerSummary {
    /// Когда получено, в миллисекундах по часам приложения.
    pub read_at: i64,
    pub memory_percent: Option<f64>,
    pub disk: Option<SummaryDisk>,
    /// Средняя нагрузка за пять минут.
    pub load: Option<f64>,
    pub cores: Option<u32>,
    /// Сколько проблем было показано; сведения и скрытое не считаются.
    pub problems: u32,
    /// Уровень самой тяжёлой из них; `None` — проблем не было.
    pub level: Option<ProblemLevel>,
}

/// Сводка и сервер, которому она принадлежит.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SavedSummary {
    pub server_id: String,
    pub summary: ServerSummary,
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

/// Часть описи сервера: каждая читается отдельно и помнит своё время.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum InventoryPart {
    System,
    Containers,
    Services,
    Ports,
    Sites,
}

/// Контейнер в описи. Переменных окружения и меток здесь нет.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct InventoryContainer {
    pub name: String,
    pub image: String,
    pub state: ContainerState,
    /// Проект Compose, который создал контейнер.
    pub project: Option<String>,
    /// Имена сайтов из правил Traefik в его метках.
    pub sites: Vec<String>,
}

/// Служба systemd в описи.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct InventoryService {
    pub name: String,
    pub active: ActiveState,
    pub autostart: Option<Autostart>,
}

/// Открытый порт в описи. Чьё он, известно не всегда.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct InventoryPort {
    pub port: u16,
    pub protocol: SocketProtocol,
    pub address: String,
    pub program: Option<String>,
    pub unit: Option<String>,
    /// Порт держит контейнер.
    pub engine: Option<ContainerEngine>,
    /// Когда узнали программу, если это было раньше самого порта: её назвал root,
    /// а последнее чтение шло без него.
    pub program_read_at: Option<i64>,
}

/// Веб-сервер, настройки которого приложение умеет читать.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum WebServer {
    Nginx,
    Apache,
}

/// Имя сайта и чьи настройки его называют. Ведёт ли имя на этот сервер, не
/// проверяется.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct InventorySite {
    pub name: String,
    pub server: WebServer,
}

/// Содержимое части описи; в этом же виде оно лежит в базе.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(
    tag = "part",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum InventoryContent {
    System {
        distro: Option<String>,
        architecture: Option<String>,
    },
    /// `None` — на сервере нет ни Docker, ни Podman.
    Containers {
        items: Option<Vec<InventoryContainer>>,
    },
    /// `None` — на сервере нет systemd.
    Services {
        items: Option<Vec<InventoryService>>,
    },
    Ports {
        items: Vec<InventoryPort>,
    },
    Sites {
        items: Vec<InventorySite>,
        /// Какие веб-серверы нашлись.
        servers: Vec<WebServer>,
        /// Сколько подключённых файлов настроек не открылось.
        unread_files: u32,
    },
}

impl InventoryContent {
    /// Какая это часть.
    pub fn part(&self) -> InventoryPart {
        match self {
            Self::System { .. } => InventoryPart::System,
            Self::Containers { .. } => InventoryPart::Containers,
            Self::Services { .. } => InventoryPart::Services,
            Self::Ports { .. } => InventoryPart::Ports,
            Self::Sites { .. } => InventoryPart::Sites,
        }
    }
}

/// Почему часть описи не прочитана.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum InventoryGap {
    /// Без root этого не видно, а сама опись от root не читает.
    NeedsRoot,
    PasswordMissing,
    PasswordRejected,
    /// Сервер не ответил или ответил не целиком; его слова рядом.
    Failed,
}

/// Последняя неудача чтения части.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct InventoryFailure {
    /// Миллисекунды по часам приложения.
    pub at: i64,
    pub gap: InventoryGap,
    pub detail: String,
}

/// Чем закончился визит обхода к серверу. В том же виде неудача лежит в базе.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(
    tag = "outcome",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub(crate) enum VisitOutcome {
    /// Опись прочитана, хотя бы частью. Прочитанное в базе лежит отдельно.
    Read {
        #[serde(skip_deserializing)]
        records: Vec<InventoryRecord>,
    },
    /// Ключ этого или промежуточного сервера приложению незнаком или изменился:
    /// решать пользователю.
    HostKey {
        server_id: String,
        changed: bool,
    },
    /// Секреты для входа заперты.
    VaultLocked,
    /// Этот или промежуточный сервер отклонил вход в прошлый раз; новой попытки не
    /// было.
    RejectedBefore {
        server_id: String,
    },
    Failed {
        failure: ConnectionFailure,
    },
    /// Сервер был открыт, но его соединение потеряно или закрыто. Новый вход обход
    /// не начинал: он не готовился к нему и пользователя о нём не предупредил.
    Disconnected,
    /// Причина без кода, как есть.
    Broken {
        detail: String,
    },
}

/// Последний визит, который не удался.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct VisitRecord {
    pub server_id: String,
    /// Миллисекунды по часам приложения.
    pub at: i64,
    pub outcome: VisitOutcome,
}

/// Что известно о визите к серверу до обхода.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct VisitPlan {
    pub server_id: String,
    /// Сервер и его промежуточные, от него к этому компьютеру.
    pub way: Vec<String>,
    /// Пользователь к нему подключён: входить не нужно.
    pub open: bool,
    /// Вход на него или на промежуточный подписывает агент.
    pub agent: bool,
    /// Кто из них отклонил вход в прошлый раз.
    pub rejected_by: Option<String>,
}

/// Часть описи сервера: последнее известное и последняя неудача после него.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct InventoryRecord {
    pub server_id: String,
    pub part: InventoryPart,
    /// Когда прочитана, в миллисекундах по часам приложения; `None` — ни разу.
    pub read_at: Option<i64>,
    /// Прочитана от root по просьбе пользователя.
    pub as_root: bool,
    /// Уместилось и открылось всё.
    pub complete: bool,
    pub content: Option<InventoryContent>,
    pub failure: Option<InventoryFailure>,
}
