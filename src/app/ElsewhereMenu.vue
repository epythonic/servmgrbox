<!--
  Терминалы и журналы, которые открыты не на показанном сервере: их число в нижней
  строке и список по серверам. Вывода здесь нет, и набирать некуда: выбор строки
  переходит на вкладку её сервера.
-->
<script setup lang="ts">
import { computed, nextTick } from "vue";
import { useI18n } from "vue-i18n";
import { navigationHeld } from "@/shared/lib/navigation-lock";
import { questionOpen } from "@/shared/lib/questions";
import type { MenuItem } from "@/shared/ui/MenuList.vue";
import PopupMenu from "@/shared/ui/PopupMenu.vue";
import { useDock } from "./dock";
import { useWorkspace } from "./workspace";

const { t } = useI18n();
const dock = useDock();
const workspace = useWorkspace();

/** Строка кнопки: в списке серверов «других» нет, там показанного сервера нет вовсе. */
const text = computed(() => t(workspace.activeId === null ? "dock.onServers" : "dock.elsewhere", { count: dock.elsewhere.length }));
/** Имя кнопки: в строке нет места сказать, что именно посчитано. */
const name = computed(() => (workspace.activeId === null ? text.value : `${text.value}. ${t("dock.tabs")}`));
/** Вкладки по серверам, серверы в порядке их вкладок сверху. */
const items = computed(() => workspace.tabs.flatMap(({ serverId }) => dock.elsewhere.filter((tab) => tab.serverId === serverId)).map((tab): MenuItem<string> => ({
  id: tab.id,
  group: dock.serverName(tab.serverId),
  label: dock.titleOf(tab),
  icon: tab.kind === "logs" ? "logs" : "terminalSmall",
  unavailable: questionOpen.value || navigationHeld.value ? t("dock.held") : undefined,
})));

/**
 * Переходит к выбранному. Терминал заберёт ввод сам, а журналу он не нужен: фокус
 * встаёт на его вкладку, потому что кнопка этого меню могла исчезнуть.
 */
async function open(id: string): Promise<void> {
  workspace.openDockTab(id);
  await nextTick();
  if (dock.active?.id === id && dock.active.kind === "logs") document.querySelector<HTMLElement>(`[data-dock-tab="${id}"]`)?.focus();
}
</script>

<template>
  <PopupMenu class="elsewhere" :items="items" :label="name" button-class="elsewhere-button" data-shell="dock-elsewhere" @select="open">
    <template #button>{{ text }}</template>
  </PopupMenu>
</template>

<style scoped>
@layer components {
  .elsewhere {
    flex: none;
  }

  .elsewhere :deep(.elsewhere-button) {
    height: 22px;
    padding: 0 8px;
    border-radius: 4px;
    color: var(--acc);
    font-weight: 600;
    white-space: nowrap;

    &:hover {
      background: var(--hover);
    }
  }
}
</style>
