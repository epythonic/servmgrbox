/**
 * Операции на серверах: единственный путь, которым интерфейс вызывает команды
 * к серверам. Команда становится операцией в очереди
 * (`shared/lib/operation-queue.ts`), вопросы о мастер-пароле и ключе сервера
 * проходят через одни ворота (`shared/lib/question-gate.ts`), а состояние
 * очереди доступно каркасу для строки и списка операций.
 */
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { shallowRef } from "vue";
import { i18n } from "../i18n";
import { describeAccountFailure } from "../lib/account-failure";
import { describePackageFailure } from "../lib/package-failure";
import { describeCleanupFailure } from "../lib/cleanup-failure";
import { describeSecurityFailure } from "../lib/security-failure";
import { describeCommandFailure } from "../lib/command-failure";
import { describeComposeFailure } from "../lib/compose-failure";
import { describeContainerFailure } from "../lib/container-failure";
import { cronFailureWords, describeCronFailure } from "../lib/cron-failure";
import { describeFileFailure } from "../lib/file-failure";
import { describeFirewallFailure } from "../lib/firewall-failure";
import { describeKeyFailure } from "../lib/key-failure";
import { describeKeyLogin, isKeyLoginFailure } from "../lib/key-login-failure";
import { describeLogFailure } from "../lib/log-failure";
import { describePowerFailure } from "../lib/power-failure";
import { describeProcessFailure } from "../lib/process-failure";
import { describeServiceFailure } from "../lib/service-failure";
import { describeTerminalFailure } from "../lib/terminal-failure";
import { createOperationQueue, serverOf, type CommandArguments, type Operation, type OperationsView, type RunOptions } from "../lib/operation-queue";
import { createQuestionGate, type Prompts } from "../lib/question-gate";
import type { TransferProgress } from "./models";

/** Тот, кто показывает окна с вопросами: каркас. */
let prompts: Prompts | null = null;

/** Назначает того, кто задаёт вопросы пользователю. Вызывается один раз при запуске. */
export function setPrompts(owner: Prompts): void {
  prompts = owner;
}

/** Окна с вопросами. До `setPrompts` спрашивать некому, и это ошибка запуска. */
function asking(): Prompts {
  if (!prompts) throw new Error("Nobody can ask the user yet");
  return prompts;
}

const gate = createQuestionGate({
  unlock: (error) => asking().unlock(error),
  trustHostKey: (question, serverId) => asking().trustHostKey(question, serverId),
  replaceHostKey: (question, serverId) => asking().replaceHostKey(question, serverId),
  acceptHostKey: (serverId, { host, port, fingerprint }) => invoke("accept_host_key", { serverId, expectedHost: host, expectedPort: port, expectedFingerprint: fingerprint }),
  replaceKnownHostKey: (serverId, { host, port, newFingerprint }) => invoke("replace_host_key", { serverId, expectedHost: host, expectedPort: port, expectedFingerprint: newFingerprint }),
});

/**
 * Текст ошибки для списка операций. У отказа с кодом (файл, служба, контейнер,
 * проект Compose, crontab, SSH-ключи, файрвол, процесс) сообщения нет, и слова подставляются
 * здесь. Новый вид отказа без строки здесь показался бы как `[object Object]`.
 */
function describeError(error: unknown): string {
  const { t } = i18n.global;
  /** Причина и сообщение сервера одной строкой. */
  const joined = (title: string, detail: string): string => (detail ? `${title} ${t("operations.serverMessage")}: ${detail}` : title);
  const file = describeFileFailure(error);
  if (file.coded) return joined(t(file.key, file.params), file.detail);
  const service = describeServiceFailure(error);
  if (service.coded) return joined(t(service.key, service.params), service.detail);
  const container = describeContainerFailure(error);
  if (container.coded) return joined(t(container.key, container.params), container.detail);
  const compose = describeComposeFailure(error);
  if (compose.coded) return joined(t(compose.key, compose.params), compose.detail);
  const cron = describeCronFailure(error);
  if (cron.coded) return joined(cronFailureWords(cron, t).join(" "), cron.detail);
  const key = describeKeyFailure(error);
  if (key.coded) return joined(t(key.key, key.params), key.detail);
  if (isKeyLoginFailure(error)) {
    const { title, lines } = describeKeyLogin(error);
    return [title, ...lines].join(" ");
  }
  const firewall = describeFirewallFailure(error);
  if (firewall.coded) return joined(t(firewall.key, firewall.params), firewall.detail);
  const account = describeAccountFailure(error);
  if (account.coded) return joined(t(account.key, account.params), account.detail);
  const packages = describePackageFailure(error);
  if (packages.coded) return joined(t(packages.key, packages.params), packages.detail);
  const process = describeProcessFailure(error);
  if (process.coded) return joined(t(process.key, { process: t("processes.failure.it") }), process.detail);
  const power = describePowerFailure(error);
  if (power.coded) return joined(t(power.key), power.detail);
  const cleanup = describeCleanupFailure(error);
  if (cleanup.coded) return joined(t(cleanup.key), cleanup.detail);
  const security = describeSecurityFailure(error);
  if (security.coded) return joined(t(security.key), security.detail);
  const terminal = describeTerminalFailure(error);
  if (terminal.coded) return joined(t(terminal.key), terminal.detail);
  const log = describeLogFailure(error);
  if (log.coded) return joined(t(log.key), log.detail);
  const command = describeCommandFailure(error);
  return command.coded ? joined(t(command.key), command.detail) : command.detail;
}

