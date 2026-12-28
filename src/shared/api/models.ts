/**
 * Типы ответов бэкенда. Повторяют типы разделов в `src-tauri/src` (`models.rs` и
 * `<раздел>/models.rs`) и меняются вместе с ними в одном коммите.
 */
export type AuthMethod = "password" | "privateKey" | "agent";

/** Карточка сервера: то, что о нём знает только владелец. Пустая строка — не указано. */
export interface ServerCard {
  responsible: string;
  /** Где сервер арендован и как оплачивается. */
  hosting: string;
  backupPlace: string;
  /** День последней проверки копий, `ГГГГ-ММ-ДД`. */
  backupCheckedOn: string;
  /** О чём помнить, работая с сервером. */
  caution: string;
}

export interface ServerProfile {
  id: string;
  name: string;
  host: string;
  username: string;
  port: number;
  authMethod: AuthMethod;
  keyPath?: string;
  /** Открытый ключ для входа через агент: вид, данные и имя одной строкой. */
  agentKey?: string;
  /** Адрес агента; без него — тот же, что у команды `ssh`. */
  agentPath?: string;
  jumpHostId?: string;
  groupName?: string;
  tags: string[];
  notes: string;
  card: ServerCard;
  favorite: boolean;
  createdAt: string;
  updatedAt: string;
  lastConnectedAt?: string;
}

/** Что сделать с сохранённым секретом. Прежнего значения интерфейс не знает. */
export type SecretChange = { kind: "keep" } | { kind: "set"; value: string } | { kind: "clear" };

/** Выбор по каждому секрету сервера. */
export interface SecretChanges {
  password: SecretChange;
  keyPassphrase: SecretChange;
  sudoPassword: SecretChange;
}

/** Какие секреты сервера сохранены. */
export type SavedSecrets = Record<keyof SecretChanges, boolean>;

/** Сервер из формы. */
export interface ServerDraft extends Pick<ServerProfile, "id" | "name" | "host" | "username" | "port" | "authMethod" | "keyPath" | "agentKey" | "agentPath" | "jumpHostId" | "groupName" | "tags" | "notes" | "card" | "favorite"> {
  /** Идентификатор нового сервера выбирает интерфейс: повтор не создаёт второго. */
  isNew: boolean;
  secrets: SecretChanges;
  /** Сервер, с которого снимают копию: оставленные секреты берутся у него. */
  secretsFrom?: string;
}

/** Сохранённый сервер и серверы, соединения которых закрыты. */
export interface ServerSaveResult {
  server: ServerProfile;
  invalidatedServerIds: string[];
}

/** Итог удаления сервера. */
export interface ServerDeleteResult {
  invalidatedServerIds: string[];
  /** `false` — секреты ещё в зашифрованном файле: их сотрёт следующее отпирание. */
  secretsErased: boolean;
}

/** Почему сервер не сохранён или не удалён. */
export type ServerReason = "empty" | "badPort" | "badHost" | "notesTooLong" | "tooLong" | "badDate" | "futureDate" | "jumpCycle" | "jumpGone" | "jumpRefused" | "gone" | "notWritten";

/** Поле формы сервера, к которому относится отказ. */
export type ServerField = "name" | "host" | "port" | "username" | "keyPath" | "agentKey" | "jumpHost" | "notes" | keyof ServerCard;

/** Ошибка бэкенда «сервер не сохранён» (`AppError::ServerFailed`). */
export interface ServerFailure {
  kind: "serverFailed";
  reason: ServerReason;
  field: ServerField | null;
  /** Слова базы без изменений; пусто, если их нет. */
  detail: string;
}

/** Сервер из файла со списком. Всё написано не здесь: показывать только текстом. */
export interface ListServer {
  name: string;
  host: string;
  /** Как в файле, хоть бы такого порта и не было. */
  port: number;
  username: string;
}

/** Сервер из файла, который на этом компьютере уже есть. */
export interface KnownListServer extends ListServer {
  /** Как он называется здесь. */
  nameHere: string;
  /** В файле он описан иначе; загрузка его всё равно не меняет. */
  differs: boolean;
}

/** Сервер из файла, который загрузить нельзя. */
export interface RefusedListServer extends ListServer {
  reason: ServerReason;
  field: ServerField | null;
}

/** Что в файле со списком серверов и что с этим сделает загрузка. */
export interface ServerListPreview {
  /** Отпечаток файла: загрузка сверит, что он всё тот же. */
  fingerprint: string;
  /** День выгрузки, `ГГГГ-ММ-ДД`. */
  exportedOn: string;
  added: ListServer[];
  known: KnownListServer[];
  refused: RefusedListServer[];
}

/** Почему список серверов не выгружен в файл или не загружен из него. */
export type ServerListReason = "tooShort" | "notList" | "tooNew" | "tooLarge" | "damaged" | "notOpened" | "changed" | "notRead" | "notWritten";

/** Ошибка бэкенда о файле со списком серверов (`AppError::ServerListFailed`). */
export interface ServerListFailure {
  kind: "serverListFailed";
  reason: ServerListReason;
  /** Слова системы без изменений; пусто, если их нет. */
  detail: string;
}

/** Почему хранилище паролей не открыто или не изменено. */
export type CredentialReason = "tooShort" | "notConfigured" | "unsupported" | "notRead" | "notWritten" | "notDeleted";

/** Ошибка бэкенда о хранилище паролей (`AppError::CredentialFailed`). */
export interface CredentialFailure {
  kind: "credentialFailed";
  reason: CredentialReason;
  /** Слова системы без изменений; пусто, если их нет. */
  detail: string;
}

/** Закрытый ключ из `~/.ssh`, с которым можно подключиться. */
export interface SshKey {
  path: string;
  name: string;
  /** Тип ключа так, как его называет OpenSSH; `null`, если файл его не говорит. */
  algorithm: string | null;
  /** Ключ открывается фразой. */
  encrypted: boolean;
}

/**
 * Что за файл указан закрытым ключом: `putty` приложение не читает, `hardware` —
 * ключ в аппаратном брелоке, `forbidden` — файл есть, но прочитать его не дают.
 */
export type KeyFileState = "ready" | "encrypted" | "publicKey" | "putty" | "hardware" | "notAKey" | "missing" | "forbidden";

/** Ответ о файле ключа. Содержимого в нём нет. */
export interface KeyFileCheck {
  state: KeyFileState;
  algorithm: string | null;
}

/** Годится ли ключ агента для входа: сертификатом и незнакомым видом приложение войти не умеет. */
export type AgentKeyUse = "usable" | "certificate" | "unsupported";

/** Ключ агента для выбора в форме. */
export interface AgentKeyChoice {
  /** Открытый ключ строкой: она и сохраняется в сервере. */
  publicKey: string;
  name: string;
  algorithm: string;
  fingerprint: string;
  usage: AgentKeyUse;
}

/** Ключи агента или причина, по которой их не видно. */
export interface AgentKeys {
  state: "listed" | "noAddress" | "unavailable" | "silent";
  /** К кому обращались; `null`, если адреса нет. */
  address: string | null;
  /** Слова системы; пусто, если их нет. */
  detail: string;
  keys: AgentKeyChoice[];
  /** Ключ, о котором спросила форма: у агента его может и не быть. */
  known: AgentKeyChoice | null;
}

/** Каким агентом и ключом входит запись `~/.ssh/config`. */
export interface SshConfigAgent {
  /** Адрес из `IdentityAgent`; `null` — системный агент. */
  path: string | null;
  /** Открытый ключ из `IdentityFile`; без него ключ выбирает пользователь. */
  key: string | null;
}

/** Промежуточный сервер из `ProxyJump`. */
export interface SshConfigJump {
  /** Как он записан в файле. */
  name: string;
  host: string;
  username: string | null;
  port: number;
  /** Промежуточных серверов несколько, этот из них последний. */
  several: boolean;
}

/** Имя из `~/.ssh/config` с настройками, с которыми к нему подключился бы `ssh`. */
export interface SshConfigEntry {
  alias: string;
  host: string;
  username: string | null;
  port: number;
  keyPath: string | null;
  /** Вход через агент, если запись ведёт к нему. */
  agent: SshConfigAgent | null;
  jump: SshConfigJump | null;
  /** В файле есть то, что приложение не вычисляет: настройки могут отличаться. */
  partial: boolean;
}

/** Что для формы сервера нашлось в `~/.ssh`. */
export interface SshSources {
  keys: SshKey[];
  entries: SshConfigEntry[];
}

/** Состояние хранилища паролей. */
export interface CredentialStatus {
  /** Файл хранилища есть; до первого секрета его не бывает. */
  configured: boolean;
  unlocked: boolean;
}

/**
 * Что есть на сервере из того, от чего зависят разделы. Приходит при
 * подключении; `null` значит, что сервер этого не назвал или этого на нём нет.
 */
export interface ServerCapabilities {
  distro: string | null;
  packageManager: string | null;
  systemd: boolean;
  docker: boolean;
  podman: boolean;
  sudo: boolean;
  journalctl: boolean;
  logread: boolean;
  cron: boolean;
  architecture: string | null;
  root: boolean;
}

/** Шаг, на котором подключение прервалось. Назначает бэкенд по месту сбоя, а не по тексту. */
export type ConnectionStep = "resolve" | "refused" | "timeout" | "unreachable" | "handshake" | "penalized" | "authentication" | "privateKey" | "noSecret" | "agentUnavailable" | "agentKeyMissing" | "agentRefused" | "agentSilent";

/** Способ входа, который назвал сервер. `keyboardInteractive` — вопросы сервера, на них приложение отвечает паролем. */
export type LoginKind = "password" | "keyboardInteractive" | "publicKey";

/** Чем входили, когда сервер отклонил вход. Пароля и фразы ключа здесь нет. */
export interface LoginAttempt {
  /** Сервер, который отклонил вход: конечный или промежуточный. */
  serverId: string;
  username: string;
  method: AuthMethod;
  /** Путь к файлу ключа или отпечаток и имя ключа у агента; `null` у входа по паролю. */
  key: string | null;
  /** Что сервер принимает; `null` — он не сказал. */
  offers: LoginKind[] | null;
  /** Сервер задал вопрос, на который приложение не отвечает: вероятно, просит второй фактор. */
  secondFactor: boolean;
}

/** Ошибка бэкенда «подключиться не удалось» (`AppError::ConnectionFailed`). */
export interface ConnectionFailure {
  kind: "connectionFailed";
  step: ConnectionStep;
  /** Сервер, на котором подключение прервалось: конечный или промежуточный. */
  serverId: string;
  /** Имя этого сервера. */
  server: string;
  host: string;
  port: number;
  /** Сообщение системы или сервера без изменений; пусто, если его нет. */
  detail: string;
  /** Конечный сервер, если подключение прервалось на промежуточном. */
  target: string | null;
  /** Причина одной английской строкой: для старых экранов и журналов. */
  message: string;
  /** Чем входили; есть только у отклонённого входа. */
  login: LoginAttempt | null;
}

/** Ответ на подключение: соединение открыто, и известно, что есть на сервере. */
export interface ServerConnection {
  serverId: string;
  connectedAt: string;
  capabilities: ServerCapabilities;
}

export interface MemoryStats {
  usedBytes: number;
  freeBytes: number;
  totalBytes: number;
  percent: number;
}

export interface SwapStats {
  usedBytes: number;
  totalBytes: number;
  percent: number;
}

/** Где лежат данные файловой системы; `network` — на другом сервере, `memory` — в оперативной памяти. */
export type FileSystemKind = "disk" | "network" | "memory";

/** Место на файловой системе. */
export interface SpaceUsage {
  totalBytes: number;
  usedBytes: number;
  /** Доступно обычному пользователю. */
  availableBytes: number;
  /** Оставлено для root и служебных данных. */
  reservedBytes: number;
  /** Доля занятого, как в `df`: без оставленного для root. */
  percent: number;
}

