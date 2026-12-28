/**
 * Очередь операций на серверах: какая команда чтение, а какая действие, что
 * выполняется сразу и что ждёт, чем операция закончилась.
 *
 * Здесь только правила. Кто на самом деле вызывает команду и отменяет её,
 * очереди сообщают при создании, поэтому правила проверяются без окна и без
 * бэкенда. С Tauri их связывает `shared/api/operations.ts`.
 */

/**
 * Вид команды к серверу.
 *
 * - `read` ничего не меняет на сервере. Выполняется сразу и отменяется, когда
 *   его результат больше не нужен.
 * - `action` меняет сервер. Автоматически не отменяется никогда; действия
 *   одного сервера идут по одному.
 * - `long` — действие, которое может идти минутами. У бэкенда для него
 *   отдельное соединение, у интерфейса отдельная очередь.
 */
export type OperationKind = "read" | "action" | "long";

/**
 * Вид каждой команды к серверу. Новая команда обязана получить здесь строку:
 * по этой таблице проверяются подписи в словарях и на старых экранах, и без
 * строки сборка не пройдёт. Сомневаешься — `action`: лишний раз не отменить
 * чтение дешевле, чем оборвать действие.
 *
 * Сюда попадает только команда, которая сама обращается к серверу, называет
 * его в аргументах и ждёт ответа. Запуск туннеля сюда не входит: бэкенд сразу
 * отвечает и подключается в фоне, так что ждать и отменять у такой операции
 * было бы нечего.
 */
export const operationKinds = {
  connect_server: "read",
  get_overview: "read",
  list_processes: "read",
  read_process: "read",
  signal_process: "action",
  list_services: "read",
  read_service: "read",
  run_service_action: "long",
  list_containers: "read",
  read_container_load: "read",
  read_container: "read",
  list_images: "read",
  list_volumes: "read",
  list_networks: "read",
  inspect_resource: "read",
  run_container_action: "long",
  create_container: "long",
  pull_image: "long",
  create_container_resource: "long",
  remove_container_resource: "long",
  container_exec: "read",
  get_log_files: "read",
  // Чтение: отмена бросает вход, а начатое слежение закрывает его вкладка.
  start_log_stream: "read",
  read_sockets: "read",
  read_socket_owners: "read",
  list_remote_folder: "read",
  create_remote_folder: "action",
  create_remote_file: "action",
  rename_remote_path: "action",
  delete_remote_paths: "long",
  change_remote_access: "action",
  read_remote_file: "read",
  write_remote_file: "action",
  upload_path: "long",
  download_path: "long",
  list_file_systems: "read",
  // На сервере ничего не меняют, но идут минутами: им нужно второе соединение.
  measure_folder: "long",
  get_container_disk_usage: "long",
  start_terminal: "read",
  // На сервере ничего не меняет, а отмена бросает вход: как и подключение.
  start_tunnel: "read",
  list_cron_jobs: "read",
  save_cron_job: "action",
  run_cron_action: "action",
  read_packages: "read",
  search_packages: "read",
  read_package: "read",
  plan_package_change: "read",
  check_package_change: "read",
  refresh_package_lists: "long",
  run_package_change: "long",
  read_accounts: "read",
  read_account_logins: "read",
  create_account: "action",
  plan_account_removal: "read",
  remove_account: "long",
  set_account_lock: "action",
  set_account_password: "action",
  set_account_shell: "action",
  change_account_groups: "action",
  create_account_group: "action",
  delete_account_group: "action",
  list_compose_projects: "read",
  find_compose_files: "read",
  read_compose_project: "read",
  run_compose_action: "long",
  firewall_enable_plan: "read",
  read_firewall: "read",
  add_firewall_rule: "action",
  remove_firewall_rule: "action",
  enable_firewall: "action",
  disable_firewall: "action",
  list_authorized_keys: "read",
  read_key_settings: "read",
  add_authorized_key: "action",
  remove_authorized_key: "action",
  switch_to_key: "action",
  get_security_state: "read",
  read_problem_signals: "read",
  read_inventory_part: "read",
  visit_server: "read",
  get_outdated_programs: "read",
  set_auto_updates: "action",
  get_power_state: "read",
  check_access_after_reboot: "read",
  change_power: "action",
  cancel_power: "action",
  probe_boot: "read",
  // Ничего не меняет, но у Docker на большом сервере идёт минутами.
  get_cleanup_sizes: "long",
  run_cleanup: "long",
  run_saved_command: "long",
} as const satisfies Record<string, OperationKind>;

/** Команда к серверу, которая ведётся как операция. */
export type RemoteCommand = keyof typeof operationKinds;

