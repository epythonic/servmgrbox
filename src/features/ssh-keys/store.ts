/**
 * Состояние экрана «SSH-ключи» по серверам: ключи, настройки sshd, поиск и
 * выбранный ключ. Всё принадлежит одному серверу и одному сеансу: после
 * отключения запись сервера стирается, а ответ, опоздавший к закрытому сеансу,
 * отбрасывается.
 */
import { defineStore } from "pinia";
import { shallowRef, watch } from "vue";
import type { KeyList, KeySettings, SshdSettings } from "@/shared/api/models";
import { cancelRead, reportOutcome, runOperation } from "@/shared/api/operations";
import { endSessionAfter, isConnected, sessionOf } from "@/shared/api/sessions";
import { errorText } from "@/shared/lib/error-text";
import type { Notice } from "@/shared/lib/notice";
import { OperationCancelledError } from "@/shared/lib/operation-queue";

/** Ключи одного сервера. Объект каждый раз новый. */
export interface KeysState {
  /** `null` до первого удачного чтения. */
  list: KeyList | null;
  /** Когда список прочитан, `Date.now()`. */
  readAt: number | null;
  /** Ошибка последнего чтения как есть; `null`, если оно удалось. */
  error: unknown;
  reading: boolean;
  /** Ответ о настройках sshd; `null`, пока его нет. */
  settings: KeySettings | null;
  readingSettings: boolean;
  query: string;
  /** Идентификатор выбранного ключа. */
  selected: string | null;
  /** Ключи, удаление которых ещё не кончилось. */
  acting: ReadonlySet<string>;
  notice: Notice | null;
}

const empty: KeysState = {
  list: null, readAt: null, error: null, reading: false, settings: null, readingSettings: false,
  query: "", selected: null, acting: new Set(), notice: null,
};

/** Ячейка чтения списка. */
const slotOf = (serverId: string): string => `keys:${serverId}`;
/** Ячейка чтения настроек: медленный sudo не должен вытеснять список. */
const settingsSlotOf = (serverId: string): string => `keys-settings:${serverId}`;

/** Прочитанные настройки sshd; `null`, если они неизвестны. */
export function knownSettings({ settings }: KeysState): SshdSettings | null {
  return settings?.status === "read" ? settings.settings : null;
}