/** Сколько файлов файловая система ещё может создать. */
export interface InodeUsage {
  total: number;
  used: number;
  percent: number;
}

/** Файловая система сервера: одна запись, сколько бы раз она ни была подключена. */
export interface FileSystem {
  /** Главное место подключения. */
  mount: string;
  /** Остальные папки, где она подключена. */
  otherMounts: string[];
  /** Устройство или папка на другом сервере. */
  source: string;
  /** Вид, как его называет ядро: `ext4`, `btrfs`, `nfs4`. */
  fileSystem: string;
  kind: FileSystemKind;
  /** `null` — сервер размера не сообщил. */
  space: SpaceUsage | null;
  /** `null` — файловая система inode не считает. */
  inodes: InodeUsage | null;
  /** Не ответила в срок. */
  silent: boolean;
}

/**
 * Сетевой интерфейс в обзоре. Имени нет, когда сервер назвал только адреса.
 */
export interface OverviewInterface {
  name: string | null;
  addresses: string[];
}

/**
 * Счётчики времени процессора с начала работы сервера. Разница между двумя
 * чтениями даёт загрузку за этот промежуток.
 */
export interface CpuTicks {
  /** Время не в простое. */
  busy: number;
  total: number;
}

/** Процессор в обзоре; `null` — сервер этого не сообщил. */
export interface CpuOverview {
  ticks: CpuTicks | null;
  /** Загрузка за четверть секунды внутри одного чтения, в процентах. */
  percent: number | null;
  cores: number | null;
  model: string | null;
}

/**
 * Обзор сервера одним ответом. Чего сервер не сообщил, того в ответе нет:
 * `null` или пустой список, а не ноль и не слово-заглушка.
 */
export interface ServerOverview {
  serverId: string;
  /** Когда приложение получило ответ, по своим часам (RFC 3339). */
  collectedAt: string;
  hostname: string | null;
  os: string | null;
  kernel: string | null;
  architecture: string | null;
  cpu: CpuOverview;
  /** `null` — память прочитать не удалось. */
  memory: MemoryStats | null;
  /** `null` — сведений нет; нулевой объём — подкачка не настроена. */
  swap: SwapStats | null;
  disks: FileSystem[];
  uptimeSeconds: number | null;
  /** Средняя нагрузка за 1, 5 и 15 минут. */
  loadAverages: [number, number, number] | null;
  interfaces: OverviewInterface[];
}

/** Что занимает место; `other` — ни файл, ни папка, или сервер вида не сообщил. */
export type DiskEntryKind = "folder" | "file" | "other";

/** Папка или файл и занятое ими место. */
export interface DiskEntry {
  path: string;
  /** Занятое место; у папки — вместе с содержимым. */
  bytes: number;
  kind: DiskEntryKind;
  /** Секунды эпохи Unix; `null`, если запись исчезла после обхода. */
  modifiedAt: number | null;
  /** Длина файла: у разреженного она больше занятого места. */
  lengthBytes: number | null;
}

/** Запись, в имени которой есть перевод строки. */
export interface UnnamedEntry {
  /** Папка, где она лежит. */
  folder: string;
  /** Путь до перевода строки; он не настоящий. */
  beginning: string;
  bytes: number;
}

/** Процесс, который держит удалённый файл. */
export interface HeldProcess {
  pid: number;
  name: string | null;
}

/** Удалённый файл, место которого ещё занято. */
export interface HeldFile {
  /** Путь до удаления. */
  path: string;
  bytes: number;
  /** Где подключён его диск, главное место первым; пусто, если соединению его не видно. */
  mounts: string[];
  /** Не больше двадцати. */
  processes: HeldProcess[];
  /** Сколько процессов держат его всего. */
  holders: number;
}

/** Почему измерение шло с правами пользователя, а не root. */
export interface MeasureGap {
  reason: "needsRoot" | "passwordMissing" | "passwordRejected";
  detail: string;
}

/** Чем занята папка: самое большое в ней и чего измерить не удалось. */
export interface DiskMeasurement {
  folder: string;
  /** Папки и файлы от больших к меньшим; мелких здесь нет. */
  entries: DiskEntry[];
  unnamed: UnnamedEntry[];
  /** Сколько файлов и папок обойдено. */
  walked: number;
  /** Сколько папок не прочитано. */
  unread: number;
  /** Обход прерван по сроку: чего в нём нет, то не измерено. */
  cut: boolean;
  /** Записей было больше, чем показано. */
  capped: boolean;
  /** Измерена вся файловая система, и найденное можно сверить с занятым. */
  whole: boolean;
  /** Вид файловой системы, если папка — место подключения. */
  fileSystem: string | null;
  /** Занято на файловой системе после обхода. */
  usedBytes: number | null;
  /** Удалённые файлы, которые держат процессы, со всех дисков сервера. */
  held: HeldFile[];
  /** `null` — обход шёл от root. */
  gap: MeasureGap | null;
}

/** Ответ на измерение; `noFolder` — папки нет, или войти в неё нельзя. */
export type MeasureOutcome = { status: "measured"; measurement: DiskMeasurement } | { status: "noFolder" };

/** Образы, контейнеры, тома или кэш сборки словами программы контейнеров. */
export interface ContainerUsageKind {
  /** Название вида, как его пишет программа: `Images`, `Local Volumes`. */
  name: string;
  count: number | null;
  /** Сколько из них используется. */
  active: number | null;
  /** Округлённый размер, например `1.2GB`. */
  size: string;
  reclaimable: string;
}

/** Место, занятое контейнерами. */
export interface ContainerDiskUsage {
  /** `docker` или `podman`. */
  program: string;
  kinds: ContainerUsageKind[];
}

/**
 * Состояние процесса; `waiting` — ждёт диска или сети и до конца ожидания не
 * замечает даже KILL, `headless` — завершился только главный поток.
 */
export type ProcessState = "running" | "sleeping" | "waiting" | "stopped" | "zombie" | "headless" | "idle" | "other";

/** Процесс сервера. Узнаётся по паре «номер, время запуска». */
export interface ProcessInfo {
  pid: number;
  /** Время запуска в тиках от включения сервера. */
  startedTicks: number;
  parent: number;
  name: string;
  /** Начало командной строки; `null`, если её нет или ей нельзя верить. */
  command: string | null;
  userId: number;
  /** Имя пользователя; `null`, если сервер его не знает. */
  user: string | null;
  state: ProcessState;
  /** Поток ядра. */
  kernel: boolean;
  threads: number;
  /** Сколько тиков процессора процесс занял с запуска. */
  cpuTicks: number;
  /** То же полсекунды назад, если счётчики читались дважды. */
  earlierCpuTicks: number | null;
  /** Занятая память вместе с общей; у потоков ядра её нет. */
  memoryBytes: number | null;
  /** Через процесс идёт это подключение. */
  guardsAccess: boolean;
}

/** Процессы сервера и то, без чего их счётчики ничего не значат. */
export interface ProcessList {
  processes: ProcessInfo[];
  /** Время работы сервера в секундах, когда прочитаны счётчики. */
  uptimeSeconds: number;
  /** То же для `earlierCpuTicks`. */
  earlierUptimeSeconds: number | null;
  ticksPerSecond: number;
  cores: number | null;
  memoryTotalBytes: number | null;
  /** Сервер показывает пользователю только его собственные процессы. */
  ownOnly: boolean;
}

/** Сведения о процессе, которых нет в списке; `null` — нет или не видно. */
export interface ProcessDetails {
  /** Полная командная строка. */
  command: string | null;
  folder: string | null;
  program: string | null;
  unit: SystemdUnit | null;
  container: { engine: "docker" | "podman"; id: string } | null;
}

/** Чем закончилось завершение: `running` — через три секунды процесс ещё работает. */
export type SignalOutcome = "ended" | "running" | "zombie";

/** Почему сигнал не отправлен. */
export type ProcessReason = "gone" | "zombie" | "init" | "kernel" | "cutsAccess" | "needsRoot" | "passwordMissing" | "passwordRejected" | "failed";

/** Отказ в действии с процессом. */
export interface ProcessFailure {
  kind: "processFailed";
  reason: ProcessReason;
  /** Сообщение сервера как есть; пусто, если его нет. */
  detail: string;
}

/** Загружен ли юнит службы и почему нет. */
export type LoadState = "loaded" | "notFound" | "masked" | "error" | "other";

/** Что служба делает сейчас. */
export type ActiveState = "active" | "inactive" | "failed" | "activating" | "deactivating" | "reloading" | "other";

/**
 * Запускается ли служба при загрузке сервера. `unmanaged` — включить и
 * выключить нельзя, `runtime` — включён до перезагрузки, `other` — слово,
 * которого приложение не знает: оно лежит в `autostartRaw`.
 */
export type Autostart = "enabled" | "disabled" | "unmanaged" | "masked" | "runtime" | "other";

/** Служба systemd в списке. Чего сервер не сообщил, то `null`. */
export interface ServiceUnit {
  name: string;
  description: string | null;
  load: LoadState;
  active: ActiveState;
  /** Подсостояние словом systemd (`running`, `exited`, `dead`…). */
  sub: string;
  autostart: Autostart | null;
  autostartRaw: string | null;
  /** Через эту службу приложение подключено к серверу. */
  guardsAccess: boolean;
}

/** Все службы сервера: упавшие первыми. */
export interface ServiceList {
  units: ServiceUnit[];
  /** Служб больше предела чтения: показаны не все. */
  truncated: boolean;
}

/** Сведения об одной службе. Чего сервер не сообщил, то `null`. */
export interface ServiceProfile {
  unit: ServiceUnit;
  /** С какого времени служба в нынешнем состоянии, секунды с начала эпохи. */
  since: number | null;
  mainPid: number | null;
  memoryBytes: number | null;
  tasks: number | null;
  command: string | null;
  unitFile: string | null;
  /** Итог последнего запуска словом systemd (`success`, `exit-code`…). */
  result: string | null;
  exitStatus: number | null;
  /** Умеет ли служба перечитывать настройки без перезапуска. */
  canReload: boolean;
  /** Последние строки журнала; `null`, если на сервере нет `journalctl`. */
  journal: string[] | null;
  /** В `journal` только записи пользователя соединения: остальные ему не видны. */
  journalPartial: boolean;
}

/** Действие со службой. */
export type ServiceAction = "start" | "stop" | "restart" | "reload" | "enable" | "disable";

/** Почему действие со службой не выполнено или сведения не прочитаны. */
export type ServiceReason = "notFound" | "masked" | "failed" | "accessUnit" | "configInvalid" | "invalidName" | "noSystemd";

/** Отказ в действии со службой: ошибка бэкенда с `kind: "serviceFailed"`. */
export interface ServiceFailure {
  reason: ServiceReason;
  unit: string;
  /** Сообщение systemd как есть; пусто, если его нет. */
  detail: string;
  /** Состояние службы после неудавшегося действия, если его прочитали. */
  profile: ServiceProfile | null;
}

/** Вид записи папки по её собственным свойствам: ссылка остаётся ссылкой. */
export type EntryKind = "file" | "directory" | "symlink" | "other";

/** Куда ведёт символическая ссылка и что лежит на том конце. */
export interface LinkTarget {
  /** Текст ссылки как он записан на сервере. */
  target: string;
  end: "directory" | "file" | "broken";
}

/** Запись папки сервера. Чего сервер не сообщил, того в записи нет. */
export interface FolderEntry {
  name: string;
  path: string;
  kind: EntryKind;
  sizeBytes: number | null;
  /** Время изменения, секунды Unix. */
  modifiedAt: number | null;
  /** Права: младшие двенадцать бит режима. */
  mode: number | null;
  uid: number | null;
  gid: number | null;
  /** Имя владельца; `null`, если сервер такого номера не знает. */
  owner: string | null;
  group: string | null;
  hidden: boolean;
  /** Есть только у ссылок. */
  link: LinkTarget | null;
}