/** Отличает команды к серверу от местных, которые операциями не считаются. */
export function isRemoteCommand(command: string): command is RemoteCommand {
  return Object.hasOwn(operationKinds, command);
}

/**
 * Действия, о которых бэкенд знает, началась ли замена на сервере. Его ответ
 * «отменено» на такую команду значит, что на сервере ничего не изменилось. У
 * остальных действий тот же ответ значит лишь, что команду прервали. Загрузки
 * здесь нет намеренно: у прерванной загрузки папки часть файлов уже на сервере.
 */
const commitTracked: ReadonlySet<string> = new Set<RemoteCommand>([
  "delete_remote_paths",
  "change_remote_access",
  "write_remote_file",
  "add_authorized_key",
  "remove_authorized_key",
  "switch_to_key",
  "save_cron_job",
  "run_cron_action",
  "add_firewall_rule",
  "remove_firewall_rule",
  "enable_firewall",
  "disable_firewall",
  "create_account",
  "remove_account",
  "set_account_lock",
  "set_account_password",
  "set_account_shell",
  "change_account_groups",
  "create_account_group",
  "delete_account_group",
  "run_package_change",
  "run_saved_command",
  "measure_folder",
  "get_container_disk_usage",
  "change_power",
  "cancel_power",
  "get_cleanup_sizes",
  "run_cleanup",
  "set_auto_updates",
]);

/** Аргументы команды в том виде, в каком их получает бэкенд. */
export type CommandArguments = Record<string, unknown>;

/**
 * Вид команды. Команда, которой нет в таблице, считается действием.
 */
export function kindOf(command: string): OperationKind {
  return isRemoteCommand(command) ? operationKinds[command] : "action";
}

/** Сервер, к которому обращается команда: из её аргументов. */
export function serverOf(args?: CommandArguments): string | undefined {
  if (typeof args?.serverId === "string") return args.serverId;
  const request = args?.request;
  if (typeof request !== "object" || request === null || !("serverId" in request)) return undefined;
  return typeof request.serverId === "string" ? request.serverId : undefined;
}

/**
 * Операцию отменили или вытеснили до того, как её результат понадобился.
 * Показывать ошибку незачем: у действия итог уже записан в список.
 */
export class OperationCancelledError extends Error {
  /**
   * Чем закончилось действие; у чтения итога нет. Экрану это нужно, чтобы
   * перечитать данные после `interrupted`: команда могла успеть выполниться.
   */
  readonly outcome?: Outcome;

  constructor(outcome?: Outcome) {
    super("Operation cancelled");
    this.name = "OperationCancelledError";
    this.outcome = outcome;
  }
}

/** Бэкенд сам сообщил об отмене. Признак — тип ошибки, а не её текст: в текст попадает вывод сервера. */
export function isBackendCancellation(error: unknown): boolean {
  return typeof error === "object" && error !== null && "kind" in error && error.kind === "cancelled";
}

/** Ход передачи файлов. */
export interface TransferAmount {
  completedBytes: number;
  totalBytes: number;
  completedFiles: number;
  totalFiles: number;
}

/** Операция, которая ждёт или выполняется. */
export interface Operation {
  id: string;
  command: string;
  kind: OperationKind;
  serverId?: string;
  /** Над чем операция, если это не видно из команды: имя передаваемого файла. */
  subject?: string;
  /** Ячейка чтения, если вызывающий её назвал. */
  slot?: string;
  state: "queued" | "running";
  /** Когда пользователь её начал, `Date.now()`. */
  createdAt: number;
  /** Когда она ушла на сервер. */
  startedAt?: number;
  /** Пользователь попросил отменить, ответа сервера ещё нет. */
  cancelling: boolean;
  /**
   * Экран сам обновляет показанное, пользователь этого чтения не просил.
   * Очередь обращается с ним как с любым чтением; разница только в показе.
   */
  background?: boolean;
  /** Ход передачи; у остальных операций его нет. */
  amount?: TransferAmount;
}

/**
 * Чем закончилось действие.
 *
 * - `done` — команда вернула результат.
 * - `failed` — команда вернула ошибку.
 * - `notStarted` — операцию убрали из очереди, на сервер она не уходила.
 * - `cancelled` — сервер подтвердил, что ничего не изменено.
 * - `interrupted` — команду прервали, и она могла успеть выполниться.
 */
export type Outcome = "done" | "failed" | "notStarted" | "cancelled" | "interrupted";

