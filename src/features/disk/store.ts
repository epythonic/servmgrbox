/**
 * Состояние «Места на диске» по серверам: диски, измерения, открытая папка
 * дерева и место контейнеров. Всё принадлежит одному серверу и одному сеансу.
 * Измерение начинает только пользователь.
 */
import { defineStore } from "pinia";
import { shallowRef, watch } from "vue";
import type { ContainerDiskUsage, FileSystem, MeasureOutcome } from "@/shared/api/models";
import { cancelOperation, cancelRead, runOperation } from "@/shared/api/operations";
import { endSessionAfter, isConnected, sessionOf } from "@/shared/api/sessions";
import { i18n } from "@/shared/i18n";
import type { Notice } from "@/shared/lib/notice";
import { OperationCancelledError } from "@/shared/lib/operation-queue";
import { parentOf } from "@/shared/lib/remote-path";
import { placesOf, withPart, type DiskTab, type Measured } from "./disk";

/** Идущее измерение. */
export interface Measuring {
  /** По нему измерение отменяют. */
  operationId: string;
  /** Место подключения, результат которого получится. */
  place: string;
  /** Что измеряется: само место или папка внутри него. */
  folder: string;
}

/** Место контейнеров словами их программы. */
export interface ContainersState {
  usage: ContainerDiskUsage | null;
  readAt: number | null;
  reading: boolean;
  /** Ошибка последнего чтения как есть; `null`, если оно удалось. */
  error: unknown;
}

/** Экран одного сервера. Объект каждый раз новый. */
export interface DiskState {
  /** Файловые системы последнего удачного чтения; `null` до первого. */
  systems: readonly FileSystem[] | null;
  readAt: number | null;
  error: unknown;
  /** Показывать файловые системы в памяти. */
  memory: boolean;
  /** Выбранное место подключения. */
  place: string;
  /** Измерения по месту подключения. */
  measured: ReadonlyMap<string, Measured>;
  /** Открытая папка дерева выбранного места. */
  folder: string;
  tab: DiskTab;
  measuring: Measuring | null;
  /** Неудача последнего измерения: какая папка и почему. */
  failure: { folder: string; error: unknown } | null;
  containers: ContainersState;
  notice: Notice | null;
}

const noContainers: ContainersState = { usage: null, readAt: null, reading: false, error: null };
const empty: DiskState = {
  systems: null, readAt: null, error: null, memory: false,
  place: "/", measured: new Map(), folder: "/", tab: "folders", measuring: null, failure: null, containers: noContainers, notice: null,
};

/** Ячейка чтения дисков сервера. */
const slotOf = (serverId: string): string => `disk:${serverId}`;