/** Столбец, по которому упорядочен список папки. */
export type FolderSort = "name" | "size" | "modified";

/** Какую страницу папки показать. */
export interface FolderRequest {
  path: string;
  showHidden: boolean;
  sort: FolderSort;
  descending: boolean;
  /** Часть имени без учёта регистра; пустая строка — все записи. */
  filter: string;
  offset: number;
  limit: number;
}

/** Страница папки и счёт по всей папке. */
export interface FolderPage {
  items: FolderEntry[];
  hasMore: boolean;
  /** Сколько записей подходит под показ скрытых и поиск. */
  total: number;
  /** Сколько скрытых записей в папке, показаны они или нет. */
  hiddenCount: number;
  /** Папка больше предела чтения: показана не вся. */
  truncated: boolean;
  /** Сколько записей пропущено: их имена не в UTF-8 или система этого компьютера их не принимает. */
  unnamed: number;
}

/** Почему действие с файлом не выполнено; причину назначает приложение. */
export type FileReason =
  | "notFound"
  | "permissionDenied"
  | "notDirectory"
  | "exists"
  | "invalidName"
  | "invalidMode"
  | "invalidOwner"
  | "protectedPath"
  | "tooLarge"
  | "binary"
  | "notUtf8"
  | "unsupportedName"
  | "mixedLineEndings"
  | "cancelled"
  | "other";

/** Отказ в действии с файлом сервера. */
export interface FileFailure {
  reason: FileReason;
  path: string;
  /** Сообщение сервера как есть; пусто, если его нет. */
  detail: string;
}

/** Чем кончилось действие над несколькими путями. */
export interface BatchOutcome {
  /** Над сколькими путями действие выполнено целиком. */
  done: number;
  total: number;
  /** Пути, к которым действие неприменимо: права ссылки не меняются. */
  skipped: string[];
  /** На чём действие остановилось; `null`, если дошло до конца. */
  stopped: FileFailure | null;
}

/** Ход передачи файлов: сколько передано и сколько всего. */
export interface TransferProgress {
  /** Идентификатор операции, к которой относится сообщение. */
  transferId: string;
  completedBytes: number;
  totalBytes: number;
  completedFiles: number;
  totalFiles: number;
}

/** Состояние контейнера. `other` — слово, которого приложение не знает; оно лежит в `stateRaw`. */
export type ContainerState = "running" | "restarting" | "paused" | "exited" | "created" | "removing" | "dead" | "other";

/** Итог проверки здоровья. */
export type ContainerHealth = "healthy" | "unhealthy" | "starting";

/** Контейнер в списке. Чего программа не сообщила, то `null`. Время — секунды Unix. */
export interface Container {
  /** Полный идентификатор. */
  id: string;
  name: string;
  image: string;
  state: ContainerState;
  stateRaw: string | null;
  health: ContainerHealth | null;
  startedAt: number | null;
  finishedAt: number | null;
  /** Сколько секунд работает, по часам сервера; у неработающего этого нет. */
  runningSeconds: number | null;
  /** Код последнего завершения; у работающего его нет. */
  exitCode: number | null;
  /** Завершился с ошибкой, и системе при этом не хватило отведённой ему памяти. */
  outOfMemory: boolean;
  /** Порты в записи программы: `0.0.0.0:8080->80/tcp`. */
  ports: string[];
  restartPolicy: string | null;
  /** Создан с `--rm`: остановка удалит его вместе с безымянными томами. */
  autoRemove: boolean;
  /** Проект Compose, который создал контейнер. */
  project: string | null;
}

/**
 * Чем кончилось действие, которое программа выполнила без ошибки. `unknown` —
 * выполнено, но состояние после него прочитать не удалось.
 */
export type ContainerOutcome =
  | { kind: "present"; container: Container }
  | { kind: "gone" }
  | { kind: "unknown"; detail: string };

/** Нагрузка одного работающего контейнера. */
export interface ContainerLoad {
  /** Идентификатор, обычно сокращённый: начало полного. */
  id: string;
  cpuPercent: number | null;
  memoryPercent: number | null;
  memoryUsageBytes: number | null;
  memoryLimitBytes: number | null;
}

/** Весь список ресурсов одного вида. */
export interface ResourceList<T> {
  /** Программа, которая ответила: `docker` или `podman`. */
  runtime: string;
  items: T[];
  /** Записей больше предела чтения, и показаны не все. */
  truncated: boolean;
}

/** Метка образа. Образ с двумя метками занимает две записи. */
export interface ContainerImage {
  id: string;
  /** Имя без метки; `null` у безымянного образа. */
  repository: string | null;
  tag: string | null;
  sizeBytes: number | null;
  createdAt: number | null;
}

/** Том. */
export interface ContainerVolume {
  name: string;
  driver: string | null;
  /** Папка тома на сервере. */
  mountpoint: string | null;
  /** Пользуется ли томом хоть один контейнер, в том числе остановленный; `null` — программа не сообщила. */
  inUse: boolean | null;
}

/** Сеть. */
export interface ContainerNetwork {
  id: string;
  name: string;
  driver: string | null;
  scope: string | null;
  /** Встроенная сеть: удалить её нельзя. */
  builtin: boolean;
}

/** Подключённая к контейнеру папка или том. */
export interface ContainerMount {
  source: string;
  destination: string;
  readOnly: boolean;
}

/** Сведения о контейнере. Значений переменных окружения бэкенд не отдаёт. */
export interface ContainerProfile {
  container: Container;
  command: string | null;
  mounts: ContainerMount[];
  networks: string[];
  /** Имена переменных окружения. */
  environment: string[];
  memoryLimitBytes: number | null;
  cpuLimit: string | null;
  /** Последние строки журнала; `null` — программа журнал не отдала. */
  journal: string[] | null;
  journalError: string | null;
}

/** Действие с контейнером. */
export type ContainerAction = "start" | "stop" | "restart" | "pause" | "unpause" | "remove";

/** Вид ресурса, у которого есть имя. */
export type ResourceKind = "container" | "image" | "volume" | "network";

/** Когда контейнер запускается снова сам. */
export type RestartPolicy = "no" | "always" | "unlessStopped" | "onFailure";

/** Новый контейнер. Пустая строка значит «не задано». */
export interface ContainerDraft {
  image: string;
  name: string;
  /** Аргументы образа одной строкой, с кавычками как в оболочке. */
  command: string;
  ports: string[];
  environment: string[];
  volumes: string[];
  network: string;
  restartPolicy: RestartPolicy;
  removeOnExit: boolean;
  memory: string;
  cpus: string;
}

/** Почему действие с контейнером, образом, томом или сетью не выполнено. */
export type ContainerReason = "notFound" | "inUse" | "nameTaken" | "invalidInput" | "unavailable" | "notRunning" | "noShell" | "sudoPassword" | "failed";

/** Отказ в действии с ресурсом. */
export interface ContainerFailure {
  kind: "containerFailed";
  reason: ContainerReason;
  /** Имя ресурса или недопустимое значение. */
  target: string;
  /** Сообщение Docker или Podman как есть; пусто, если его нет. */
  detail: string;
  /** Состояние контейнера после неудачи; у создания — созданный, но не запущенный. */
  container: Container | null;
}

/** Проект Compose, каким его называет интерфейс. */
export type ComposeTarget =
  /** Запущенный: у него на сервере есть контейнеры. */
  | { kind: "known"; name: string }
  /** Ещё не запущенный: полный путь его основного файла. */
  | { kind: "file"; path: string };

/** Служба запущенного проекта. */
export interface ComposeService {
  name: string;
  /** Копии службы по номеру; есть хотя бы одна. */
  containers: Container[];
}

/** Запущенный проект Compose: таким его записала программа, когда его запускали. */
export interface ComposeProject {
  name: string;
  /** Папка проекта; `null` — метки контейнеров её не называют. */
  directory: string | null;
  /** Полные пути файлов по порядку слияния. */
  files: string[];
  /** Контейнеры проекта называют разные файлы: часть создана иначе. */
  mixedFiles: boolean;
  services: ComposeService[];
}

/** Запущенные проекты сервера. */
export interface ComposeList {
  /** Программа Compose; `null` — её на сервере нет. */
  program: string | null;
  /** Программа умеет останавливать и удалять проект без его файлов. */
  byName: boolean;
  projects: ComposeProject[];
  /** Контейнеров больше предела чтения, и показаны не все. */
  truncated: boolean;
}

/** Папка с файлом Compose. */
export interface ComposeFolder {
  directory: string;
  /** Основной файл: по нему проект называют до запуска. */
  path: string;
  /** Другие файлы Compose в той же папке. */
  others: string[];
}

/** Итог поиска файлов Compose на диске сервера. */
export interface ComposeSearch {
  folders: ComposeFolder[];
  /** Папки, в которых искали. */
  roots: string[];
  /** Поиск прерван по сроку, или файлов больше предела. */
  truncated: boolean;
}

/** Служба, как она описана в файлах проекта. Значений переменных сервер не присылает. */
export interface ComposeDefinition {
  name: string;
  image: string | null;
  /** Образ собирается из папки проекта. */
  built: boolean;
  dependsOn: string[];
  /** Имена переменных окружения. */
  environment: string[];
  /** Сколько копий назначено; `null` — одна. */
  replicas: number | null;
}

/** Что изменит применение файлов проекта. Службы названы по имени. */
export interface ComposeChanges {
  /** Программа позволяет узнать пересоздаваемые службы заранее. */
  predictable: boolean;
  created: string[];
  recreated: string[];
  /** Службы, у которых копий больше, чем назначено: лишние будут удалены. */
  reduced: string[];
  /** Службы с контейнерами, которых в файлах нет: применение их не трогает. */
  unlisted: string[];
}

/** Сведения о проекте из его файлов. */
export interface ComposeProfile {
  /** Имя проекта; `null` — программа не сообщила его до запуска. */
  name: string | null;
  services: ComposeDefinition[];
  changes: ComposeChanges;
}

/** Действие с проектом или с одной его службой. */
export type ComposeAction = "up" | "start" | "stop" | "restart" | "pull" | "rebuild" | "down" | "scale";

/** Просьба о действии Compose. */
export interface ComposeActionRequest {
  target: ComposeTarget;
  action: ComposeAction;
  /** Служба; без неё — весь проект. */
  service?: string;
  /** Число копий для `scale`. */
  replicas?: number;
  /** Службы, на пересоздание которых согласился пользователь. */
  agreed: string[];
  /** Пользователю показали точный список изменений, а не предупреждение, что предсказать их нельзя. */
  foretold: boolean;
}

/** Чем кончилось действие, которое программа выполнила без ошибки. */
export type ComposeOutcome =
  | { kind: "present"; project: ComposeProject }
  /** Контейнеров у проекта больше нет. */
  | { kind: "gone" }
  /** Действие выполнено, но состояние после него прочитать не удалось. */
  | { kind: "unknown"; detail: string };

/** Почему действие с проектом Compose не выполнено или сведения не прочитаны. */
export type ComposeReason = "notFound" | "noFile" | "invalidFile" | "occupied" | "changed" | "invalidInput" | "unavailable" | "noCompose" | "failed";

/** Отказ в действии с проектом Compose. */
export interface ComposeFailure {
  kind: "composeFailed";
  reason: ComposeReason;
  /** Имя проекта, службы, путь файла или недопустимое значение. */
  target: string;
  /** Сообщение программы как есть; пусто, если его нет. */
  detail: string;
  /** Что изменит применение файлов; есть только у `changed`. */
  changes: ComposeChanges | null;
  /** Состояние проекта после неудачи. */
  project: ComposeProject | null;
}

/** Протокол открытого порта или соединения. */
export type SocketProtocol = "tcp" | "udp";

/** На каких адресах ждёт порт: только сам сервер, один адрес или все. Пускает ли файрвол, отсюда не видно. */
export type ListenScope = "loopback" | "address" | "all";