/** Итог действия или сообщение о нём, которое остаётся в списке. */
export interface OperationResult {
  id: string;
  /** Команда; у сообщения, составленного экраном, её нет. */
  command?: string;
  serverId?: string;
  subject?: string;
  outcome: Outcome;
  /** Текст ошибки или сообщение экрана. */
  message?: string;
  /** Итог назвал экран (`RunOptions.judge`): всё сказано в `message`. */
  judged?: boolean;
  finishedAt: number;
  /** Пользователь открывал список после этого итога. Спокойный итог считается виденным сразу. */
  seen: boolean;
}

/** Состояние очереди для показа. Массивы каждый раз новые. */
export interface OperationsView {
  /** Операции в том порядке, в каком их начал пользователь. */
  active: readonly Operation[];
  /** Итоги, новые в начале. */
  results: readonly OperationResult[];
}

/** Чем назвать действие, которое ответило, но не обычным успехом. */
export interface Judgement {
  outcome: Outcome;
  /** Весь смысл итога словами экрана. */
  message: string;
}

/** Что вызывающий сообщает об операции; `T` — её ответ. */
export interface RunOptions<T = unknown> {
  /** Идентификатор, если он нужен вызывающему до ответа: по нему приходят события. */
  id?: string;
  /**
   * Называет итог действия по его ответу; `null` — обычное «выполнено». Нужна
   * действию, у которого ответ без ошибки ещё не успех.
   */
  judge?: (answer: T) => Judgement | null;
  /**
   * Ячейка чтения: новое чтение в той же ячейке отменяет прежнее. Экран
   * называет так место, куда попадёт результат. У действий не используется.
   */
  slot?: string;
  /** Над чем операция; показывается в списке. */
  subject?: string;
  /**
   * Чтение, которым экран обновляет показанное по расписанию. Строка операций
   * не показывает его, пока оно короткое: иначе она мигала бы при каждом
   * обновлении. В списке операций оно видно всегда. Только для чтений.
   */
  background?: boolean;
  /**
   * Ошибки, которые вызывающий превратит в вопрос пользователю (например,
   * «такие файлы уже есть»). Неудачным итогом они не считаются.
   */
  expects?: (error: unknown) => boolean;
}

/** Что очереди нужно от внешнего мира. */
export interface QueueDependencies {
  /**
   * Выполняет команду на сервере; вызывается, когда подошла очередь операции.
   * `wanted` отвечает, нужен ли ещё результат: вытесненному чтению и
   * отменяемому действию не о чем спрашивать пользователя.
   */
  execute: <T>(command: string, args: CommandArguments, serverId: string | undefined, wanted: () => boolean) => Promise<T>;
  /** Просит бэкенд отменить идущую операцию. */
  requestCancel: (operationId: string) => void;
  /** Текст ошибки для списка. */
  describe: (error: unknown) => string;
  /** Вызывается после каждого изменения состояния. */
  changed: () => void;
  now: () => number;
  newId: () => string;
}

/**
 * Итог, который не требует внимания: всё выполнено или точно ничего не
 * изменено. Таких хранится немного, и в строке операций они не отмечаются.
 */
export function isQuiet(outcome: Outcome): boolean {
  return outcome === "done" || outcome === "cancelled";
}

/** Сколько спокойных итогов хранится. Остальные итоги хранятся, пока их не закроют. */
export const keptQuietResults = 20;

/** Ответ бэкенда: функция, которая отдаёт его вызывающему, и итог словами экрана. */
interface Delivery {
  deliver: () => void;
  judgement: Judgement | null;
}

/** Операция вместе с тем, что нужно для её запуска и ответа вызывающему. */
interface Entry {
  operation: Operation;
  expects?: (error: unknown) => boolean;
  /** Чтение вытеснено или отменено: его ответ никому не нужен. */
  dropped: boolean;
  /** Вызывает команду. Тип ответа знает только `run`, поэтому ответ уже разобран. */
  call: () => Promise<Delivery>;
  reject: (error: unknown) => void;
}

