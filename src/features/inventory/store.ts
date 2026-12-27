/**
 * Опись серверов: последнее известное о содержимом каждого, подключён он или
 * нет. Хранит её бэкенд, здесь она лежит для показа и поиска. Когда читать после
 * подключения, решает каркас (`src/app/inventory-watch.ts`).
 */
import { defineStore } from "pinia";
import { shallowRef } from "vue";
import { getInventory, getServerVisits } from "@/shared/api/backend";
import type { InventoryPart, InventoryRecord, ServerProfile, VisitRecord } from "@/shared/api/models";
import { cancelRead, runOperation } from "@/shared/api/operations";
import { reportSaveFailure } from "@/shared/lib/save-failure";
import { findIn, indexServer, inventoryParts, isWhole, type InventoryHit, type ServerIndex } from "./search";

/** Опись сервера, о котором ничего не известно; один объект на всех. */
const nothing: readonly InventoryRecord[] = [];

/** Ячейка чтения части: новое чтение той же части отменяет прежнее. */
const slotOf = (serverId: string, part: InventoryPart): string => `inventory:${serverId}:${part}`;

export const useInventory = defineStore("inventory", () => {
  const records = shallowRef<ReadonlyMap<string, readonly InventoryRecord[]>>(new Map());
  /** Последний неудачный визит обхода, по серверам. */
  const visits = shallowRef<ReadonlyMap<string, VisitRecord>>(new Map());
  /** Подготовленное к поиску; верно, пока сервер и его опись те же самые объекты. */
  const indexes = new WeakMap<ServerProfile, { from: readonly InventoryRecord[]; index: ServerIndex }>();

  /** Идущие чтения от root по ячейкам; обещание исполняется при любом исходе. */
  const rootReads = new Map<string, Promise<void>>();

  /** Части описи сервера, которые читали или пробовали прочитать. */
  function recordsOf(serverId: string): readonly InventoryRecord[] {
    return records.value.get(serverId) ?? nothing;
  }

  /**
   * Перечитывает сохранённое: при запуске и когда серверы изменились и часть
   * описей стёрта. Ошибку не бросает: без описи список работает.
   */
  async function load(): Promise<void> {
    try {
      const next = new Map<string, InventoryRecord[]>();
      for (const record of await getInventory()) next.set(record.serverId, [...next.get(record.serverId) ?? [], record]);
      records.value = next;
    } catch (error) {
      reportSaveFailure(error);
    }
    await loadVisits();
  }

  /** Перечитывает неудачные визиты: подключение и новые данные для входа их стирают. */
  async function loadVisits(): Promise<void> {
    try {
      visits.value = new Map((await getServerVisits()).map((visit) => [visit.serverId, visit]));
    } catch (error) {
      reportSaveFailure(error);
    }
  }

  /** Заменяет прочитанные части описи сервера. */
  function put(serverId: string, fresh: readonly InventoryRecord[]): void {
    if (fresh.length) records.value = new Map(records.value).set(serverId, [...recordsOf(serverId).filter(({ part }) => !fresh.some((record) => record.part === part)), ...fresh]);
  }

  /** Последний неудачный визит к серверу; `undefined`, если последний удался или его не было. */
  function visitOf(serverId: string): VisitRecord | undefined {
    return visits.value.get(serverId);
  }

  /**
   * Читает часть описи подключённого сервера. Неудача самой части остаётся в её
   * записи; ошибка — нет соединения или отмена. `asRoot` — только по просьбе
   * пользователя, и тогда чтение видно в строке операций.
   */
  async function read(serverId: string, part: InventoryPart, asRoot = false): Promise<void> {
    const slot = slotOf(serverId, part);
    const reading = runOperation<InventoryRecord | null>("read_inventory_part", { serverId, part, asRoot }, { slot, background: !asRoot }).then((record) => {
      if (record) put(serverId, [record]);
    });
    if (asRoot) {
      /** Снимает отметку, если её не заменило новое чтение. */
      const clear = (): void => { if (rootReads.get(slot) === done) rootReads.delete(slot); };
      const done: Promise<void> = reading.then(clear, clear);
      rootReads.set(slot, done);
    }
    await reading;
  }

  /** Идущее чтение этой части от root: обычное чтение ждёт его, а не отменяет. */
  function rootRead(serverId: string, part: InventoryPart): Promise<void> | undefined {
    return rootReads.get(slotOf(serverId, part));
  }

  /** Прекращает чтения описи сервера. */
  function stop(serverId: string): void {
    for (const part of inventoryParts) cancelRead(slotOf(serverId, part));
  }

  /** Совпадения сервера с запросом; `null` — не подходит, пустой список — найден по имени, адресу, группе или метке. */
  function find(server: ServerProfile, query: string): InventoryHit[] | null {
    const from = recordsOf(server.id);
    let known = indexes.get(server);
    if (known?.from !== from) {
      known = { from, index: indexServer(server, from) };
      indexes.set(server, known);
    }
    return findIn(known.index, query);
  }

  /** У скольких из этих серверов опись не полна. */
  function unknownAmong(servers: readonly ServerProfile[]): number {
    return servers.filter(({ id }) => !isWhole(recordsOf(id))).length;
  }

  return { recordsOf, visitOf, load, loadVisits, put, read, rootRead, stop, find, unknownAmong };
});