/** Состояние соединения TCP. */
export type SocketState = "established" | "synSent" | "synReceived" | "finWait1" | "finWait2" | "timeWait" | "closeWait" | "lastAck" | "closing" | "closed";

/** Соединения с одним удалённым адресом, сложенные вместе. */
export interface SocketPeer {
  protocol: SocketProtocol;
  address: string;
  /** Удалённый порт; у клиентов открытого порта он случайный и не назван. */
  port: number | null;
  count: number;
  states: { state: SocketState; count: number }[];
}

/** Полный счёт соединений, даже если адреса перечислены не все. */
export interface SocketCount {
  active: number;
  opening: number;
  closing: number;
  /** Число разных удалённых адресов. */
  addresses: number;
}

/** Контейнер, которому принадлежит порт. */
export interface SocketContainer {
  engine: "docker" | "podman";
  /** Начало идентификатора; известно, если контейнер живёт в сети сервера. */
  id: string | null;
  /**
   * Адрес и порт контейнера; известны, если порт опубликовал Docker. По адресу
   * различаются контейнеры на одном порту разных адресов сервера.
   */
  address: string | null;
  port: number | null;
}

/** Служба или сокет systemd, которым принадлежит порт. */
export interface SystemdUnit {
  name: string;
  /** Служба пользователя, а не системы: в «Службах» её нет. */
  user: boolean;
}

/** Открытый порт на одном адресе. */
export interface Listener {
  protocol: SocketProtocol;
  address: string;
  port: number;
  scope: ListenScope;
  /** Принимает ли порт на `::` и IPv4; `null` — узнать не удалось. */
  alsoIpv4: boolean | null;
  /** Номер сокета в ядре: пока порт открыт, он не меняется. */
  socket: string;
  owner: { id: number; name: string | null };
  unit: SystemdUnit | null;
  container: SocketContainer | null;
  total: SocketCount;
  /** Самые частые адреса; все посчитаны в `total`. */
  peers: SocketPeer[];
}

/** Программа, которая держит открытый порт. */
export interface SocketProgram {
  socket: string;
  name: string;
  /** Процессы программы: один и тот же может держать несколько сокетов порта. */
  pids: number[];
  unit: SystemdUnit | null;
  container: SocketContainer | null;
}

/** Открытые порты и соединения сервера. */
export interface SocketList {
  listeners: Listener[];
  /** Куда подключается сам сервер; самые частые первыми. */
  outgoing: SocketPeer[];
  outgoingTotal: SocketCount;
  /** Программы, которые видит пользователь соединения. */
  programs: SocketProgram[];
  /** Читал root: других программ уже не узнать. */
  allPrograms: boolean;
  /** Порт, через который подключено приложение. */
  sshPort: number | null;
}

/** Программы открытых портов, прочитанные от root. */
export type SocketOwners =
  | { status: "read"; programs: SocketProgram[] }
  | { status: "unknown"; reason: "needsRoot" | "passwordMissing" | "passwordRejected"; detail: string };

/** Размер экрана терминала, знакомест. */
export interface ScreenSize {
  cols: number;
  rows: number;
}

/** Вывод терминала. `size` возвращается бэкенду, когда вывод показан. */
export interface TerminalOutput {
  sessionId: string;
  data: string;
  size: number;
}

/** Чем закончился терминал или слежение за журналом; без `status` программу убил сигнал или код не пришёл. */
export type SessionEnd =
  | { kind: "exited"; status: number | null }
  | { kind: "lost"; detail: string }
  | { kind: "closed" };

/** Событие о конце терминала. */
export interface TerminalClosed {
  sessionId: string;
  end: SessionEnd;
}

/** Что сейчас работает в терминале; `unknown` — узнать не удалось. */
export type TerminalJob =
  | { state: "idle" }
  | { state: "running"; name: string | null }
  | { state: "unknown" };

/** Почему терминал не открыт или не принял ввод. */
export type TerminalReason = "refused" | "notStarted" | "gone" | "inputFull";

/** Отказ терминала. */
export interface TerminalFailure {
  kind: "terminalFailed";
  reason: TerminalReason;
  /** Слова сервера как есть. */
  detail: string;
}

/** Откуда журнал. */
export type LogSource =
  | { kind: "system" }
  | { kind: "service"; name: string }
  | { kind: "container"; name: string }
  /** Запущенный проект Compose; `service` оставляет одну его службу. */
  | { kind: "compose"; project: string; service: string | null }
  /** Файл сервера, а с `container` — файл внутри контейнера. */
  | { kind: "file"; path: string; container: string | null };

/** С какого времени показывать записи: за час или с начала дня по часам сервера. */
export type LogPeriod = "hour" | "today";

/** Наименьшая важность записи; её понимает только журнал systemd. */
export type LogLevel = "error" | "warning";

/** Какой журнал показать. Время и уровень действуют, только если источник их понимает. */
export interface LogRequest {
  source: LogSource;
  /** Сколько последних строк показать до новых. */
  lines: number;
  since: LogPeriod | null;
  level: LogLevel | null;
}

/** Что показано на самом деле: журнал systemd, память `syslogd`, файл или вывод Docker, Podman и Compose. */
export type LogOrigin =
  | { kind: "journal" }
  | { kind: "buffer" }
  | { kind: "file"; path: string }
  | { kind: "program" };

/** Слежение началось. */
export interface LogStreamStarted {
  origin: LogOrigin;
  /** Показаны только записи пользователя соединения: остальные ему не видны. */
  partial: boolean;
}

/** Новые строки журнала. Следующие придут, когда интерфейс сообщит, что показал эти. */
export interface LogOutput {
  sessionId: string;
  text: string;
  /** Сколько строк перед этими отброшено: их было больше предела. */
  dropped: number;
}

/** Событие о конце слежения. */
export interface LogStreamClosed {
  sessionId: string;
  end: SessionEnd;
}

/** Файл журнала из `/var/log`. */
export interface LogFile {
  path: string;
  /** Байт. */
  size: number;
  /** Время изменения, секунды с начала эпохи. */
  modified: number;
  /** Может ли читать его тот, от чьего имени прочитан список. */
  readable: boolean;
}

/** Файлы журналов, свежие первыми. */
export interface LogFiles {
  files: LogFile[];
  /** Есть папки, в которые войти нельзя: файлы в них не названы. */
  closedFolders: boolean;
  truncated: boolean;
}

/** Почему журнал не открыт. */
export type LogReason =
  | "noSystemLog"
  | "noRuntime"
  | "noCompose"
  | "notFound"
  | "notRunning"
  | "noShell"
  | "notAFile"
  | "badPath"
  | "badName"
  | "needsRoot"
  | "passwordMissing"
  | "passwordRejected"
  | "notStarted";

/** Отказ открыть журнал. */
export interface LogFailure {
  kind: "logFailed";
  reason: LogReason;
  /** Слова сервера как есть. */
  detail: string;
}

/** Программа cron сервера; `other` — не узнана. */
export type CronProgram = "debian" | "cronie" | "busybox" | "other";

/** Почему cron этого сервера пропустит задачу системного файла. */
export type CronSkipReason = "busyBox" | "fileName" | "owner" | "writable" | "executable" | "hardLinks" | "noUser" | "badLine" | "carriageReturn" | "noNewline";

/** Пропуск задачи; `line` — строка файла, в которой дело. */
export interface CronSkip {
  reason: CronSkipReason;
  line: number | null;
}

/** Описание расписания. Время суток — в минутах от полуночи, воскресенье — `0`, январь — `1`. */
export type CronSummary =
  | { kind: "everyMinute" }
  | { kind: "everyMinutes"; step: number }
  | { kind: "hourly"; minute: number }
  | { kind: "everyHours"; step: number; minute: number }
  | { kind: "daily"; times: number[] }
  | { kind: "weekly"; days: number[]; times: number[] }
  | { kind: "monthly"; day: number; times: number[] }
  | { kind: "yearly"; month: number; day: number; times: number[] }
  /** Вместе с программой cron. */
  | { kind: "atStart" }
  /** Словами не описывается. */
  | { kind: "custom" };

/** Когда задача запустится. */
export type CronRun =
  /** Время по часам сервера, RFC 3339 с его смещением. */
  | { kind: "next"; at: string }
  | { kind: "atStart" }
  /** Такой даты не бывает. */
  | { kind: "never" }
  /** Задача идёт по поясу из файла, а не по часам сервера. */
  | { kind: "otherZone"; zone: string }
  | { kind: "disabled" }
  | { kind: "skipped"; skip: CronSkip }
  /** Расписание не понято или часы сервера не прочитаны. */
  | { kind: "unknown" };

/** Задача cron. Менять можно только задачи из crontab пользователя. */
export interface CronJob {
  id: string;
  origin: { kind: "user" } | { kind: "system"; path: string; line: number };
  user: string;
  schedule: string;
  summary: CronSummary;
  command: string;
  enabled: boolean;
  run: CronRun;
}

/** Список задач и всё, без чего его легко понять неверно. */
export interface CronList {
  /** Часы сервера, RFC 3339 с его смещением. */
  clock: string | null;
  program: CronProgram;
  /** Работает ли программа cron; `hidden` — чужие процессы не видны или программа не узнана. */
  daemon: "running" | "absent" | "hidden";
  jobs: CronJob[];
  /** Почему не прочитан crontab пользователя; тогда его задач в списке нет. */
  userFailure: Omit<CronFailure, "kind"> | null;
  /** Системные файлы, которые нельзя прочитать. */
  unread: string[];
  /** Файлы, показанные не целиком. */
  cut: string[];
}

/** Ближайшие запуски расписания, которое ещё не сохранено. */
export interface CronForecast {
  summary: CronSummary;
  run: CronRun;
  /** До трёх запусков подряд. */
  runs: string[];
}

/** Что сделать с задачей пользователя. */
export type CronAction = "enable" | "disable" | "delete";

/** Поле расписания. */
export type CronField = "minute" | "hour" | "dayOfMonth" | "month" | "dayOfWeek";

/** Почему crontab не прочитан или не изменён. */
export type CronReason =
  | "fieldCount" | "nickname" | "field" | "command" | "notText" | "readOnly" | "noCrontab" | "unreadable"
  | "tooLarge" | "missingTool" | "notSent" | "rejected" | "restored" | "damaged" | "unknown";

/** Отказ в чтении или изменении crontab. */
export interface CronFailure {
  kind: "cronFailed";
  reason: CronReason;
  /** Значение, на которое указывает причина; пусто, если его нет. */
  target: string;
  /** Сообщение сервера как есть; пусто, если его нет. */
  detail: string;
  /** Поле расписания; есть только у `field`. */
  field: CronField | null;
  /** Совет к частой ошибке в поле. */
  hint: { kind: "sundayIsZero" } | { kind: "stepNeedsRange"; suggestion: string } | null;
}

/** Менеджер пакетов, с которым умеет работать приложение. */
export type PackageManager = "apt" | "apk";

/** Установленный пакет. */
export interface Package {
  /** Имя, которое понимает менеджер: у пакета чужой архитектуры — вместе с ней. */
  name: string;
  version: string;
  architecture: string;
  description: string;
  /** Администратор удержал пакет на этой версии. */
  held: boolean;
  /** `security`: `null` — менеджер не говорит, закрывает ли обновление уязвимость. */
  upgrade: { version: string; security: boolean | null } | null;
}

/** Работает ли с пакетами какая-нибудь программа. `unknown`: сервер этого не показывает. */
export type PackageWork = { status: "idle" } | { status: "busy"; program: string | null } | { status: "unknown" };