/** Сбой внутри приложения (`AppError::Crashed`) словами языка интерфейса; остальные ошибки как есть. */
function inWords(error: unknown): unknown {
  const crashed = typeof error === "object" && error !== null && "kind" in error && error.kind === "crashed";
  return crashed ? { kind: "crashed", message: i18n.global.t("operations.crashed") } : error;
}

/** Вызывает команду бэкенда. */
async function call<T>(command: string, args?: CommandArguments): Promise<T> {
  try {
    return await invoke<T>(command, args);
  } catch (error) {
    throw inWords(error);
  }
}

/** Операции и их итоги; каркас только читает. Объект каждый раз новый. */
export const operations = shallowRef<OperationsView>({ active: [], results: [] });

const queue = createOperationQueue({
  execute: <T>(command: string, args: CommandArguments, serverId: string | undefined, wanted: () => boolean) => gate.attempt(() => call<T>(command, args), serverId, wanted),
  // Отмена — просьба: чем операция закончилась, скажет её собственный ответ.
  requestCancel: (operationId) => { void invoke("cancel_operation", { operationId }).catch(() => undefined); },
  describe: describeError,
  changed: () => { operations.value = queue.view(); },
  now: () => Date.now(),
  newId: () => crypto.randomUUID(),
});

/**
 * Вызывает команду к серверу как операцию. Чтение выполняется сразу, действие
 * ждёт прежних действий того же сервера. Чем заканчивается обещание, описано у
 * `OperationQueue.run`.
 */
export function runOperation<T>(command: string, args?: CommandArguments, options?: RunOptions<T>): Promise<T> {
  return queue.run<T>(command, args, options);
}

/**
 * Вызывает местную команду, которая операцией не считается (список серверов,
 * сохранение профиля), но тоже может потребовать мастер-пароль.
 */
export function runLocal<T>(command: string, args?: CommandArguments): Promise<T> {
  return gate.attempt(() => call<T>(command, args), serverOf(args));
}

/** Отменяет операцию: ожидающая не начнётся, идущую бэкенд остановит, если ещё может. */
export function cancelOperation(operationId: string): void {
  queue.cancel(operationId);
}

/** Отменяет чтение ячейки: его результат больше не нужен. */
export function cancelRead(slot: string, operationId?: string): void {
  queue.cancelSlot(slot, operationId);
}

/** Убирает ожидающие операции сервера: подключение к нему закрыто, и новое без просьбы пользователя открывать нельзя. */
export function dropQueuedOperations(serverId: string): void {
  queue.dropQueued(serverId);
}

/** Добавляет в итоги сообщение экрана о действии, которое закончилось не на глазах у пользователя. */
export function reportOutcome(note: { serverId?: string; message: string; failed: boolean }): void {
  queue.report(note);
}

/** Эта ошибка уже записана в итоги как неудача действия: сообщать о ней второй раз не нужно. */
export function isRecordedFailure(error: unknown): boolean {
  return queue.recorded(error);
}

/**
 * Сервер действия, неудача которого уже стоит в списке операций с этой ошибкой;
 * `undefined`, если ошибка не записана. Экран другого сервера такую ошибку у
 * себя не показывает.
 */
export function failureServer(error: unknown): string | undefined {
  return queue.recordedServer(error);
}

/** Убирает итог из списка. */
export function dismissResult(resultId: string): void {
  queue.dismiss(resultId);
}

/** Убирает все итоги. */
export function dismissResults(): void {
  queue.dismissAll();
}

/** Пользователь открыл список операций. */
export function markResultsSeen(): void {
  queue.markSeen();
}

/** Действия и передачи сервера, идущие и ожидающие. Чтения не считаются: их можно бросить. */
export function workOf(serverId: string): Operation[] {
  return operations.value.active.filter((operation) => operation.serverId === serverId && operation.kind !== "read");
}

/**
 * Начинает слушать ход передачи файлов. Вызывается один раз при запуске; без
 * этого передачи идут, но их ход не виден.
 */
export async function watchTransfers(): Promise<void> {
  await listen<TransferProgress>("transfer-progress", ({ payload }) => {
    const { completedBytes, totalBytes, completedFiles, totalFiles } = payload;
    queue.progress(payload.transferId, { completedBytes, totalBytes, completedFiles, totalFiles });
  });
}
