/**
 * Вызов команд бэкенда из старых экранов. Сами операции ведёт общий клиент
 * (`shared/api/operations.ts`); здесь только то, что нужно старому окну: одна
 * ячейка чтений на весь экран, подписи загрузки и перерисовка.
 */
import { cancelRead, operations, runLocal, runOperation } from "../shared/api/operations";
import { isRemoteCommand, OperationCancelledError, serverOf, type CommandArguments, type RemoteCommand, type RunOptions } from "../shared/lib/operation-queue";
import type { ActiveOperation } from "./types";

export { OperationCancelledError };

/** Операции на сервере и их подписи на старых экранах. */
export const remoteOperationLabels = {
  connect_server: "Connecting securely to your server…",
  get_overview: "Updating the overview…",
  list_processes: "Reading the processes…",
  read_process: "Reading the process…",
  signal_process: "Applying the process action…",
  list_services: "Reading system services…",
  read_service: "Inspecting the service…",
  run_service_action: "Applying the service action…",
  list_containers: "Reading the containers…",
  read_container_load: "Measuring the containers…",
  read_container: "Inspecting the container…",
  list_images: "Reading the images…",
  list_volumes: "Reading the volumes…",
  list_networks: "Reading the networks…",
  inspect_resource: "Inspecting the resource…",
  run_container_action: "Applying the container action…",
  create_container: "Creating the container…",
  pull_image: "Pulling the image…",
  create_container_resource: "Creating the resource…",
  remove_container_resource: "Removing the resource…",
  container_exec: "Preparing the container shell…",
  get_logs: "Fetching the latest logs…",
  get_log_files: "Discovering log files…",
  list_remote_folder: "Browsing the remote folder…",
  create_remote_folder: "Creating the folder…",
  create_remote_file: "Creating the file…",
  rename_remote_path: "Renaming…",
  delete_remote_paths: "Deleting…",
  change_remote_access: "Changing permissions and owner…",
  read_remote_file: "Opening the remote file…",
  write_remote_file: "Saving the remote file…",
  upload_path: "Uploading to the server…",
  download_path: "Downloading from the server…",
  list_file_systems: "Reading the disks…",
  measure_folder: "Measuring the folder…",
  get_container_disk_usage: "Measuring the containers…",
  start_terminal: "Opening an interactive shell…",
  list_cron_jobs: "Reading cron jobs…",
  save_cron_job: "Saving the cron job…",
  run_cron_action: "Updating the cron job…",
  read_packages: "Reading the packages…",
  search_packages: "Searching for packages…",
  read_package: "Reading package details…",
  plan_package_change: "Planning the package change…",
  check_package_change: "Checking the package change…",
  refresh_package_lists: "Refreshing the package lists…",
  run_package_change: "Changing packages…",
  read_accounts: "Reading users and groups…",
  read_account_logins: "Checking who can sign in…",
  create_account: "Creating the Linux account…",
  plan_account_removal: "Reading the account…",
  remove_account: "Deleting the account…",
  set_account_lock: "Locking or unlocking the account…",
  set_account_password: "Changing the password…",
  set_account_shell: "Changing the shell…",
  change_account_groups: "Changing the groups…",
  create_account_group: "Creating the group…",
  delete_account_group: "Deleting the group…",
  list_compose_projects: "Reading Compose projects…",
  find_compose_files: "Looking for Compose files…",
  read_compose_project: "Reading the files of a Compose project…",
  run_compose_action: "Running a Compose action…",
  firewall_enable_plan: "Checking the firewall and the SSH port…",
  read_firewall: "Reading the firewall…",
  add_firewall_rule: "Adding the firewall rule…",
  remove_firewall_rule: "Removing the firewall rule…",
  enable_firewall: "Enabling the firewall…",
  disable_firewall: "Disabling the firewall…",
  list_authorized_keys: "Reading authorized SSH keys…",
  read_key_settings: "Reading the SSH server settings…",
  add_authorized_key: "Adding the SSH key…",
  remove_authorized_key: "Removing the SSH key…",
  get_security_state: "Checking for security fixes…",
  get_outdated_programs: "Looking for programs with old files…",
  set_auto_updates: "Setting up automatic updates…",
  get_power_state: "Reading the power state…",
  check_access_after_reboot: "Checking the SSH settings…",
  change_power: "Rebooting or shutting down…",
  cancel_power: "Cancelling the plan…",
  probe_boot: "Waiting for the server…",
  get_cleanup_sizes: "Reading the sizes…",
  run_cleanup: "Cleaning up…",
  run_saved_command: "Running the saved command…",
  read_sockets: "Reading ports and connections…",
  read_socket_owners: "Reading the programs of open ports…",
  start_tunnel: "Starting the tunnel…",
} as const satisfies Record<RemoteCommand, string>;

/**
 * Ячейка чтений старого окна. Экран в нём один, поэтому новое чтение значит,
 * что результат прежнего уже некуда показать.
 */
const SCREEN = "legacy-screen";

/** Ошибка бэкенда: `AppError` с типом в `kind` и данными, которые зависят от типа. */
interface StructuredError {
  kind?: string;
  message?: string;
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

/** Что старый экран даёт клиенту команд. */
export interface CommandClientOptions {
  /** Действие прервано и могло успеть выполниться: экран этого сервера должен перечитать данные. */
  onInterrupted: (serverId: string) => void;
  /**
   * Операция началась или закончилась: заголовок загрузки и кнопки экрана
   * зависят от неё. `serverId` — сервер операции; экрану другого сервера
   * перерисовка не нужна, она только сбила бы то, что пользователь там делает.
   */
  render: (serverId?: string) => void;
}

/** Создаёт клиент команд старого окна. */
export function createCommandClient(options: CommandClientOptions) {
  /**
   * Отменяет чтение экрана: его результат больше не нужен. Действий не
   * касается. С идентификатором — только если чтение всё ещё то самое.
   */
  const cancelCurrentOperation = (expectedOperationId?: string): void => {
    const reading = operations.value.active.some((operation) => operation.slot === SCREEN && (!expectedOperationId || operation.id === expectedOperationId));
    if (!reading) return;
    cancelRead(SCREEN, expectedOperationId);
    options.render();
  };

  /**
   * Чем занят показанный экран: его чтение или действие его сервера. Долгая
   * работа экран не занимает: во время передачи файла списки можно читать.
   */
  const screenOperation = (serverId: string | null): ActiveOperation | null => {
    const { active } = operations.value;
    const found = active.find((operation) => operation.slot === SCREEN) ?? active.find((operation) => operation.kind === "action" && operation.serverId === serverId);
    return found && isRemoteCommand(found.command) ? { id: found.id, command: found.command, label: remoteOperationLabels[found.command] } : null;
  };

  /**
   * Вызывает команду. Команда к серверу становится операцией: чтение занимает
   * ячейку экрана, действие встаёт в очередь своего сервера. Местная команда
   * выполняется сразу.
   */
  const invokeCommand = async <T>(command: string, args?: CommandArguments, runOptions?: RunOptions): Promise<T> => {
    if (!isRemoteCommand(command)) return runLocal<T>(command, args);
    const serverId = serverOf(args);
    const running = runOperation<T>(command, args, { slot: SCREEN, ...runOptions });
    options.render(serverId);
    try {
      return await running;
    } catch (error) {
      if (serverId && error instanceof OperationCancelledError && error.outcome === "interrupted") options.onInterrupted(serverId);
      throw error;
    } finally {
      options.render(serverId);
    }
  };

  return { cancelCurrentOperation, invokeCommand, screenOperation };
}
