/**
 * Сообщения о серверах: список, связь с серверами и запись в базу. Что считать
 * сообщением, решают правила (`messages.ts`, `contact.ts`), о прочитанном сообщает
 * хранилище проблем.
 *
 * Хозяин списка — это хранилище, в базе лежит его копия. Записи идут по одной и
 * по порядку: изменение не обгонит само сообщение.
 */
import { defineStore } from "pinia";
import { computed, shallowRef, watch } from "vue";
import { addServerMessage, changeServerMessage, clearServerMessages, getServerMessages } from "@/shared/api/backend";
import type { SummaryAddress } from "@/shared/api/models";
import { isConnected } from "@/shared/api/sessions";
import { reportSaveFailure } from "@/shared/lib/save-failure";
import * as contact from "./contact";
import { arranged, followLosses, followPart, left, marked, readable, type Message, type PartReading } from "./messages";

/** Как часто записывать одно лишь время последней проверки: она идёт каждую минуту. */
const checkedPeriodMs = 5 * 60_000;

/** Стоит ли записывать новую версию сообщения. */
function isWorthSaving(before: Message, after: Message): boolean {
  return after.checkedAt - before.checkedAt >= checkedPeriodMs || JSON.stringify({ ...before, checkedAt: 0 }) !== JSON.stringify({ ...after, checkedAt: 0 });
}

export const useMessages = defineStore("server-messages", () => {
  const list = shallowRef<readonly Message[]>([]);
  const contacts = shallowRef<contact.Contacts>(contact.noContacts);
  /** Версии, которые записаны или ждут записи. */
  const written = new Map<string, Message>();
  /** Конец очереди к базе. */
  let turn: Promise<void> = Promise.resolve();
  let hasFailed = false;
  /** Откуда приходят сообщения сервера; список серверов знает каркас. */
  let addressOf: (serverId: string) => SummaryAddress | null = () => null;

  const unseen = computed(() => list.value.filter(({ seen }) => !seen));

  /** Ставит работу с базой в очередь. О сбое говорится один раз, до следующей удачи. */
  function inTurn(work: () => Promise<void>, onFailure: () => void = () => undefined): Promise<void> {
    turn = turn.then(work).then(
      () => { hasFailed = false; },
      (error: unknown) => {
        if (!hasFailed) reportSaveFailure(error);
        hasFailed = true;
        onFailure();
      },
    );
    return turn;
  }

  /** Меняет список и записывает то, что изменилось. */
  function set(next: readonly Message[]): void {
    if (next === list.value) return;
    list.value = next;
    for (const message of next) {
      const before = written.get(message.id);
      if (before && (before === message || !isWorthSaving(before, message))) continue;
      const address = message.serverId === null ? null : addressOf(message.serverId);
      written.set(message.id, message);
      void inTurn(
        () => (before ? changeServerMessage(message) : addServerMessage(message, address)),
        // Не записалось: следующее изменение запишет сообщение целиком.
        () => { if (written.get(message.id) === message) written.delete(message.id); },
      );
    }
  }

  /** Сообщения серверов, которые больше не проверяются, теряют продолжение. */
  function leave(): void {
    contacts.value = contact.forgotten(contacts.value, isConnected);
    set(left(list.value, isConnected, contacts.value.servers.size > 0));
  }

  /**
   * Читает сохранённое. Вызывается один раз при запуске: к серверам ещё не
   * подключались, и что с прежними проблемами, неизвестно. Ошибку не бросает:
   * без прошлых сообщений приложение работает.
   */
  function load(address: (serverId: string) => SummaryAddress | null): Promise<void> {
    addressOf = address;
    return inTurn(async () => {
      const saved = readable(await getServerMessages());
      for (const message of saved) written.set(message.id, message);
      list.value = arranged([...list.value, ...saved]);
      leave();
    });
  }

  /** Убирает то, что бэкенд стёр вместе с сервером или его прежним адресом. */
  function refresh(): Promise<void> {
    return inTurn(async () => {
      const known = new Set(written.keys());
      const saved = new Set((await getServerMessages()).map(({ id }) => id));
      const isErased = ({ id }: Message): boolean => known.has(id) && !saved.has(id);
      for (const message of list.value) if (isErased(message)) written.delete(message.id);
      list.value = list.value.filter((message) => !isErased(message));
    });
  }

  /** Удаляет все сообщения. Проблема, которая есть сейчас, нового не даст, пока не случится снова. */
  function clear(): void {
    list.value = [];
    written.clear();
    void inTurn(clearServerMessages);
  }

  /** Записывает новое известие о связи. */
  function reach(next: contact.Contacts, answered: readonly string[], at: number): void {
    contacts.value = next;
    const waiting = [...next.servers].flatMap(([serverId, { waiting: isWaiting }]) => (isWaiting ? [serverId] : []));
    set(followLosses(list.value, { since: contact.lossesOf(next), answered, waiting }, at));
  }

  /** Сервер ответил, и часть его признаков прочитана. */
  function onRead(reading: PartReading): void {
    reach(contact.answered(contacts.value, reading.serverId, reading.at), [reading.serverId], reading.at);
    // О перезагрузке и исправлениях сообщений нет.
    if (reading.part !== "updates") set(followPart(list.value, reading));
  }

  /** До сервера не дозвались. `needsPerson` — вторую попытку без человека не сделать. */
  function onSilence(serverId: string, attempt: contact.Attempt, needsPerson: boolean): void {
    reach(contact.failed(contacts.value, serverId, attempt, needsPerson), [], attempt.at);
  }

  /** Сервер отклонил вход, и сеанс сейчас закроется. */
  function onRejection(serverId: string, at: number): void {
    reach(contact.rejected(contacts.value, serverId, at), [], at);
  }

  /** Пользователь вернулся: ждавшие его серверы можно проверять. */
  function onReturn(): void {
    contacts.value = contact.returned(contacts.value);
  }

  /** Отмечает прочитанными сообщения с этими номерами. */
  function markSeen(ids: readonly string[]): void {
    set(marked(list.value, ({ id }) => ids.includes(id)));
  }

  /** Отмечает прочитанным сообщение о проблеме, к которой перешли или которую скрыли. */
  function markTopicSeen(serverId: string, topic: string): void {
    set(marked(list.value, (message) => message.serverId === serverId && message.topic === topic));
  }

  watch(() => list.value.some(({ outcome, serverId }) => outcome === "going" && serverId !== null && !isConnected(serverId)) || [...contacts.value.servers.keys()].some((id) => !isConnected(id)), (isStale) => { if (isStale) leave(); }, { flush: "sync" });

  return { list, contacts, unseen, load, refresh, clear, onRead, onSilence, onRejection, onReturn, markSeen, markTopicSeen };
});