/** Очередь операций. */
export interface OperationQueue {
  /**
   * Начинает операцию. Обещание чтения, которое вытеснили или отменили, сразу
   * отклоняется `OperationCancelledError`. Обещание действия завершается
   * настоящим ответом бэкенда; `OperationCancelledError` оно получает, только
   * если действие убрали из очереди или бэкенд сам ответил «отменено».
   */
  run: <T>(command: string, args?: CommandArguments, options?: RunOptions<T>) => Promise<T>;
  /** Отменяет операцию: ожидающую убирает, идущую просит отменить у бэкенда. */
  cancel: (operationId: string) => void;
  /** Отменяет идущее чтение ячейки; с идентификатором — только если оно всё ещё то самое. */
  cancelSlot: (slot: string, operationId?: string) => void;
  /** Убирает ожидающие операции сервера: подключение к нему закрыто. Идущие доходят до конца. */
  dropQueued: (serverId: string) => void;
  /** Записывает ход передачи. */
  progress: (operationId: string, amount: TransferAmount) => void;
  /** Добавляет в итоги сообщение, составленное экраном. */
  report: (note: { serverId?: string; message: string; failed: boolean }) => void;
  /** Убирает итог из списка. */
  dismiss: (resultId: string) => void;
  /** Убирает все итоги. */
  dismissAll: () => void;
  /**
   * Эта ошибка уже записана в итоги как неудача действия. Экран, который
   * сообщает об исходе сам, по ней узнаёт, что второе сообщение не нужно.
   */
  recorded: (error: unknown) => boolean;
  /**
   * Сервер действия, неудачей которого записана эта ошибка. Экран другого
   * сервера по нему узнаёт, что ошибка не его: она уже стоит в списке операций
   * под именем своего сервера. `undefined` — ошибка не записана или действие
   * не обращалось к серверу.
   */
  recordedServer: (error: unknown) => string | undefined;
  /** Пользователь открыл список: отметка о новых итогах больше не нужна. */
  markSeen: () => void;
  view: () => OperationsView;
}

