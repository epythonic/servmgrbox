/**
 * Вызов команд бэкенда из старых экранов. Следит, чтобы на сервере шла одна
 * операция за раз, отличает отмену от ошибки и повторяет команду после того,
 * как пользователь ввёл мастер-пароль или ответил на вопрос о ключе сервера.
 */
import { invoke } from "@tauri-apps/api/core";
import type { ActiveOperation, HostKeyMismatch, HostKeyUnknown } from "./types";

/** Операцию отменил пользователь или сменила другая: показывать нечего. */
export class OperationCancelledError extends Error {
  constructor() {
    super("Operation cancelled");
    this.name = "OperationCancelledError";
  }
}

/** Операции на сервере и их подписи на старых экранах. */
export const remoteOperationLabels = {
  connect_server: "Connecting securely to your server…",
  get_dashboard: "Updating the overview…",
  get_processes: "Reading the process list…",
  signal_process: "Applying the process action…",
  get_services: "Reading system services…",
  get_service_details: "Inspecting the service…",
  service_action: "Applying the service action…",
  get_docker: "Checking the container runtime…",
  docker_action: "Applying the Docker action…",
  container_exec: "Preparing the container shell…",
  docker_inspect: "Inspecting the Docker resource…",
  docker_pull: "Pulling the image on the server…",
  docker_create: "Creating the container…",
  get_logs: "Fetching the latest logs…",
  get_log_files: "Discovering log files…",
  get_ports: "Reading network connections…",
  list_remote_files: "Browsing the remote folder…",
  read_remote_file: "Opening the remote file…",
  write_remote_file: "Saving the remote file…",
  remote_file_action: "Updating the remote files…",
  upload_path: "Uploading to the server…",
  download_path: "Downloading from the server…",
  start_terminal: "Opening an interactive shell…",
  get_cron_jobs: "Reading cron schedules…",
  save_cron_job: "Saving the cron job…",
  cron_action: "Updating the cron job…",
  get_packages: "Reading APT packages…",
  get_package_details: "Reading package details…",
  package_action: "Running the package operation…",
  get_accounts: "Reading users and groups…",
  create_user: "Creating the Linux user…",
  account_delete_plan: "Reading the account…",
  delete_account: "Deleting the account…",
  set_account_groups: "Changing the groups…",
  account_action: "Updating the account…",
  reset_user_password: "Resetting the password…",
  get_compose_projects: "Loading Compose projects…",
  compose_action: "Running the Compose operation…",
  get_firewall: "Reading firewall rules…",
  firewall_enable_plan: "Checking the firewall and the SSH port…",
  firewall_action: "Updating the firewall…",
  get_authorized_keys: "Reading authorized SSH keys…",
  authorized_key_action: "Updating authorized SSH keys…",
  get_security_snapshot: "Checking updates and security status…",
  run_quick_action: "Running the server action…",
  run_saved_command: "Running the saved command…",
  start_tunnel: "Starting the SSH tunnel…",
} as const;

/** Команда, которая обращается к серверу и видна в строке операций. */
export type RemoteCommand = keyof typeof remoteOperationLabels;

/** Отличает такие команды от местных. */
function isRemoteCommand(command: string): command is RemoteCommand {
  return Object.hasOwn(remoteOperationLabels, command);
}

/**
 * Команды, которые меняют что-то на сервере необратимо. Их результат всегда
 * возвращается вызывающему, даже если пользователь нажал отмену или начал
 * другую операцию: после начала замены бэкенд доводит её до конца, и
 * интерфейс обязан показать, чем она закончилась. «Отменено» для них
 * означает только одно: бэкенд сам ответил, что ничего не записал.
 */
const committingCommands: ReadonlySet<string> = new Set([
  "write_remote_file",
  "upload_path",
  "authorized_key_action",
  "save_cron_job",
  "cron_action",
  "firewall_action",
  "delete_account",
  "set_account_groups",
  "account_action",
]);

/** Ошибка бэкенда: `AppError` с типом в `kind` и данными, которые зависят от типа. */
interface StructuredError {
  kind?: string;
  message?: string;
  host?: unknown;
  port?: unknown;
  keyType?: unknown;
  oldFingerprints?: unknown;
  newFingerprint?: unknown;
  fingerprint?: unknown;
}

/** Читает ошибку как ответ бэкенда; `null`, если это не объект. */
function asStructured(error: unknown): StructuredError | null {
  return error !== null && typeof error === "object" ? (error as StructuredError) : null;
}