/** Состояние пакетов сервера. */
export interface PackageState {
  manager: PackageManager;
  packages: Package[];
  /** Прочитаны ли обновления. Если нет, то `upgrade: null` ничего не значит. */
  upgradesKnown: boolean;
  /** Что менеджер сказал о репозиториях; пусто, если всё в порядке. */
  detail: string;
  /** Когда сервер обновлял списки репозиториев, секунды Unix; `null` — ни разу. */
  listsUpdatedAt: number | null;
  work: PackageWork;
  /** Ненастроенные пакеты. */
  unfinished: string[];
  /** Работа менеджера оборвана: без её окончания он ничего не изменит. */
  interrupted: boolean;
  reboot: RebootNeed;
}

/**
 * Нужна ли серверу перезагрузка. `notNeeded` говорит только сам сервер, а без
 * признаков ответ — `unknown`. `running` — версия работающего ядра.
 */
export type RebootNeed =
  | { state: "needed"; running: string; reason: RebootReason }
  | { state: "notNeeded"; running: string }
  | { state: "unknown"; running: string };

/** Почему нужна перезагрузка: отметка сервера, ядро новее работающего, прежнее ядро удалено, ответ `needs-restarting`. */
export type RebootReason =
  | { kind: "flag"; packages: string[] }
  | { kind: "newerKernel"; installed: string }
  | { kind: "kernelRemoved" }
  | { kind: "tool" };

/** Запустится ли сервер SSH со своими настройками; `detail` — слова sshd. */
export type SshConfigVerdict = { state: "valid" } | { state: "invalid"; detail: string } | { state: "unknown" };

/** Что сделать с питанием сервера. */
export type PowerKind = "reboot" | "powerOff";

/** Назначенное на сервере, кем бы оно ни было назначено. */
export interface PowerPlan {
  /** `null` — вид, незнакомый приложению; его имя в `word`. */
  kind: PowerKind | null;
  word: string;
  /** Срок в микросекундах Unix по часам сервера. */
  atMicros: number;
  /** Сообщение тому, кто работает на сервере; пусто, если его нет. */
  message: string;
}

/** Что известно о назначенном; `unknown` — узнать не у кого. */
export type PlanReading = { state: "planned"; plan: PowerPlan } | { state: "nothing" } | { state: "unknown" };

/** Признак загрузки: у новой загрузки он другой. */
export interface BootSign { bootId: string; initStarted: string }

/** Запустится ли служба доступа сама. */
export type AccessAutostart = "yes" | "no" | "unknown";

/** Всё, что нужно знать до перезагрузки или выключения. */
export interface PowerState {
  /** Часы сервера, секунды Unix. */
  serverTime: number;
  boot: BootSign;
  /** Может ли сервер держать срок. */
  keepsTime: boolean;
  plan: PlanReading;
  /** Обычным пользователям вход уже закрыт. */
  loginClosed: boolean;
  /** Кто работает за терминалом; `null` — сервер не умеет этого сказать. */
  people: { name: string; terminal: string; from: string }[] | null;
  /** Программы, которые просят не выключать сервер. */
  holders: { who: string; why: string }[];
  work: PackageWork;
  /** Установка пакетов оборвана. */
  interrupted: boolean;
  /** Служба, через которую пришло соединение. */
  accessUnit: string | null;
  autostart: AccessAutostart;
  reboot: RebootNeed;
}

/** Вернётся ли доступ к серверу после перезагрузки. */
export interface AccessForecast { config: SshConfigVerdict; accessUnit: string | null; autostart: AccessAutostart }

/** Просьба перезагрузить или выключить; `minutes: null` — сразу. */
export interface PowerRequest { kind: PowerKind; minutes: number | null; accessLossAccepted: boolean }

/** Чем закончилась просьба. `started` — сервер начал, связь с ним прервётся. */
export type PowerOutcome =
  | { outcome: "planned"; state: PowerState }
  | { outcome: "started" }
  | { outcome: "unknown"; detail: string };

/** Почему перезагрузка или выключение не назначены, не отменены или не начаты. */
export type PowerReason = "busy" | "occupied" | "changed" | "noTimer" | "held" | "accessAtRisk" | "badDelay" | "needsRoot" | "passwordMissing" | "passwordRejected" | "failed";

/** Отказ в действии с питанием сервера. */
export interface PowerFailure {
  kind: "powerFailed";
  reason: PowerReason;
  /** Слова сервера как есть; у `busy` — имя программы. */
  detail: string;
}

/** Готовая очистка. */
export type CleanupJob = { kind: "journal"; keepMegabytes: number } | { kind: "packages" } | { kind: "containers" };

/** Сколько места могут освободить очистки. */
export interface CleanupSizes {
  /** Почему не прочитано то, что закрыто для пользователя соединения. */
  gap: MeasureGap | null;
  /** `null` — журнала systemd здесь нет или он не прочитан. */
  journalBytes: number | null;
  /** Менеджер пакетов; пусто, если его нет или он не прочитан. */
  manager: string;
  /** `null` — менеджер не хранит скачанное, не поддержан или не прочитан. */
  packagesBytes: number | null;
  /** `null` — Docker и Podman нет, или они не ответили (`containersDetail`). */
  containers: { program: string; images: number | null; buildCache: string | null } | null;
  /** Docker или Podman отвечает только root, а он недоступен. */
  containersClosed: boolean;
  containersDetail: string;
}

/** Чем закончилась очистка; у контейнеров размеры — слова программы. */
export type CleanupOutcome =
  | { outcome: "measured"; beforeBytes: number; afterBytes: number }
  | { outcome: "containers"; imagesRemoved: number | null; imagesFreed: string | null; cacheFreed: string | null; problem: string }
  | { outcome: "unknown"; detail: string };

/** Почему очистки не было. */
export type CleanupReason = "busy" | "absent" | "unavailable" | "badKeep" | "needsRoot" | "passwordMissing" | "passwordRejected" | "failed";

/** Отказ в очистке. */
export interface CleanupFailure {
  kind: "cleanupFailed";
  reason: CleanupReason;
  /** Слова сервера как есть; у `busy` — имя программы. */
  detail: string;
}

/** Итог поиска в репозиториях; `more` — найдено больше, чем показано. */
export interface PackageSearch { packages: { name: string; description: string }[]; more: boolean }

/** Сведения о пакете. */
export interface PackageDetails {
  version: string;
  description: string;
  homepage: string | null;
  installedBytes: number | null;
  depends: string[];
}

/**
 * Что сделать с пакетами. `upgradeSecurity` — обновить только пакеты с исправлениями
 * безопасности, `finish` — довести до конца оборванную установку.
 */
export type PackageChange = { kind: "install" | "remove" | "upgrade"; name: string } | { kind: "upgradeAll" } | { kind: "upgradeSecurity" } | { kind: "finish" };

/** Пакет в плане: `from` нет у нового, `to` — у удаляемого. */
export interface PlannedPackage { name: string; from: string | null; to: string | null; security: boolean | null }

/** План изменения: что с пакетами сделает менеджер сервера. */
export interface PackagePlan {
  installs: PlannedPackage[];
  upgrades: PlannedPackage[];
  removals: PlannedPackage[];
  /** Что обновление всех пакетов или одних исправлений оставит на прежней версии. */
  staying: { name: string; held: boolean }[];
  /** Менеджер сначала обновит себя, и состав обновлений может измениться. */
  approximate: boolean;
  /** Не удалось узнать, чей SSH-сервер или оболочка: удаление может отрезать доступ. */
  accessUnknown: boolean;
  downloadBytes: number | null;
  /** Строки менеджера: с ними сервер сверяет план перед изменением. */
  lines: string[];
}

/** Чем закончилось изменение. `newSettings: null` — ответ сервера потерян. */
export type PackageOutcome =
  | { status: "done"; newSettings: string[] | null }
  | { status: "partly"; remaining: string[]; detail: string; newSettings: string[] | null }
  /** Приложение перестало ждать, а менеджер на сервере ещё работает. */
  | { status: "continues" }
  | { status: "unknown"; detail: string };

/** Итог обновления списков репозиториев. */
export interface ListsRefresh { complete: boolean; detail: string }

/** Почему пакеты не прочитаны или не изменены. Причину назначает бэкенд. */
export type PackageReason =
  | "needsRoot" | "passwordMissing" | "passwordRejected" | "unsupported" | "busy" | "interrupted" | "changed" | "badName"
  | "notFound" | "held" | "needed" | "protected" | "wouldRemove" | "noSpace" | "listsUnavailable" | "rejected";

/** Отказ в чтении или изменении пакетов. */
export interface PackageFailure {
  kind: "packageFailed";
  reason: PackageReason;
  /** Пакеты или программа, на которые указывает причина. */
  names: string[];
  /** Ответ сервера как есть; пусто, если его нет. */
  detail: string;
}

/**
 * Куда ведёт туннель: `local` — порт этого компьютера к цели, видной с сервера;
 * `remote` — порт сервера к цели, видной с этого компьютера; `socks` — прокси,
 * где цель называет программа.
 */
export type TunnelKind = "local" | "remote" | "socks";

/** Сохранённый туннель. */
export interface TunnelConfig {
  id: string;
  serverId: string;
  name: string;
  kind: TunnelKind;
  /** Где принимаются соединения: на этом компьютере, у обратного — на сервере. */
  bindHost: string;
  bindPort: number;
  /** Цель; у прокси пуста. */
  targetHost: string;
  targetPort: number;
}

/** Поля формы туннеля; у нового нет `id`. */
export type TunnelInput = Omit<TunnelConfig, "id"> & { id: string | null };

/** Почему туннелем нельзя пользоваться. */
export type TunnelReason =
  | "empty" | "badPort" | "badHost" | "notLoopback" | "portBusy" | "portForbidden" | "addressUnknown" | "notListening"
  | "remoteRefused" | "widerThanAsked" | "connection" | "lost" | "needsUser" | "stillStopping" | "other";

/** Поле формы, к которому относится отказ. */
export type TunnelField = "name" | "bindHost" | "bindPort" | "targetHost" | "targetPort";

/** Отказ туннеля. */
export interface TunnelFailure {
  reason: TunnelReason;
  /** Поле, которое надо исправить; `null`, если дело не в форме. */
  field: TunnelField | null;
  /** Адрес, на который указывает причина; пусто, если его нет. */
  target: string;
  /** Сообщение системы или сервера как есть; пусто, если его нет. */
  detail: string;
  /** На каком шаге прервалось подключение к серверу. */
  connection: Omit<ConnectionFailure, "kind"> | null;
}

/** Последнее несостоявшееся соединение туннеля. */
export interface TunnelRefusal {
  /** Когда, в миллисекундах от 1970 года. */
  at: number;
  target: string;
  /**
   * `forbidden` — пересылку запрещает sshd; `unreachable` — сервер не смог
   * подключиться к цели; `silent` — ответа о цели нет; `local` — не отвечает
   * цель на этом компьютере.
   */
  reason: "forbidden" | "unreachable" | "silent" | "local";
  detail: string;
}

/** Можно ли пользоваться туннелем. */
export type TunnelState =
  | { status: "stopped" }
  | { status: "starting" }
  | {
    status: "running";
    since: number;
    connections: number;
    /** Адреса, на которых туннель слушает на самом деле; `null` — узнать не удалось. */
    listens: string[] | null;
    /** Сервер слушает только у себя, хотя просили шире. */
    narrowed: boolean;
    lastRefusal: TunnelRefusal | null;
  }
  /** Связь потеряна, попытки продолжаются. */
  | { status: "reconnecting"; failure: TunnelFailure; retryAt: number }
  | { status: "failed"; failure: TunnelFailure };

/** Состояние туннеля с номером изменения: больший номер новее. */
export interface TunnelReport {
  id: string;
  serverId: string;
  revision: number;
  state: TunnelState;
}

/** Пускает ли оболочка: `missing` — такой программы на сервере нет. */
export type ShellState = "login" | "noLogin" | "missing";

/** Последний вход по журналу сервера. `absent` не значит «не входил»: журнал видит не все входы. */
export type LastLogin = { status: "unknown" } | { status: "absent" } | { status: "known"; at: string; from: string | null };

