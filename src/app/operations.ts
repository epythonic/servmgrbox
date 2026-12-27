/**
 * Операции глазами каркаса: как они называются на языке интерфейса, какая из
 * них главная и как отменить операцию, не оборвав действие по неосторожности.
 */
import { computed, onBeforeUnmount, ref, watch, type ComputedRef, type Ref } from "vue";
import { useI18n } from "vue-i18n";
import { useServers } from "@/features/servers/store";
import { cancelOperation, operations } from "@/shared/api/operations";
import { isRemoteCommand, type Operation } from "@/shared/lib/operation-queue";
import { confirmAction } from "@/shared/ui/confirm";

/** Передача файлов: у неё есть ход, а её отмена оставляет уже переданное. */
export function isTransfer(command: string | undefined): boolean {
  return command === "upload_path" || command === "download_path";
}

/** Имена операций и серверов и отмена с подтверждением. */
export function useOperationTexts() {
  const { t } = useI18n();
  const servers = useServers();

  /** Название команды; у сообщения экрана команды нет, а незнакомая команда показана как есть. */
  function nameOf(command: string | undefined): string {
    if (command === undefined) return t("operations.list.note");
    return isRemoteCommand(command) ? t(`operations.names.${command}`) : command;
  }

  /** Название вместе с тем, над чем операция: «Отправка на сервер · site.tar». */
  function titleOf({ command, subject }: { command?: string; subject?: string }): string {
    return subject ? `${nameOf(command)} · ${subject}` : nameOf(command);
  }

  /** Имя сервера; пустая строка, если операция без сервера или сервер удалён. */
  function serverName(serverId: string | undefined): string {
    return servers.find(serverId)?.name ?? "";
  }

  /**
   * Отменяет операцию. Идущее действие сначала спрашивает подтверждение:
   * прерванная команда может оставить сервер в промежуточном состоянии.
   * Чтение, передача и ожидающая операция отменяются сразу.
   */
  async function cancel(operation: Operation): Promise<void> {
    const risky = operation.state === "running" && operation.kind !== "read" && !isTransfer(operation.command);
    if (risky) {
      const agreed = await confirmAction({
        title: t("operations.confirmCancel.title"),
        text: [t("operations.confirmCancel.text", { name: titleOf(operation), server: serverName(operation.serverId) || t("operations.list.noServer") })],
        confirmLabel: t("operations.confirmCancel.confirm"),
        cancelLabel: t("operations.confirmCancel.keep"),
      });
      if (!agreed) return;
    }
    cancelOperation(operation.id);
  }

  return { nameOf, titleOf, serverName, cancel };
}

/**
 * Сколько фоновое чтение остаётся вне строки операций. Обычное обновление
 * экрана короче, а зависшее пользователь должен увидеть и суметь отменить.
 */
export const backgroundQuietMs = 3000;

/**
 * Показывает ли строка операций эту операцию в момент `now`. Опись приложение
 * читает само, а ход обхода показывает список серверов; зависнуть им не даёт их
 * собственный срок.
 */
export function showsInBar(operation: Operation, now: number): boolean {
  if (operation.background && (operation.command === "read_inventory_part" || operation.command === "visit_server")) return false;
  return !operation.background || now - (operation.startedAt ?? operation.createdAt) >= backgroundQuietMs;
}

/** Что строка операций показывает в момент `now`: главная операция и счёт. */
export function summarize(active: readonly Operation[], now: number): { main: Operation | null; running: number; queued: number } {
  const shown = active.filter((operation) => showsInBar(operation, now));
  const running = shown.filter((operation) => operation.state === "running");
  return {
    main: running.find((operation) => operation.kind !== "read") ?? running[0] ?? shown[0] ?? null,
    running: running.length,
    queued: shown.length - running.length,
  };
}

/** Сводка для строки операций. */
export interface OperationSummary {
  /**
   * Самое давнее идущее действие или передача, иначе чтение, иначе первая
   * ожидающая. Короткое фоновое чтение сюда не попадает и в счёт не входит.
   */
  main: ComputedRef<Operation | null>;
  running: ComputedRef<number>;
  queued: ComputedRef<number>;
  /** Итоги, которых пользователь ещё не видел. */
  attention: ComputedRef<number>;
}

/** Считает, что показать в строке операций. */
export function useOperationSummary(): OperationSummary {
  // Часы идут, только пока есть фоновое чтение: без него сводка от времени не зависит.
  const now = useClock(() => operations.value.active.some((operation) => operation.background));
  const summary = computed(() => summarize(operations.value.active, now.value));
  return {
    main: computed(() => summary.value.main),
    running: computed(() => summary.value.running),
    queued: computed(() => summary.value.queued),
    attention: computed(() => operations.value.results.filter((result) => !result.seen).length),
  };
}

/** Текущее время, которое идёт, только пока есть что отсчитывать. */
export function useClock(ticking: () => boolean): Ref<number> {
  const now = ref(Date.now());
  let timer: number | undefined;
  watch(ticking, (value) => {
    window.clearInterval(timer);
    now.value = Date.now();
    if (value) timer = window.setInterval(() => { now.value = Date.now(); }, 1000);
  }, { immediate: true });
  onBeforeUnmount(() => { window.clearInterval(timer); });
  return now;
}