/** Текст ошибки для показа пользователю. */
export function errorText(error: unknown): string {
  const structured = asStructured(error);
  if (structured && typeof structured.message === "string") return structured.message;
  if (structured && typeof structured.kind === "string") {
    return `servmgrbox received an invalid ${structured.kind} error response.`;
  }
  return String(error instanceof Error ? error.message : error ?? "Something went wrong");
}

/** Сервер, к которому обращается команда: из её аргументов. */
function operationServerId(args?: Record<string, unknown>): string | undefined {
  if (typeof args?.serverId === "string") return args.serverId;
  const request = args?.request;
  return request && typeof request === "object" && typeof (request as { serverId?: unknown }).serverId === "string"
    ? (request as { serverId: string }).serverId
    : undefined;
}

/**
 * Бэкенд сам сообщил об отмене, то есть на сервере ничего не изменилось.
 * Признак — тип ошибки, а не её текст: в текст попадает вывод сервера.
 */
function isBackendCancellation(error: unknown): boolean {
  return asStructured(error)?.kind === "cancelled";
}

/** Бэкенду нужен мастер-пароль, чтобы прочитать сохранённые пароли. */
function isCredentialError(error: unknown): boolean {
  const kind = asStructured(error)?.kind;
  return kind === "masterPasswordRequired" || kind === "masterPasswordSetupRequired";
}

/** Данные вопроса об изменившемся ключе сервера; `null`, если ошибка не об этом или неполная. */
function hostKeyMismatch(error: unknown): HostKeyMismatch | null {
  const structured = asStructured(error);
  if (structured?.kind !== "hostKeyMismatch") return null;
  if (typeof structured.host !== "string" || typeof structured.port !== "number" || typeof structured.keyType !== "string" || typeof structured.newFingerprint !== "string") return null;
  return {
    host: structured.host,
    port: structured.port,
    keyType: structured.keyType,
    newFingerprint: structured.newFingerprint,
    oldFingerprints: Array.isArray(structured.oldFingerprints)
      ? structured.oldFingerprints.filter((item): item is string => typeof item === "string")
      : [],
  };
}

/** Данные вопроса о незнакомом ключе сервера; `null`, если ошибка не об этом или неполная. */
function hostKeyUnknown(error: unknown): HostKeyUnknown | null {
  const structured = asStructured(error);
  if (structured?.kind !== "hostKeyUnknown") return null;
  if (typeof structured.host !== "string" || typeof structured.port !== "number" || typeof structured.keyType !== "string" || typeof structured.fingerprint !== "string") return null;
  return {
    host: structured.host,
    port: structured.port,
    keyType: structured.keyType,
    fingerprint: structured.fingerprint,
  };
}

/** Что спросить у пользователя перед повтором команды. */
type Recovery =
  | { type: "credentials" }
  | { type: "mismatch"; mismatch: HostKeyMismatch }
  | { type: "unknown"; unknown: HostKeyUnknown }
  | null;

/** Что нужно от пользователя, чтобы повторить команду; null, если повтор не поможет. */
function recoveryFor(error: unknown, retryWithMasterPassword: boolean): Recovery {
  if (retryWithMasterPassword && isCredentialError(error)) return { type: "credentials" };
  const mismatch = hostKeyMismatch(error);
  if (mismatch) return { type: "mismatch", mismatch };
  const unknown = hostKeyUnknown(error);
  if (unknown) return { type: "unknown", unknown };
  return null;
}

/** Что старый экран даёт клиенту команд: текущая операция, перерисовка и вопросы пользователю. */
export interface CommandClientOptions {
  getActiveOperation: () => ActiveOperation | null;
  setActiveOperation: (operation: ActiveOperation | null) => void;
  onRemoteOperationSuccess: (serverId: string) => void;
  render: () => void;
  unlockForCredentialError: (error: unknown) => Promise<void>;
  requestHostKeyDecision: (mismatch: HostKeyMismatch) => Promise<boolean>;
  requestHostKeyTrust: (unknown: HostKeyUnknown) => Promise<boolean>;
}