/** Учётная запись Linux. */
export interface AccountUser {
  name: string;
  uid: number;
  gid: number;
  home: string;
  shell: string;
  shellState: ShellState;
  primaryGroup: string | null;
  supplementaryGroups: string[];
  lastLogin: LastLogin;
  /** Системная запись: из приложения не удаляется. */
  system: boolean;
  /** Есть ли запись в `/etc/passwd`; остальные приходят из LDAP или SSSD. */
  local: boolean;
  /** Почему запись нельзя удалить и заблокировать: UID 0 или пользователь соединения. */
  protection: "root" | "active" | null;
}

/** Группа сервера. */
export interface AccountGroup {
  name: string;
  gid: number;
  members: string[];
  /** Пользователи, для которых группа основная. */
  primaryOf: string[];
  system: boolean;
  local: boolean;
}

/** Пользователи и группы сервера; читаются без root. */
export interface AccountList {
  users: AccountUser[];
  groups: AccountGroup[];
  /** Оболочки, которые есть на сервере. */
  shells: string[];
  /** Имя пользователя соединения. */
  active: string;
  canChangeShell: boolean;
}

/** Пустит ли сервер, если судить по паролю и сроку записи; оболочка сюда не входит. */
export type LoginState = "open" | "keyOnly" | "locked" | "expired" | "noPassword" | "unknown";

/** Состояние входа одной записи. */
export interface AccountLogin {
  name: string;
  state: LoginState;
  /** Пароль закрыт блокировкой: разблокировка его вернёт, а новый пароль — нет. Ключ при этом может пускать. */
  passwordLocked: boolean;
  /** Срок записи уже истёк. */
  expired: boolean;
  /** День, с которого запись закрыта: `ГГГГ-ММ-ДД`. */
  expiresOn: string | null;
}

/** Ответ на чтение состояния входа: оно видно только root. */
export type AccountLogins =
  | { status: "read"; logins: AccountLogin[] }
  | { status: "unknown"; reason: "needsRoot" | "passwordMissing" | "passwordRejected"; detail: string };

/** Почему домашний каталог останется на сервере. */
export type HomeObstacle = "shallow" | "link" | "missing" | "notFolder" | "pathLink" | "system" | "notOwned" | "mountsUnknown" | "mounted" | "shared" | "failed";

/** Что удалится вместе с пользователем. */
export interface AccountRemovalPlan {
  name: string;
  uid: number;
  home: string;
  /** Почему каталог стирать нельзя; `null`, если можно. */
  homeKept: HomeObstacle | null;
  homeSharedWith: string | null;
  /** Есть ли у пользователя задания cron: они останутся. */
  crontab: boolean;
}

/** Новый пользователь; пустые каталог и оболочка — как принято на сервере. */
export interface NewAccount {
  name: string;
  home: string;
  shell: string;
  groups: string[];
  /** `null` — вход только по SSH-ключу. */
  password: string | null;
}

/** Чего не хватает созданному пользователю. */
export type NewAccountPart = "password" | "groups" | "home" | "access";

/** Чем кончилось изменение учётной записи или группы. */
export type AccountOutcome =
  | { status: "done" }
  /** Блокировка закрыла только пароль: по ключу сервер может пускать. */
  | { status: "passwordOnly" }
  /** Разблокирован, но пароля не было: вход только по ключу. */
  | { status: "keyOnly" }
  /** Пароль сменён, а запись осталась закрытой. */
  | { status: "stillClosed" }
  /** Меняется пароль пользователя соединения: нужно согласие, ничего не изменено. */
  | { status: "ownPassword" }
  /** Без этих групп пропадают права root: нужно согласие, состав групп прежний. */
  | { status: "adminAccessAtRisk"; groups: string[] }
  /** После изменения сервер перестал пускать, поэтому возвращено прежнее. */
  | { status: "rolledBack"; detail: string }
  | { status: "homeKept"; path: string; reason: HomeObstacle; detail: string }
  | { status: "partlyChanged"; groups: string[]; detail: string }
  | { status: "createdPartly"; missing: NewAccountPart[]; detail: string }
  /** Что стало после изменения, неизвестно. */
  | { status: "unverified"; detail: string };

/** Почему действие с учётной записью или группой не выполнено. Причину назначает бэкенд. */
export type AccountReason =
  | "needsRoot" | "passwordMissing" | "passwordRejected" | "badName" | "nameTaken" | "groupNameTaken" | "badHome" | "homeExists"
  | "homeParentMissing" | "badShell" | "shellMissing" | "ownShell" | "badPassword" | "groupMissing" | "isRoot" | "isActive"
  | "isSystem" | "isNetwork" | "busy" | "primaryGroup" | "ownGroup" | "toolMissing" | "changed" | "notApplied" | "rejected" | "notStarted";

/** Отказ в действии с учётной записью или группой. */
export interface AccountFailure {
  kind: "accountFailed";
  reason: AccountReason;
  /** Имя, путь или программа, на которые указывает причина. */
  target: string;
  /** Ответ сервера как есть; пусто, если его нет. */
  detail: string;
}

export interface ContainerExec { command: string; shell: string; }
/** Файрвол, с которым умеет работать приложение. */
export type FirewallProvider = "ufw" | "firewalld";

/** Почему состояние файрвола неизвестно. `failed`: программа файрвола ответила ошибкой. */
export type FirewallGap = "needsRoot" | "passwordMissing" | "passwordRejected" | "failed";

/** Что удалось узнать о файрволе сервера. */
export type FirewallState =
  | { status: "read"; firewall: Firewall }
  /** Файрвол установлен, но его состояние не прочитано. Это не значит, что он выключен. */
  | { status: "unknown"; installed: FirewallProvider[]; reason: FirewallGap; /** Ответ сервера; пусто, если его нет. */ detail: string }
  /** Ни UFW, ни firewalld на сервере нет. */
  | { status: "absent" };

/** Файрвол сервера и его правила. */
export interface Firewall {
  provider: FirewallProvider;
  /** Установлен и второй файрвол; показан работающий. */
  other: boolean;
  enabled: boolean;
  /** Что файрвол делает с входящими соединениями на порты, которых нет в правилах. */
  unlisted: "allow" | "deny" | "unknown";
  ssh: FirewallSshPort;
  /** Зона firewalld, в которую попадает SSH-соединение, и остальные действующие зоны. У UFW зон нет. */
  zone: { name: string; others: string[] } | null;
  rules: FirewallRule[];
}

/** Порт текущего SSH-соединения и то, чем он открыт. */
export interface FirewallSshPort {
  port: number;
  /** `connection`: порт, на который сервер принял соединение; `profile`: порт из профиля, предположение. */
  source: "connection" | "profile";
  access: SshAccess;
}

/**
 * Открыт ли порт SSH-соединения правилами файрвола: этими правилами
 * (`rules`), вместе со всеми портами без правил (`policy`), ничем (`closed`)
 * или сказать нельзя, потому что не все правила разобраны (`unknown`).
 */
export type SshAccess = { kind: "rules"; ids: string[] } | { kind: "policy" } | { kind: "closed" } | { kind: "unknown" };

/** Правило файрвола. */
export interface FirewallRule {
  /** Правило словами файрвола без комментария; по нему оно ищется перед удалением. */
  id: string;
  comment: string | null;
  /** `limit` разрешает, но ограничивает частоту соединений. */
  action: "allow" | "deny" | "reject" | "limit" | "other";
  direction: "in" | "out" | "forward";
  /** Порты назначения в записи файрвола: `22`, `80,443`, `1000:2000`. */
  ports: string | null;
  /** `tcp`, `udp`, `any` или другое имя протокола. */
  protocol: string;
  /** Профиль приложения UFW или служба firewalld и порты, которые она называет (`22/tcp`). */
  service: { name: string; ports: string[] } | null;
  /** Откуда: адрес или сеть; `null` — правило для всех. */
  source: string | null;
  /** Адрес сервера, для которого действует правило. */
  destination: string | null;
  interface: string | null;
  /** В каких настройках firewalld записано правило; у UFW всегда `both`. */
  scope: "both" | "runtime" | "permanent";
  /** Приложение разобрало правило; иначе известен только его текст. */
  parsed: boolean;
  /** Приложение может удалить правило. */
  removable: boolean;
  /** Разрешающее входящее правило, которое называет порт SSH-соединения. */
  opensSsh: boolean;
}

/** Правило для порта, которое просит поставить пользователь. Порт и источник проверяет бэкенд. */
export interface NewFirewallRule {
  effect: "allow" | "deny";
  port: number;
  protocol: "tcp" | "udp";
  /** Адрес или сеть; `null` — для всех. */
  source: string | null;
}

/** Правило, прошедшее проверку до отправки: источник так, как его запишет файрвол. */
export interface FirewallRuleCheck { source: string | null; }

/** Чем закончилось добавление или удаление правила. */
export type FirewallRuleResult =
  /** Изменение найдено в прочитанном заново списке. `shadowed`: разрешение добавлено, но не действует из-за запрета для всех. */
  | { status: "done"; id: string | null; shadowed: boolean }
  /** Такое правило уже есть; ничего не изменено. */
  | { status: "alreadyPresent"; id: string }
  /** Изменение касается порта текущего SSH-соединения; ничего не изменено, нужно отдельное согласие. */
  | { status: "needsConsent"; sshPort: number }
  /** Изменение сделано и отменено: новое SSH-соединение не прошло. */
  | { status: "rolledBack"; reason: string }
  /** Подтвердить доступ и отменить изменение не удалось; сервер вернёт прежние правила сам. */
  | { status: "unverified"; reason: string; rollbackSeconds: number }
  /** Правило firewalld действует, но в постоянные настройки не записано. */
  | { status: "runtimeOnly"; detail: string }
  /** Изменение сделано, но прочитать после него правила не удалось. */
  | { status: "unread"; detail: string };

/** Почему действие с файрволом не выполнено. Причину назначает бэкенд. */
export type FirewallReason =
  | "notInstalled" | "needsRoot" | "passwordMissing" | "passwordRejected" | "badPort" | "badSource" | "sshPortChanged"
  | "changed" | "notApplied" | "notRemovable" | "rollbackUnavailable" | "rollbackPending" | "rejected" | "notStarted" | "unreadable";

/** Отказ в действии с файрволом. */
export interface FirewallFailure {
  kind: "firewallFailed";
  reason: FirewallReason;
  /** Порт или правило, на которое указывает причина; пусто, если его нет. */
  target: string;
  /** Ответ сервера как есть; пусто, если его нет. */
  detail: string;
}

/** Что будет сделано при включении файрвола; показывается до подтверждения. */
export interface FirewallEnablePlan {
  provider: FirewallProvider;
  sshPort: number;
  /** `connection`: порт, на который сервер принял соединение; `profile`: порт из профиля, предположение. */
  sshPortSource: "connection" | "profile";
  ruleExists: boolean;
  /** Команда, которая добавит правило для порта SSH перед включением. */
  ruleToAdd?: string | null;
  /** Через сколько секунд сервер сам выключит файрвол, если доступ не подтвердится. */
  rollbackSeconds: number;
}
/** Программа, которая принимает SSH-соединения сервера. */
export type SshProgram = "openssh" | "dropbear" | "other";

/** Пустит ли sshd обладателя ключа. */
export type KeyVerdict =
  | { kind: "works" }
  /** Пустит, но выполнит только команду из параметров. */
  | { kind: "commandOnly" }
  /** Центр сертификации: пускают подписанные им сертификаты, а не он сам. */
  | { kind: "authority" }
  | { kind: "expired" }
  /** Параметры или срок записаны так, что sshd пропустит строку. */
  | { kind: "badOptions" }
  | { kind: "badExpiry" }
  | { kind: "tooShort"; required: number }
  /** Настройки sshd не принимают ключи такого вида. */
  | { kind: "algorithm" }
  | { kind: "unknown" };