export const useDisk = defineStore("disk", () => {
  const states = shallowRef<ReadonlyMap<string, DiskState>>(new Map());

  /** Состояние экрана сервера. */
  function stateOf(serverId: string): DiskState {
    return states.value.get(serverId) ?? empty;
  }

  /** Записывает часть состояния сервера. После закрытия сеанса писать некуда. */
  function patch(serverId: string, change: Partial<DiskState>): void {
    if (isConnected(serverId)) states.value = new Map(states.value).set(serverId, { ...stateOf(serverId), ...change });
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

  /** Читает диски. Ошибку не бросает: она записывается рядом с прежним ответом. */
  async function read(serverId: string, background: boolean): Promise<void> {
    const current = sessionCheck(serverId);
    if (!current) return;
    try {
      const systems = await runOperation<FileSystem[]>("list_file_systems", { serverId }, { slot: slotOf(serverId), background });
      if (!current()) return;
      patch(serverId, { systems, readAt: Date.now(), error: null });
      // Выбранного диска больше нет: показывается системный.
      const { place } = stateOf(serverId);
      if (!systems.some((system) => placesOf(system).includes(place))) choose(serverId, systems.find(({ mount }) => mount === "/")?.mount ?? systems[0]?.mount ?? "/");
    } catch (error) {
      if (!current() || endSessionAfter(serverId, error) || error instanceof OperationCancelledError) return;
      patch(serverId, { error });
    }
  }

  /** Выбирает место подключения; дерево открывается с него. */
  function choose(serverId: string, place: string): void {
    if (place !== stateOf(serverId).place) patch(serverId, { place, folder: place, tab: "folders" });
  }

  /**
   * Измеряет папку: всё выбранное место или часть его дерева. Идёт одно
   * измерение сервера за раз. Отмена и неудача прежнего результата не стирают.
   */
  async function measure(serverId: string, folder: string): Promise<void> {
    const current = sessionCheck(serverId);
    const { measuring, place, measured, systems } = stateOf(serverId);
    if (!current || measuring) return;
    const known = measured.get(place);
    const system = systems?.find((one) => placesOf(one).includes(place));
    // От ожидаемого размера зависит, что сервер сочтёт мелким.
    const expectedBytes = known?.result.entries.find(({ path }) => path === folder)?.bytes ?? (folder === place ? system?.space?.usedBytes : undefined) ?? 0;
    const operationId = crypto.randomUUID();
    patch(serverId, { measuring: { operationId, place, folder }, failure: null, notice: null });
    try {
      const outcome = await runOperation<MeasureOutcome>("measure_folder", { serverId, folder, expectedBytes }, { id: operationId, subject: folder });
      if (current()) finish(serverId, place, folder, outcome);
    } catch (error) {
      if (current() && !(error instanceof OperationCancelledError)) patch(serverId, { failure: { folder, error } });
    } finally {
      if (current()) patch(serverId, { measuring: null });
    }
  }

  /** Кладёт результат измерения на его место. */
  function finish(serverId: string, place: string, folder: string, outcome: MeasureOutcome): void {
    const { measured, folder: opened, place: chosen } = stateOf(serverId);
    const known = measured.get(place);
    const at = Date.now();
    const next = new Map(measured);
    const part = outcome.status === "measured" ? outcome.measurement : null;
    if (folder !== place && known) next.set(place, withPart(known, folder, part, at));
    else if (part) next.set(place, { result: part, at, refreshed: new Map() });
    // Открытая папка могла исчезнуть: дерево поднимается к той, что осталась.
    const gone = !part && chosen === place && (opened === folder || opened.startsWith(`${folder}/`));
    patch(serverId, {
      measured: next,
      ...(gone && folder !== place && { folder: parentOf(folder) }),
      ...(!part && { notice: { text: [i18n.global.t("disk.noFolder", { folder })], failed: true } }),
    });
  }

  /** Просит сервер прекратить измерение. Чем оно кончится, скажет его ответ. */
  function cancel(serverId: string): void {
    const { measuring } = stateOf(serverId);
    if (measuring) cancelOperation(measuring.operationId);
  }

  /** Спрашивает программу контейнеров, сколько места они занимают. */
  async function readContainers(serverId: string): Promise<void> {
    const current = sessionCheck(serverId);
    if (!current || stateOf(serverId).containers.reading) return;
    /** Записывает часть ответа, если сеанс тот же. */
    const put = (change: Partial<ContainersState>): void => {
      if (current()) patch(serverId, { containers: { ...stateOf(serverId).containers, ...change } });
    };
    put({ reading: true, error: null });
    try {
      put({ usage: await runOperation<ContainerDiskUsage>("get_container_disk_usage", { serverId }), readAt: Date.now() });
    } catch (error) {
      if (!(error instanceof OperationCancelledError)) put({ error });
    } finally {
      put({ reading: false });
    }
  }

  /** Меняет то, что решает пользователь экрана. Сервер не спрашивается. */
  function show(serverId: string, change: Partial<Pick<DiskState, "memory" | "folder" | "tab">>): void {
    patch(serverId, change);
  }

  /** Показывает сообщение на экране сервера; `null` убирает его. */
  function setNotice(serverId: string, notice: Notice | null): void {
    patch(serverId, { notice });
  }

  /** Экран сервера ушёл со страницы: чтение дисков бросается, а измерение продолжается. */
  function leave(serverId: string): void {
    cancelRead(slotOf(serverId));
  }

  // Сеанс закрыт: всё о дисках сервера стирается, следующий сеанс начинает с пустого места.
  watch(
    () => [...states.value.keys()].filter((serverId) => !isConnected(serverId)),
    (closed) => {
      if (!closed.length) return;
      const next = new Map(states.value);
      for (const serverId of closed) next.delete(serverId);
      states.value = next;
    },
    { flush: "sync" },
  );

  return { stateOf, read, choose, measure, cancel, readContainers, show, setNotice, leave };
});