export const useKeys = defineStore("ssh-keys", () => {
  const states = shallowRef<ReadonlyMap<string, KeysState>>(new Map());
  /** Серверы, экран которых сейчас на странице. */
  const watched = new Set<string>();
  /** Сколько чтений сервера идёт: вытесненное чтение ещё не значит, что читать перестали. */
  const inFlight = new Map<string, number>();

  /** Состояние экрана сервера. */
  function stateOf(serverId: string): KeysState {
    return states.value.get(serverId) ?? empty;
  }

  /** Записывает часть состояния сервера. */
  function patch(serverId: string, change: Partial<KeysState>): void {
    states.value = new Map(states.value).set(serverId, { ...stateOf(serverId), ...change });
  }

  /** Меняет счёт идущих чтений сервера и возвращает, идёт ли ещё хоть одно. */
  function count(serverId: string, change: 1 | -1): boolean {
    const left = Math.max(0, (inFlight.get(serverId) ?? 0) + change);
    inFlight.set(serverId, left);
    return left > 0;
  }

  /** Проверка «тот же ли сеанс открыт»; `null`, если сеанса нет. */
  function sessionCheck(serverId: string): (() => boolean) | null {
    const session = sessionOf(serverId);
    if (session?.state !== "connected") return null;
    const openedAt = session.connectedAt;
    return () => {
      const now = sessionOf(serverId);
      return now?.state === "connected" && now.connectedAt === openedAt;
    };
  }

  /**
   * Читает ключи сервера. `background` — экран обновляет показанное сам.
   * Ошибку не бросает: она записывается рядом с прежним списком, который
   * остаётся на месте. Если без пользователя к серверу уже не подключиться,
   * сеанс закрывается: иначе экран сам повторял бы вопрос каждый период.
   */
  async function read(serverId: string, background: boolean): Promise<void> {
    const current = sessionCheck(serverId);
    if (!current) return;
    patch(serverId, { reading: count(serverId, 1) });
    try {
      const list = await runOperation<KeyList>("list_authorized_keys", { serverId, settings: knownSettings(stateOf(serverId)) }, { slot: slotOf(serverId), background });
      const reading = count(serverId, -1);
      if (!current()) return;
      const { selected } = stateOf(serverId);
      patch(serverId, { list, readAt: Date.now(), error: null, reading, selected: list.keys.some((key) => key.id === selected) ? selected : null });
    } catch (error) {
      const reading = count(serverId, -1);
      if (!current() || endSessionAfter(serverId, error)) return;
      patch(serverId, error instanceof OperationCancelledError ? { reading } : { error, reading });
    }
  }

  /**
   * Читает настройки sshd и, если они прочитались, перечитывает список: вердикты
   * зависят от них. Настройки меняются редко, а каждое чтение — запуск sudo,
   * поэтому их спрашивают при открытии экрана и по просьбе пользователя.
   */
  async function readSettings(serverId: string): Promise<void> {
    const current = sessionCheck(serverId);
    if (!current || stateOf(serverId).readingSettings) return;
    patch(serverId, { readingSettings: true });
    let settings: KeySettings | null = null;
    try {
      settings = await runOperation<KeySettings>("read_key_settings", { serverId }, { slot: settingsSlotOf(serverId), background: true });
    } catch (error) {
      if (!current() || endSessionAfter(serverId, error)) return;
      // Неудача прежних настроек не стирает, но и не выдаётся за «ещё не читали».
      if (!(error instanceof OperationCancelledError) && stateOf(serverId).settings === null) {
        patch(serverId, { settings: { status: "unknown", reason: "failed", detail: errorText(error) } });
      }
    }
    if (!current()) return;
    patch(serverId, { readingSettings: false, ...(settings && { settings }) });
    if (settings) await refresh(serverId);
  }

  /** Перечитывает список, если на экран смотрят; иначе его прочитает следующий показ. */
  async function refresh(serverId: string): Promise<void> {
    if (watched.has(serverId)) await read(serverId, true);
  }

  /** Выбирает ключ; `null` снимает выбор. */
  function select(serverId: string, id: string | null): void {
    patch(serverId, { selected: id });
  }

  /** Меняет поиск; список уже на месте, сервер не спрашивается. */
  function search(serverId: string, query: string): void {
    patch(serverId, { query });
  }

  /** Показывает или убирает сообщение на экране. */
  function setNotice(serverId: string, notice: Notice | null): void {
    if (isConnected(serverId)) patch(serverId, { notice });
  }

  /** Сообщает итог, которого нет в списке операций: на экране, а если с него ушли — в этом списке. */
  function tell(serverId: string, message: string, failed: boolean): void {
    if (watched.has(serverId)) setNotice(serverId, { text: [message], failed });
    else reportOutcome({ serverId, message, failed });
  }

  /** Отмечает, что удаление ключа началось или кончилось. */
  function setActing(serverId: string, id: string, acting: boolean): void {
    if (!isConnected(serverId)) return;
    const next = new Set(stateOf(serverId).acting);
    if (acting) next.add(id);
    else next.delete(id);
    patch(serverId, { acting: next });
  }

  /** Смотрят ли сейчас на экран сервера. */
  function isWatched(serverId: string): boolean {
    return watched.has(serverId);
  }

  /** Экран сервера на странице. */
  function enter(serverId: string): void {
    watched.add(serverId);
  }

  /** Экран сервера ушёл со страницы: идущие чтения бросаются, чтобы не задержать следующий раздел. */
  function leave(serverId: string): void {
    watched.delete(serverId);
    cancelRead(slotOf(serverId));
    cancelRead(settingsSlotOf(serverId));
  }

  // Сеанс закрыт: всё о ключах сервера стирается, следующий сеанс начинает с пустого места.
  watch(
    () => [...states.value.keys()].filter((serverId) => !isConnected(serverId)),
    (closed) => {
      if (!closed.length) return;
      const next = new Map(states.value);
      for (const serverId of closed) {
        next.delete(serverId);
        inFlight.delete(serverId);
      }
      states.value = next;
    },
    { flush: "sync" },
  );

  return { stateOf, read, readSettings, refresh, select, search, setNotice, tell, setActing, isWatched, enter, leave };
});