/** Что мешает sshd принять любой ключ из файла. */
export type KeyObstacle =
  | { kind: "writable"; path: string }
  | { kind: "owner"; path: string }
  | { kind: "otherFile"; files: string[] }
  | { kind: "pubkeyOff" };

/**
 * Можно ли перейти на ключ из файла: `phraseSaved` — фраза сохранена у другого
 * сервера, `phraseUnknown` — хранилище паролей заперто, `noPublicHalf` — нечего
 * положить на сервер, `oldFormat` — фразу к такому файлу заранее не проверить.
 */
export type LoginKeyState = "ready" | "needsPhrase" | "phraseSaved" | "phraseUnknown" | "noPublicHalf" | "oldFormat";

/** Ключ из `~/.ssh`, на который можно перевести сервер. Закрытой половины в нём нет. */
export interface LoginKeyFile {
  path: string;
  name: string;
  /** Тип ключа так, как его называет OpenSSH; `null`, если файл его не говорит. */
  algorithm: string | null;
  /** Отпечаток открытой половины, если она известна. */
  fingerprint: string | null;
  state: LoginKeyState;
}

/** Ключ, который выбрал пользователь; `phrase` — введённая фраза. */
export type LoginKeyChoice =
  | { kind: "file"; path: string; phrase: string | null }
  | { kind: "agent"; publicKey: string };

/** Почему сервер не переведён на ключ. */
export type KeyLoginReason =
  | "settingsChanged" | "noKey" | "noPublicHalf" | "oldFormat" | "phraseNeeded" | "phraseWrong" | "notCreated"
  | "obstacle" | "needsMore" | "unfit" | "restricted" | "fileChanged" | "writeLost" | "loginFailed" | "noShell" | "notSaved";

/** Ошибка бэкенда о переходе на ключ (`AppError::KeyLoginFailed`). Вход остался по паролю. */
export interface KeyLoginFailure {
  kind: "keyLoginFailed";
  reason: KeyLoginReason;
  /** Помеха всем ключам; при `loginFailed` — лишь вероятная причина. */
  obstacle: KeyObstacle | null;
  verdict: KeyVerdict | null;
  /** Чем кончился проверочный вход. */
  connection: Omit<ConnectionFailure, "kind"> | null;
  /** Строка ключа, которая осталась на сервере; без `sure` это неизвестно. */
  left: { path: string; sure: boolean } | null;
  /** Слова системы или сервера без изменений; пусто, если их нет. */
  detail: string;
}

/** Ограничения из параметров ключа. */
export interface KeyLimits {
  from: string | null;
  command: string | null;
  /** Срок без пояса; `utc` — по UTC, иначе по часам сервера. */
  expires: { at: string; utc: boolean } | null;
  authority: boolean;
  restricted: boolean;
}

/** Открытый ключ: то, что видно из него самого. */
export interface KeyPreview {
  /** Вид, как записан: `ssh-ed25519`. */
  kind: string;
  /** Размер; `null` для вида, незнакомого приложению. */
  bits: number | null;
  /** Одинаков у строк с одним и тем же ключом. */
  fingerprint: string;
  comment: string;
  /** Параметры, как записаны. */
  options: string;
  limits: KeyLimits;
  /** Параметры, которых приложение не знает. */
  unknownOptions: string[];
}

/** Ключ ли это, которым подключено приложение; `unknown` — узнать не удалось. */
export type OwnKey = "yes" | "no" | "unknown";

/** Ключ из `~/.ssh/authorized_keys`. */
export interface AuthorizedKey extends KeyPreview {
  id: string;
  verdict: KeyVerdict;
  /** С адреса этого подключения пустит обычным входом, насколько это известно. */
  sure: boolean;
  own: OwnKey;
}

/** Файл ключей пользователя и то, как его поймёт sshd. */
export interface KeyList {
  keys: AuthorizedKey[];
  program: SshProgram;
  obstacle: KeyObstacle | null;
  /** Строки, в которых что-то написано, но ключа нет. */
  otherLines: number;
  /** Ключи сверх показанных. */
  hidden: number;
  /** Файла ключей ещё нет. */
  missing: boolean;
}

/**
 * Настройки sshd, какими они действуют для пользователя. Возвращаются бэкенду
 * без изменений вместе с чтением и правкой ключей.
 */
export interface SshdSettings {
  keyFiles: string[];
  /** Ключи выдаёт ещё и программа сервера. */
  keyCommand: boolean;
  pubkey: boolean;
  /** Одного ключа хватает для входа. */
  keyAlone: boolean;
  /** Этот пользователь может войти по паролю; `null`, если есть ли у него пароль, не узнать. */
  password: boolean | null;
  strictModes: boolean;
  requiredRsaSize: number;
  algorithms: string[];
}

/** Ответ на чтение настроек sshd. */
export type KeySettings =
  | { status: "read"; settings: SshdSettings }
  | { status: "unknown"; reason: "needsRoot" | "passwordMissing" | "passwordRejected" | "notOpenSsh" | "failed"; detail: string };

/** Опасность удаления, с которой пользователь соглашается отдельно. */
export type KeyRisk = "own" | "last";

/** Результат добавления ключа; `changed` — файл изменился, и ничего не записано. */
export type KeyAddResult = { status: "done"; id: string } | { status: "alreadyPresent"; id: string } | { status: "changed" };

/** Результат удаления ключа; записано что-то только при `done`. */
export type KeyRemoveResult =
  | { status: "done" }
  | { status: "notFound" }
  | { status: "changed" }
  /**
   * `doubtful` — ключи останутся, но пустят ли они отсюда, сказать нельзя;
   * `password` — пустят ли после этого по паролю, `null`, если неизвестно.
   */
  | { status: "needsConsent"; own: OwnKey; last: boolean; doubtful: boolean; password: boolean | null };

/** Почему ключи не прочитаны или не изменены. */
export type KeyReason =
  | "notAKey" | "truncated" | "severalLines" | "tooLong" | "privateKey" | "certificate" | "badOptions" | "unreadable"
  | "tooLarge" | "noSpace" | "readOnly" | "missingTool" | "notWritten" | "restored" | "damaged" | "unknown";

/** Отказ в чтении или изменении файла ключей. */
export interface KeyFailure {
  kind: "keyFailed";
  reason: KeyReason;
  /** Путь на сервере, на который указывает причина; пусто, если его нет. */
  target: string;
  /** Сообщение сервера как есть; пусто, если его нет. */
  detail: string;
}

/** Результат включения или выключения файрвола. */
export type FirewallActionResult =
  | { status: "done" }
  /** Файрвол уже был включён: ничего не сделано, доступ не проверялся. */
  | { status: "alreadyEnabled" }
  /** Файрвол включён и выключен снова: новое SSH-соединение не прошло. */
  | { status: "rolledBack"; reason: string }
  /** Доступ подтвердить не удалось; сервер выключит файрвол сам. */
  | { status: "unverified"; reason: string; rollbackSeconds: number };

/**
 * Можно ли верить списку исправлений. `untold` — менеджер не говорит, что закрывает
 * уязвимости (`apk`); `noLists` — сервер ни разу не загружал списки; `noSource` —
 * источника исправлений нет в настройках APT; `unread` — ответ не прочитан.
 */
export type SecurityAnswer = "known" | "untold" | "noLists" | "noSource" | "unread";

/** Исправление, которое ждёт установки. Удержанное само не поставится. */
export interface WaitingFix { name: string; from: string; to: string; held: boolean }

/** Исправления безопасности и основания для ответа о них. Время — секунды Unix. */
export interface SecurityUpdates {
  answer: SecurityAnswer;
  fixes: WaitingFix[];
  /** Сколько ещё обновлений; у `apk` — все. */
  others: number;
  /** `null` — списков на сервере нет. */
  listsUpdatedAt: number | null;
  /** Когда источник исправлений менялся последний раз; `null` — неизвестно. */
  sourceChangedAt: number | null;
  /** Слова менеджера: предупреждения или причина сбоя. */
  detail: string;
}

/** До какого дня (`ГГГГ-ММ-ДД`) выпуск поддерживают; `null` — сервер этого не знает. */
export interface ReleaseSupport {
  /** Название системы словами сервера; бывает пустым. */
  release: string;
  ends: string | null;
  /** Конец продлённой поддержки, которая входит в сам дистрибутив. */
  extendedEnds: string | null;
}

/**
 * Что мешает обновлениям ставиться самим: нет программы, выключена установка, всё
 * расписание APT или загрузка списков, не идёт таймер, не работает cron, нет задания,
 * нет источника исправлений или ни один из них программе не разрешён.
 */
export type AutoProblem =
  | { kind: "programMissing" | "switchedOff" | "periodicOff" | "listsOff" | "cronStopped" | "scheduleMissing" | "noSource" | "sourcesExcluded" }
  | { kind: "timerOff"; name: string };

/** Автоматические обновления APT. */
export interface AutoUpdates {
  installed: boolean;
  /** Действующие настройки их включают. */
  switchedOn: boolean;
  /** Пусто — обновления ставятся сами. */
  problems: AutoProblem[];
  /** Когда расписание последний раз закончило без ошибок, секунды Unix. */
  lastRunAt: number | null;
  /** Перезагрузит ли сервер себя сам и во сколько; без времени — сразу. */
  reboots: boolean;
  rebootTime: string | null;
  /** Источники исправлений, которые программе не разрешены. */
  skippedSources: string[];
  /** Пакеты, которые она не обновляет, и пакеты, кроме которых ничего не обновляет: выражения из настроек. */
  skippedPackages: string[];
  onlyPackages: string[];
}

/** Исход включения или выключения; `overriddenBy` — файл, из-за которого записанное не подействовало. */
export type AutoUpdatesOutcome =
  | { status: "read"; autoUpdates: AutoUpdates; overriddenBy: string | null }
  | { status: "unknown"; detail: string };

/** Состояние защиты сервера. */
export interface SecurityState {
  /** `null` — менеджер не поддерживается или его нет. */
  manager: PackageManager | null;
  /** Имя менеджера словами сервера; пусто, если его нет. */
  managerName: string;
  /** `null` вместе с `manager`. */
  updates: SecurityUpdates | null;
  support: ReleaseSupport;
  /** Есть только у APT. */
  autoUpdates: AutoUpdates | null;
  reboot: RebootNeed;
  /** Часы сервера, секунды Unix. */
  now: number | null;
}

/**
 * Кто запустил программу: служба, сама система (поможет перезагрузка), сеанс
 * пользователя (поможет новый вход) или неизвестно кто.
 */
export type OutdatedOwner = { kind: "service"; unit: SystemdUnit } | { kind: "system" | "session" | "other" };

/** Программа, которая работает с файлами, заменёнными при обновлении. */
export interface OutdatedProgram { owner: OutdatedOwner; name: string; processes: number; files: string[] }

/** Все такие программы. */
export interface OutdatedPrograms {
  /** Прочитаны ли все процессы: если нет, пустой список ничего не значит. */
  complete: boolean;
  /** Почему чужие процессы не прочитаны от root. */
  gap: MeasureGap | null;
  programs: OutdatedProgram[];
}

/** Почему настройка автоматических обновлений не изменена. */
export type SecurityReason = "unsupported" | "programMissing" | "changed" | "needsRoot" | "passwordMissing" | "passwordRejected" | "failed";

/** Отказ в изменении этой настройки. */
export interface SecurityFailure {
  kind: "securityFailed";
  reason: SecurityReason;
  /** Слова сервера как есть. */
  detail: string;
}

/** Сохранённая команда. */
export interface SavedCommand {
  id: string;
  /** Сервер, у которого она есть; `null` — у всех. */
  serverId: string | null;
  name: string;
  command: string;
  /** Выполнять от root. */
  asRoot: boolean;
  /** Спрашивать согласия перед запуском. */
  ask: boolean;
}