/** Создаёт клиент команд: `invokeCommand` вызывает команду, `cancelCurrentOperation` отменяет текущую операцию. */
export function createCommandClient(options: CommandClientOptions) {
  /** Отменяет текущую операцию. С идентификатором — только если она всё ещё та самая. */
  const cancelCurrentOperation = (expectedOperationId?: string): void => {
    const operation = options.getActiveOperation();
    if (!operation || (expectedOperationId && operation.id !== expectedOperationId)) return;
    operation.cancelled = true;
    options.setActiveOperation(null);
    void invoke("cancel_operation", { operationId: operation.id }).catch(() => undefined);
    options.render();
  };

  /** Спрашивает то, чего не хватило команде, и повторяет её. Отказ пользователя — отмена. */
  const recoverAndRetry = async <T>(
    command: string,
    args: Record<string, unknown> | undefined,
    error: unknown,
    retryWithMasterPassword: boolean,
    answeredHostKeys: ReadonlySet<string>,
    beforeRetry: () => void,
  ): Promise<T> => {
    const recovery = recoveryFor(error, retryWithMasterPassword);
    if (!recovery) throw error;
    beforeRetry();
    if (recovery.type === "credentials") {
      await options.unlockForCredentialError(error);
      return invokeCommand<T>(command, args, false, answeredHostKeys);
    }
    const serverId = operationServerId(args);
    if (!serverId) throw error;
    // За промежуточным сервером стоит следующий, и у каждого свой ключ, поэтому
    // вопросов может быть несколько. Повторный вопрос о том же ключе значит, что
    // согласие не помогло: спрашивать снова нет смысла.
    const { host, port } = recovery.type === "mismatch" ? recovery.mismatch : recovery.unknown;
    const question = [recovery.type, host, port, recovery.type === "mismatch" ? recovery.mismatch.newFingerprint : recovery.unknown.fingerprint].join(" ");
    if (answeredHostKeys.has(question)) throw new Error(`The host key of ${host}:${port} was saved, but it is still not trusted. Check ~/.ssh/known_hosts.`);
    const answered = new Set([...answeredHostKeys, question]);
    if (recovery.type === "mismatch") {
      if (await options.requestHostKeyDecision(recovery.mismatch)) {
        await invoke("replace_host_key", { serverId, expectedHost: recovery.mismatch.host, expectedPort: recovery.mismatch.port, expectedFingerprint: recovery.mismatch.newFingerprint });
        return invokeCommand<T>(command, args, retryWithMasterPassword, answered);
      }
    } else {
      if (await options.requestHostKeyTrust(recovery.unknown)) {
        await invoke("accept_host_key", { serverId, expectedHost: recovery.unknown.host, expectedPort: recovery.unknown.port, expectedFingerprint: recovery.unknown.fingerprint });
        return invokeCommand<T>(command, args, retryWithMasterPassword, answered);
      }
    }
    throw new OperationCancelledError();
  };

  /**
   * Вызывает команду. Команда к серверу становится текущей операцией и отменяет
   * прежнюю; её ответ, пришедший после отмены, отбрасывается, кроме команд из
   * `committingCommands`.
   */
  const invokeCommand = async <T>(command: string, args?: Record<string, unknown>, retryWithMasterPassword = true, answeredHostKeys: ReadonlySet<string> = new Set()): Promise<T> => {
    if (!isRemoteCommand(command)) {
      try {
        return await invoke<T>(command, args);
      } catch (error) {
        return recoverAndRetry<T>(command, args, error, retryWithMasterPassword, answeredHostKeys, () => undefined);
      }
    }

    cancelCurrentOperation();
    const operation: ActiveOperation = { id: crypto.randomUUID(), command, label: remoteOperationLabels[command], startedAt: Date.now(), serverId: operationServerId(args), cancelled: false };
    options.setActiveOperation(operation);
    options.render();
    const committing = committingCommands.has(command);
    const superseded = (): boolean => operation.cancelled || options.getActiveOperation()?.id !== operation.id;
    try {
      const result = await invoke<T>(command, { ...(args ?? {}), operationId: operation.id });
      if (!committing && superseded()) throw new OperationCancelledError();
      if (operation.serverId) options.onRemoteOperationSuccess(operation.serverId);
      return result;
    } catch (error) {
      if (error instanceof OperationCancelledError) throw error;
      if (committing) {
        // Бэкенд сам сообщил об отмене: значит, на сервере ничего не изменилось.
        if (isBackendCancellation(error)) throw new OperationCancelledError();
        // Любая другая ошибка записи показывается, даже если операцию уже сменила другая.
        if (superseded()) throw error;
      } else if (superseded()) throw new OperationCancelledError();
      return recoverAndRetry<T>(command, args, error, retryWithMasterPassword, answeredHostKeys, () => {
        if (options.getActiveOperation()?.id === operation.id) {
          options.setActiveOperation(null);
          options.render();
        }
      });
    } finally {
      if (options.getActiveOperation()?.id === operation.id) {
        options.setActiveOperation(null);
        options.render();
      }
    }
  };

  return { cancelCurrentOperation, invokeCommand };
}