/** Создаёт очередь. */
export function createOperationQueue(dependencies: QueueDependencies): OperationQueue {
  /** Все операции в порядке начала: и идущие, и ожидающие. */
  let entries: Entry[] = [];
  let results: OperationResult[] = [];
  /** Ошибки действий, попавшие в итоги, и сервер каждого действия. */
  const recordedFailures = new WeakMap<object, string | undefined>();

  /** Дорожка операции: действия и долгая работа одного сервера идут по одному; чтения не ждут. */
  function laneOf({ kind, serverId }: Operation): string | null {
    return kind === "read" ? null : `${serverId ?? ""}\n${kind}`;
  }

  /** Добавляет итог и выбрасывает лишние спокойные. */
  function record(result: Omit<OperationResult, "finishedAt" | "seen">): void {
    results = [{ ...result, finishedAt: dependencies.now(), seen: isQuiet(result.outcome) }, ...results];
    const surplus = new Set(results.filter((item) => isQuiet(item.outcome)).slice(keptQuietResults).map((item) => item.id));
    if (surplus.size) results = results.filter((item) => !surplus.has(item.id));
  }

  /** Итог действия; чтения итогов не оставляют. */
  function recordOutcome({ operation }: Entry, outcome: Outcome, message?: string, judged = false): void {
    if (operation.kind === "read") return;
    record({ id: operation.id, command: operation.command, serverId: operation.serverId, subject: operation.subject, outcome, message, ...(judged ? { judged } : {}) });
  }

  /** Убирает операцию из списка и запускает следующую на её дорожке. */
  function leave(entry: Entry): void {
    entries = entries.filter((item) => item !== entry);
    const lane = laneOf(entry.operation);
    const next = lane === null ? undefined : entries.find((item) => item.operation.state === "queued" && laneOf(item.operation) === lane);
    if (next) start(next);
  }

  /** Отправляет операцию на сервер. */
  function start(entry: Entry): void {
    const { operation } = entry;
    operation.state = "running";
    operation.startedAt = dependencies.now();
    void entry.call().then(
      (delivery) => { finish(entry, delivery); },
      (error: unknown) => { finish(entry, { error }); },
    );
  }

  /** Разбирает ответ бэкенда. */
  function finish(entry: Entry, answer: Delivery | { error: unknown }): void {
    const { operation } = entry;
    if (operation.kind === "read") {
      // Вытесненное или отменённое чтение из списка уже убрано, и вызывающий об этом знает.
      if (entry.dropped) return;
      leave(entry);
      if ("error" in answer) entry.reject(answer.error);
      else answer.deliver();
    } else if (!("error" in answer)) {
      const { judgement } = answer;
      if (judgement) recordOutcome(entry, judgement.outcome, judgement.message, true);
      else recordOutcome(entry, "done");
      leave(entry);
      answer.deliver();
    } else if (isBackendCancellation(answer.error) || answer.error instanceof OperationCancelledError) {
      // Вторая причина — пользователь отказался отвечать на вопрос о пароле или ключе: команда до сервера не дошла.
      const refused = answer.error instanceof OperationCancelledError;
      const outcome = refused || commitTracked.has(operation.command) ? "cancelled" : "interrupted";
      recordOutcome(entry, outcome);
      leave(entry);
      entry.reject(new OperationCancelledError(outcome));
    } else {
      if (!entry.expects?.(answer.error)) {
        recordOutcome(entry, "failed", dependencies.describe(answer.error));
        if (typeof answer.error === "object" && answer.error !== null) recordedFailures.set(answer.error, operation.serverId);
      }
      leave(entry);
      entry.reject(answer.error);
    }
    dependencies.changed();
  }

  /**
   * Снимает чтение: из списка оно пропадает сразу, и вызывающий узнаёт об этом
   * сразу. Ждать ответа бэкенда нельзя: зависший сервер ответит через десятки
   * секунд, и всё это время экран считал бы, что чтение идёт.
   */
  function dropRead(entry: Entry): void {
    entry.dropped = true;
    entries = entries.filter((item) => item !== entry);
    dependencies.requestCancel(entry.operation.id);
    entry.reject(new OperationCancelledError());
  }

  /** Убирает операцию, которая ещё не ушла на сервер. */
  function removeQueued(entry: Entry, keepResult: boolean): void {
    entries = entries.filter((item) => item !== entry);
    if (keepResult) recordOutcome(entry, "notStarted");
    entry.reject(new OperationCancelledError("notStarted"));
  }

  return {
    run<T>(command: string, args: CommandArguments = {}, options: RunOptions<T> = {}): Promise<T> {
      const kind = kindOf(command);
      const operation: Operation = {
        id: options.id ?? dependencies.newId(),
        command,
        kind,
        serverId: serverOf(args),
        subject: options.subject,
        slot: kind === "read" ? options.slot : undefined,
        state: "queued",
        createdAt: dependencies.now(),
        cancelling: false,
        // Действие фоновым не бывает: о нём пользователь должен знать сразу.
        ...(kind === "read" && options.background ? { background: true } : {}),
      };
      return new Promise<T>((resolve, reject) => {
        const entry: Entry = {
          operation,
          expects: options.expects,
          dropped: false,
          call: () => dependencies
            .execute<T>(command, { ...args, operationId: operation.id }, operation.serverId, () => !entry.dropped && !operation.cancelling)
            .then((value) => ({ deliver: () => { resolve(value); }, judgement: options.judge?.(value) ?? null })),
          reject,
        };
        const lane = laneOf(operation);
        if (operation.slot !== undefined) for (const earlier of entries.filter((item) => item.operation.slot === operation.slot)) dropRead(earlier);
        const busy = lane !== null && entries.some((item) => laneOf(item.operation) === lane);
        entries.push(entry);
        if (!busy) start(entry);
        dependencies.changed();
      });
    },

    cancel(operationId) {
      const entry = entries.find((item) => item.operation.id === operationId);
      if (!entry) return;
      if (entry.operation.state === "queued") removeQueued(entry, false);
      else if (entry.operation.kind === "read") dropRead(entry);
      else if (!entry.operation.cancelling) {
        entry.operation.cancelling = true;
        dependencies.requestCancel(operationId);
      }
      dependencies.changed();
    },

    cancelSlot(slot, operationId) {
      const running = entries.filter((item) => item.operation.slot === slot && (operationId === undefined || item.operation.id === operationId));
      if (!running.length) return;
      for (const entry of running) dropRead(entry);
      dependencies.changed();
    },

    dropQueued(serverId) {
      const queued = entries.filter((item) => item.operation.serverId === serverId && item.operation.state === "queued");
      if (!queued.length) return;
      for (const entry of queued) removeQueued(entry, true);
      dependencies.changed();
    },

    progress(operationId, amount) {
      const entry = entries.find((item) => item.operation.id === operationId);
      if (!entry) return;
      entry.operation.amount = amount;
      dependencies.changed();
    },

    report({ serverId, message, failed }) {
      record({ id: dependencies.newId(), serverId, outcome: failed ? "failed" : "done", message });
      dependencies.changed();
    },

    dismiss(resultId) {
      results = results.filter((item) => item.id !== resultId);
      dependencies.changed();
    },

    dismissAll() {
      results = [];
      dependencies.changed();
    },

    markSeen() {
      if (results.every((item) => item.seen)) return;
      results = results.map((item) => (item.seen ? item : { ...item, seen: true }));
      dependencies.changed();
    },

    recorded: (error) => typeof error === "object" && error !== null && recordedFailures.has(error),

    recordedServer: (error) => (typeof error === "object" && error !== null ? recordedFailures.get(error) : undefined),

    view: () => ({ active: entries.map(({ operation }) => ({ ...operation })), results }),
  };
}