/** Поля формы команды; у новой нет `id`. */
export type SavedCommandInput = Omit<SavedCommand, "id"> & { id: string | null };

/** Чем закончилась команда. */
export type CommandOutcome =
  /** Сама; `background` — сколько процессов она оставила работать. */
  | { status: "finished"; exitCode: number; background: number }
  /** Остановлена пользователем; `remains` — не вся. */
  | { status: "stopped"; remains: boolean }
  /** Связь потеряна: могла и закончиться, и работать дальше. */
  | { status: "unknown" };

/** Законченный запуск: исход, конец вывода и сколько байт перед ним отброшено. */
export interface CommandRun {
  outcome: CommandOutcome;
  output: string;
  dropped: number;
}

/** Порция вывода идущей команды; `skipped` — сколько байт перед ней пропущено. */
export interface CommandOutput {
  operationId: string;
  text: string;
  skipped: number;
}

/** Почему команда не сохранена или не запускалась. */
export type CommandReason = "empty" | "tooLong" | "badText" | "needsRoot" | "passwordMissing" | "passwordRejected" | "noSetsid" | "notStarted";

/** Поле формы команды. */
export type CommandField = "name" | "command";

/** Отказ сохранить или запустить команду. */
export interface CommandFailure {
  kind: "commandFailed";
  reason: CommandReason;
  /** Поле, которое надо исправить; `null`, если дело не в форме. */
  field: CommandField | null;
  /** Сообщение сервера как есть; пусто, если его нет. */
  detail: string;
}

/** Вид переводов строки в файле; редактор всегда работает с LF. */
export type LineEnding = "lf" | "crlf";

/** Файл с сервера, открытый в редакторе; `sha256` обозначает прочитанную версию. */
export interface RemoteFileContent {
  content: string;
  sha256: string;
  lineEnding: LineEnding;
}

/** Почему запись отклонена до того, как файл был затронут; назначается по коду выхода скрипта записи. */
export type WriteRefusal = "missingProgram" | "uploadIncomplete" | "backupFailed" | "notWritten" | "scriptRejected";

/** Что произошло с файлом, который приложение пыталось записать. */
export type RemoteWriteResult =
  | { status: "saved"; sha256: string; inPlace: boolean }
  | { status: "changed"; current: string | null }
  | { status: "refused"; reason: WriteRefusal; message: string }
  | { status: "restored"; backup: string }
  | { status: "damaged"; backup: string }
  | { status: "unknown"; message: string };

/** Результат изменения crontab пользователя. */
export interface CronWriteResult {
  /** `changed`: crontab изменился на сервере; `gone`: задачи в прежнем виде больше нет. В обоих случаях ничего не записано. */
  status: "done" | "changed" | "gone";
}

/** Открытая вкладка: сервер и раздел, на котором её оставили. */
export interface WorkspaceTab {
  serverId: string;
  section: string;
}

/** Открытые вкладки по порядку и та, что выбрана. */
export interface WorkspaceState {
  tabs: WorkspaceTab[];
  activeServerId: string | null;
}

/** Язык интерфейса. */
export type Language = "ru" | "en";

/** Тема оформления; `system` повторяет тему операционной системы. */
export type Theme = "light" | "dark" | "system";

/** Настройки вида. `null` значит, что пользователь ничего не выбирал. */
export interface AppSettings {
  language: Language | null;
  theme: Theme | null;
  /** Масштаб окна в процентах. */
  scale: number | null;
  sidebarCollapsed: boolean | null;
  /** Раскрытые группы в дереве разделов. */
  expandedGroups: string[] | null;
  /** Высота нижней панели, точек. */
  dockHeight: number | null;
  /** Через сколько минут простоя запереть хранилище паролей; 0 — никогда, `null` — не выбирали. */
  vaultLockMinutes: number | null;
  /** Проверять ли серверы, когда окна не видно; `null` — не выбирали, и они проверяются. */
  watchWhileHidden: boolean | null;
}

/** Почему приложение не смогло открыть свои данные при запуске. */
export type StartupError =
  | { kind: "databaseTooNew"; path: string }
  | { kind: "databaseUnreadable" | "credentialsUnreadable" | "dataFolder"; path: string; detail: string };

/** Часть признаков для центра проблем: у каждой свой период и своя причина сбоя. */
export type ProblemPart = "system" | "containers" | "updates";

/**
 * Службы systemd в сбое. `absent` — на сервере нет systemd, `unread` — systemd не
 * ответил, причина его словами.
 */
export type FailedServices = { status: "absent" } | { status: "unread"; detail: string } | { status: "known"; names: string[] };

/** Частые признаки; `null` — сервер этого не сообщил. */
export interface SystemSignals {
  memory: MemoryStats | null;
  /** Средняя нагрузка за пять минут. */
  load: number | null;
  cores: number | null;
  uptimeSeconds: number | null;
  disks: FileSystem[];
  services: FailedServices;
}

/** Контейнер, который не проходит свою проверку или перезапускается по кругу. */
export interface TroubledContainer { name: string; trouble: "unhealthy" | "restarting" }

/**
 * Признаки контейнеров. `absent` — нет ни Docker, ни Podman; `needsRoot` — среда
 * доступна только root, а проверка по расписанию его не использует. `complete` —
 * проверены ли все контейнеры.
 */
export type ContainerSignals =
  | { status: "absent" | "needsRoot" }
  | { status: "failed"; detail: string }
  | { status: "known"; troubled: TroubledContainer[]; complete: boolean };

/** Редкие признаки: те же поля, что у `SecurityState`. */
export type UpdateSignals = Pick<SecurityState, "manager" | "managerName" | "updates" | "reboot" | "now">;

/** Ответ на вопрос об одной части признаков. */
export type ProblemSignals =
  | ({ part: "system" } & SystemSignals)
  | ({ part: "containers" } & ContainerSignals)
  | ({ part: "updates" } & UpdateSignals);

/** Насколько проблема серьёзна: сведения, внимание, критично. */
export type ProblemLevel = "notice" | "attention" | "critical";

/** Проблема, которую пользователь скрыл, и уровень, который она тогда имела. */
export interface HiddenProblem { serverId: string; problem: string; level: ProblemLevel }

/** Чем закончилось то, о чём сообщение: ещё есть, закончилось на глазах, закончилось без проверок, неизвестно. */
export type MessageOutcome = "going" | "ended" | "endedUnseen" | "unknown";

/** Сообщение о сервере, как оно лежит в базе. Время — `Date.now()`. */
export interface ServerMessage {
  /** Номер выбирает интерфейс, поэтому повторная запись второй не создаёт. */
  id: string;
  /** `null` — сообщение обо всех серверах сразу. */
  serverId: string | null;
  /** О чём оно: ключ проблемы (`disk:/var`) или потеря связи. */
  topic: string;
  /** Самый тяжёлый уровень за всё время. */
  level: ProblemLevel;
  /** Факт, из которого строятся слова; бэкенд его не толкует. */
  fact: unknown;
  startedAt: number;
  /** Когда было что сказать последний раз: началось, повторилось, стало тяжелее. По нему список упорядочен. */
  raisedAt: number;
  /** Когда проблему последний раз видели. */
  checkedAt: number;
  endedAt: number | null;
  outcome: MessageOutcome;
  /** Сколько раз это случилось. */
  times: number;
  seen: boolean;
}

/** Самый заполненный диск в сводке сервера. */
export interface SummaryDisk { mount: string; percent: number }

/** Последнее известное о состоянии сервера; `null` — сервер этого не сообщил. */
export interface ServerSummary {
  /** Когда получено, `Date.now()`. */
  readAt: number;
  memoryPercent: number | null;
  disk: SummaryDisk | null;
  /** Средняя нагрузка за пять минут. */
  load: number | null;
  cores: number | null;
  /** Сколько проблем было показано; сведения и скрытое не считаются. */
  problems: number;
  /** Уровень самой тяжёлой из них; `null` — проблем не было. */
  level: ProblemLevel | null;
}

/** Сводка и сервер, которому она принадлежит. */
export interface SavedSummary { serverId: string; summary: ServerSummary }

/** Куда подключались, когда получили сводку: за другим адресом может быть другая машина. */
export interface SummaryAddress { host: string; port: number; jumpHostId: string | null }

/** Часть описи сервера: каждая читается отдельно и помнит своё время. */
export type InventoryPart = "system" | "containers" | "services" | "ports" | "sites";

/** Контейнер в описи. Переменных окружения и меток здесь нет. */
export interface InventoryContainer {
  name: string;
  image: string;
  state: ContainerState;
  project: string | null;
  /** Имена сайтов из правил Traefik в его метках. */
  sites: string[];
}

/** Служба systemd в описи: работает, упала или запустится вместе с сервером. */
export interface InventoryService {
  name: string;
  active: ActiveState;
  autostart: Autostart | null;
}

/** Открытый порт в описи. Чьё он, известно не всегда. */
export interface InventoryPort {
  port: number;
  protocol: SocketProtocol;
  address: string;
  program: string | null;
  unit: string | null;
  /** Порт держит контейнер. */
  engine: "docker" | "podman" | null;
  /** Когда узнали программу, если это было раньше самого порта. */
  programReadAt: number | null;
}

/** Имя сайта и чьи настройки его называют. Ведёт ли имя на этот сервер, не проверяется. */
export interface InventorySite {
  name: string;
  server: "nginx" | "apache";
}

/** Содержимое части описи. `items: null` — на сервере нет контейнеров или systemd совсем. */
export type InventoryContent =
  | { part: "system"; distro: string | null; architecture: string | null }
  | { part: "containers"; items: InventoryContainer[] | null }
  | { part: "services"; items: InventoryService[] | null }
  | { part: "ports"; items: InventoryPort[] }
  | { part: "sites"; items: InventorySite[]; servers: InventorySite["server"][]; unreadFiles: number };

/** Почему часть описи не прочитана. */
export type InventoryGap = "needsRoot" | "passwordMissing" | "passwordRejected" | "failed";

/** Часть описи сервера: последнее известное и последняя неудача после него. */
export interface InventoryRecord {
  serverId: string;
  part: InventoryPart;
  /** Когда прочитана, `Date.now()`; `null` — ни разу. */
  readAt: number | null;
  /** Прочитана от root по просьбе пользователя. */
  asRoot: boolean;
  /** Уместилось и открылось всё. */
  complete: boolean;
  content: InventoryContent | null;
  failure: { at: number; gap: InventoryGap; detail: string } | null;
}

/** Причина неудачного подключения внутри итога визита. */
export type VisitFailure = Omit<ConnectionFailure, "kind">;

/** Чем закончился визит обхода. Вопросов визит не задаёт: то, что решает пользователь, — тоже итог. */
export type VisitOutcome =
  | { outcome: "read"; records: InventoryRecord[] }
  /** Ключ этого или промежуточного сервера незнаком или изменился. */
  | { outcome: "hostKey"; serverId: string; changed: boolean }
  | { outcome: "vaultLocked" }
  /** Этот или промежуточный сервер отклонил вход раньше; новой попытки не было. */
  | { outcome: "rejectedBefore"; serverId: string }
  | { outcome: "failed"; failure: VisitFailure }
  /** Соединение, открытое пользователем, пропало; заново обход не входил. */
  | { outcome: "disconnected" }
  | { outcome: "broken"; detail: string };

/** Последний визит, который не удался. */
export interface VisitRecord {
  serverId: string;
  /** `Date.now()`. */
  at: number;
  outcome: VisitOutcome;
}

/** Что известно о визите до обхода. */
export interface VisitPlan {
  serverId: string;
  /** Сервер и его промежуточные, от него к этому компьютеру. */
  way: string[];
  /** Пользователь к нему подключён: входить не нужно. */
  open: boolean;
  /** Вход на него или на промежуточный подписывает агент. */
  agent: boolean;
  /** Кто из них отклонил вход в прошлый раз. */
  rejectedBy: string | null;
}
