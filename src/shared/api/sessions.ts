/**
 * Сеансы серверов: единственное место, где интерфейс знает, подключён ли
 * сервер, что на нём есть и почему к нему не удалось подключиться.
 *
 * Сеанс открывает только просьба пользователя. Каркас, экраны разделов и
 * старый код читают его отсюда и сами не подключаются: два хозяина признака
 * «подключён» однажды уже разошлись (сервер снова «подключён» после
 * отключения).
 */
import { invoke } from "@tauri-apps/api/core";
import { shallowRef } from "vue";
import { connectionFailureOf } from "../lib/connection-failure";
import { OperationCancelledError } from "../lib/operation-queue";
import { QuestionRefusedError } from "../lib/question-gate";
import type { ServerCapabilities, ServerConnection } from "./models";
import { cancelRead, runOperation } from "./operations";

/**
 * Сеанс сервера. Сервера без сеанса в списке нет: к нему не подключались или
 * от него отключились.
 */
export type ServerSession =
  | { state: "connecting" }
  | { state: "connected"; capabilities: ServerCapabilities; connectedAt: string }
  /** Подключиться не удалось; `failure` — ошибка бэкенда как есть. Остаётся до новой попытки или отключения. */
  | { state: "failed"; failure: unknown };

/** Сеансы по серверам. Объект каждый раз новый. */
const sessions = shallowRef<ReadonlyMap<string, ServerSession>>(new Map());
/** Идущие подключения: второй вызов для того же сервера получает то же обещание. */
const pending = new Map<string, Promise<ServerCapabilities>>();
/**
 * Номер сеанса сервера: растёт при каждом закрытии. Ответ подключения,
 * начатого до закрытия, сеанс не возвращает.
 */
const generations = new Map<string, number>();

/** Ячейка чтения, в которой идёт подключение сервера. */
const slotOf = (serverId: string): string => `session:${serverId}`;
/** Номер текущего сеанса сервера; ноль, пока его не закрывали. */
const generationOf = (serverId: string): number => generations.get(serverId) ?? 0;

/** Записывает сеанс сервера; `null` убирает его. */
function store(serverId: string, session: ServerSession | null): void {
  const next = new Map(sessions.value);
  if (session) next.set(serverId, session);
  else next.delete(serverId);
  sessions.value = next;
}

/** Сеанс сервера для шаблонов; `null`, если его нет. */
export function sessionOf(serverId: string): ServerSession | null {
  return sessions.value.get(serverId) ?? null;
}

/** Открыт ли сеанс сервера. */
export function isConnected(serverId: string): boolean {
  return sessions.value.get(serverId)?.state === "connected";
}

/** Что есть на сервере; `null`, пока сеанс не открыт. */
export function capabilitiesOf(serverId: string): ServerCapabilities | null {
  const session = sessions.value.get(serverId);
  return session?.state === "connected" ? session.capabilities : null;
}

/**
 * Открывает сеанс: подключается к серверу и узнаёт, что на нём есть. Открытый
 * сеанс возвращается сразу, а одновременные вызовы для одного сервера делят
 * одно обращение к бэкенду. Вопросы о ключе сервера и мастер-пароле задают
 * общие ворота операций.
 *
 * Сбой записывается в сеанс и возвращается ошибкой. Отказ пользователя и
 * закрытие сеанса во время подключения — `OperationCancelledError`, причины у
 * сеанса при этом нет.
 */
export function openSession(serverId: string): Promise<ServerCapabilities> {
  const current = sessions.value.get(serverId);
  if (current?.state === "connected") return Promise.resolve(current.capabilities);
  const running = pending.get(serverId);
  if (running) return running;
  const generation = generationOf(serverId);
  store(serverId, { state: "connecting" });
  const attempt = runOperation<ServerConnection>("connect_server", { serverId }, { slot: slotOf(serverId) })
    .then(
      (connection) => {
        // Пока шло подключение, сеанс закрыли: открывать его без новой просьбы нельзя.
        if (generationOf(serverId) !== generation) throw new OperationCancelledError();
        store(serverId, { state: "connected", capabilities: connection.capabilities, connectedAt: connection.connectedAt });
        return connection.capabilities;
      },
      (error: unknown) => {
        if (generationOf(serverId) === generation) store(serverId, error instanceof OperationCancelledError ? null : { state: "failed", failure: error });
        throw error;
      },
    )
    .finally(() => {
      if (pending.get(serverId) === attempt) pending.delete(serverId);
    });
  pending.set(serverId, attempt);
  return attempt;
}

/**
 * Закрывает сеанс в интерфейсе: сервер считается отключённым, его возможности
 * и причина сбоя забыты, идущее подключение отменено. Бэкенд не трогает — для
 * случаев, когда соединение уже закрыл он сам (сервер изменили или удалили).
 */
export function closeSession(serverId: string): void {
  generations.set(serverId, generationOf(serverId) + 1);
  if (pending.delete(serverId)) cancelRead(slotOf(serverId));
  if (sessions.value.has(serverId)) store(serverId, null);
}

/**
 * Закрывает сеанс, если ошибка команды значит, что без пользователя к серверу
 * больше не подключиться: он отказался отвечать на вопрос о ключе или
 * мастер-пароле либо сервер отклонил вход. Возвращает, закрыт ли сеанс.
 *
 * Нужна экрану, который перечитывает данные сам. Соединение могло оборваться,
 * и каждое такое чтение подключается заново: оно снова и снова задавало бы тот
 * же вопрос или пробовало тот же пароль, пока сервер не заблокирует адрес.
 * Причина отклонённого входа остаётся у сеанса. Остальные сбои сеанс не
 * закрывают: сеть может вернуться сама.
 */
export function endSessionAfter(serverId: string, error: unknown): boolean {
  if (error instanceof QuestionRefusedError) {
    closeSession(serverId);
    return true;
  }
  const step = connectionFailureOf(error)?.step;
  if (step !== "authentication" && step !== "privateKey" && step !== "noSecret") return false;
  closeSession(serverId);
  store(serverId, { state: "failed", failure: error });
  return true;
}

/** Закрывает все сеансы: сменили мастер-пароль или стёрли сохранённые пароли. */
export function closeAllSessions(): void {
  for (const serverId of new Set([...sessions.value.keys(), ...pending.keys()])) closeSession(serverId);
}

/**
 * Отключается от сервера: закрывает сеанс и просит бэкенд закрыть соединения.
 * Команда, которая уже идёт, доходит до конца по своему соединению.
 */
export async function disconnectSession(serverId: string): Promise<void> {
  closeSession(serverId);
  await invoke("disconnect_server", { serverId });
}
