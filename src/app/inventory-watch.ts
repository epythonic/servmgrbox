/**
 * Когда читать опись: один раз за сеанс, вскоре после подключения. Части читаются
 * по одной: они делят соединение с экранами, и открытый раздел ждёт не дольше
 * одной.
 */
import { onScopeDispose, watch } from "vue";
import { inventoryParts } from "@/features/inventory/search";
import { useInventory } from "@/features/inventory/store";
import type { InventoryPart } from "@/shared/api/models";
import { endSessionAfter, sessionOf } from "@/shared/api/sessions";
import { OperationCancelledError } from "@/shared/lib/operation-queue";
import { useWorkspace } from "./workspace";

/** Сколько ждать после подключения: сначала читает раздел, который открыл пользователь. */
export const inventoryDelayMs = 2000;

/** Чтение описи одного сеанса. */
export interface InventoryPass {
  stop: () => void;
}

/**
 * Начинает чтение описи: часть за частью, пока его не остановят. Ошибка — это
 * потерянное соединение, отмена или вопрос без ответа: остальные части с ним тоже
 * не прочитать, и проход на этом закончен.
 */
export function startInventoryPass(read: (part: InventoryPart) => Promise<void>, delayMs = inventoryDelayMs): InventoryPass {
  let stopped = false;
  const timer = setTimeout(() => {
    void (async () => {
      for (const part of inventoryParts) {
        if (stopped) return;
        await read(part);
      }
    })().catch(() => { stopped = true; });
  }, delayMs);
  return {
    stop() {
      stopped = true;
      clearTimeout(timer);
    },
  };
}

/** Читает опись каждого подключённого сервера, пока жив компонент. */
export function useInventoryWatch(): void {
  const inventory = useInventory();
  const workspace = useWorkspace();
  /** Чтения по серверам и начало сеанса, для которого каждое начато. */
  const passes = new Map<string, { openedAt: string; pass: InventoryPass }>();

  /**
   * Читает часть описи в сеансе, начатом в `at`. Кнопку «Прочитать от root» могут
   * нажать посреди прохода: её чтение важнее, его ждут, а прочитанное им в этом
   * сеансе не перечитывают.
   */
  async function readPart(serverId: string, part: InventoryPart, at: string, since: number): Promise<void> {
    for (;;) {
      await inventory.rootRead(serverId, part);
      const session = sessionOf(serverId);
      if (session?.state !== "connected" || session.connectedAt !== at) return;
      const known = inventory.recordsOf(serverId).find((record) => record.part === part);
      if (known?.asRoot && (known.readAt ?? 0) >= since) return;
      try {
        await inventory.read(serverId, part);
        return;
      } catch (error) {
        if (error instanceof OperationCancelledError && inventory.rootRead(serverId, part)) continue;
        endSessionAfter(serverId, error);
        throw error;
      }
    }
  }

  /** Прекращает чтение описи сервера. */
  function forget(serverId: string): void {
    passes.get(serverId)?.pass.stop();
    passes.delete(serverId);
    inventory.stop(serverId);
  }

  watch(
    () => workspace.tabs.flatMap(({ serverId }) => {
      const session = sessionOf(serverId);
      return session?.state === "connected" ? [{ serverId, at: session.connectedAt }] : [];
    }),
    (connected) => {
      for (const [serverId, { openedAt }] of [...passes]) if (!connected.some((item) => item.serverId === serverId && item.at === openedAt)) forget(serverId);
      for (const { serverId, at } of connected) {
        if (passes.has(serverId)) continue;
        const since = Date.now();
        // Удачное подключение сняло с сервера прежнюю неудачу обхода.
        void inventory.loadVisits();
        const pass = startInventoryPass((part) => readPart(serverId, part, at, since));
        passes.set(serverId, { openedAt: at, pass });
      }
    },
    { immediate: true },
  );
  onScopeDispose(() => { for (const serverId of [...passes.keys()]) forget(serverId); });
}
