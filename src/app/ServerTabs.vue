<!--
  Вкладки открытых серверов. Щелчок и Enter выбирают вкладку, Delete закрывает,
  перетаскивание и Alt со стрелками меняют порядок.
-->
<script setup lang="ts">
import { computed, nextTick, ref, useTemplateRef, watch } from "vue";
import { useI18n } from "vue-i18n";
import ProblemMark from "@/features/problems/ProblemMark.vue";
import { useProblems } from "@/features/problems/store";
import { useServers } from "@/features/servers/store";
import { isConnected } from "@/shared/api/sessions";
import AppIcon from "@/shared/ui/AppIcon.vue";
import StatusDot from "@/shared/ui/StatusDot.vue";
import { useWorkspace } from "./workspace";

/** Сколько пикселей надо провести, чтобы щелчок стал перетаскиванием. */
const dragThreshold = 6;

const { t } = useI18n();
const workspace = useWorkspace();
const servers = useServers();
const problems = useProblems();
const list = useTemplateRef("list");

const tabs = computed(() =>
  workspace.tabs.flatMap(({ serverId }) => {
    const server = servers.find(serverId);
    return server ? [{ id: serverId, name: server.name, group: server.groupName ?? "", connected: isConnected(serverId), problem: problems.levelOf(serverId) }] : [];
  }),
);

/** Элементы вкладок по порядку. */
function elements(): HTMLElement[] {
  return [...(list.value?.querySelectorAll<HTMLElement>("[role=tab]") ?? [])];
}

/** Ставит фокус на вкладку, когда порядок на экране уже обновился. */
async function focusTab(index: number): Promise<void> {
  await nextTick();
  elements().at(index)?.focus();
}

/** Закрывает вкладку и ставит фокус на ту, что заняла её место. Вкладка остаётся, если пользователь передумал. */
async function closeAndFocus(id: string, index: number): Promise<void> {
  if (await workspace.closeTab(id)) await focusTab(Math.min(index, tabs.value.length - 1));
}

/** Управление с клавиатуры. Стрелки только переводят фокус: выбор вкладки перечитывает раздел. */
function onKeydown(event: KeyboardEvent, id: string, index: number): void {
  const step = { ArrowLeft: -1, ArrowRight: 1 }[event.key];
  if (step !== undefined) {
    const target = Math.max(0, Math.min(tabs.value.length - 1, index + step));
    if (event.altKey) workspace.moveTab(id, target);
    void focusTab(target);
  } else if (event.key === "Enter" || event.key === " ") workspace.activate(id);
  else if (event.key === "Delete" || event.key === "Backspace") void closeAndFocus(id, index);
  else return;
  event.preventDefault();
}

/** Перетаскиваемая вкладка; `moved` — указатель ушёл дальше порога. */
const drag = ref<{ id: string; startX: number; moved: boolean } | null>(null);

/**
 * Начинает следить за указателем. После перетаскивания щелчок достаётся списку,
 * который захватил указатель, поэтому вкладка от него не выбирается.
 */
function onPointerdown(event: PointerEvent, id: string): void {
  if (event.button === 1) {
    event.preventDefault();
    void workspace.closeTab(id);
  }
  if (event.button === 0) drag.value = { id, startX: event.clientX, moved: false };
}

/** Переставляет вкладку, когда указатель переходит середину соседней. */
function onPointermove(event: PointerEvent): void {
  const current = drag.value;
  if (!current || !list.value) return;
  // Кнопку отпустили за пределами полосы, и `pointerup` сюда не пришёл: пока
  // указатель не захвачен, полоса его не получает.
  if ((event.buttons & 1) === 0) {
    drag.value = null;
    return;
  }
  if (!current.moved) {
    if (Math.abs(event.clientX - current.startX) < dragThreshold) return;
    current.moved = true;
    list.value.setPointerCapture(event.pointerId);
  }
  const others = elements().filter((element) => element.dataset.tab !== current.id);
  const position = others.filter((element) => {
    const { left, width } = element.getBoundingClientRect();
    return event.clientX > left + width / 2;
  }).length;
  workspace.moveTab(current.id, position);
}

// Выбранная вкладка не должна оставаться за краем: её могли открыть из палитры.
watch(() => workspace.activeId, async (id) => {
  await nextTick();
  elements().find((element) => element.dataset.tab === id)?.scrollIntoView({ block: "nearest", inline: "nearest" });
});
</script>

<template>
  <div ref="list" class="server-tabs" role="tablist" :aria-label="t('tabs.label')" @pointermove="onPointermove" @pointerup="drag = null" @pointercancel="drag = null">
    <div
      v-for="(tab, index) in tabs"
      :key="tab.id"
      role="tab"
      :class="['tab', { active: tab.id === workspace.activeId, dragging: drag?.moved && drag.id === tab.id }]"
      :data-tab="tab.id"
      :aria-selected="tab.id === workspace.activeId"
      :tabindex="tab.id === workspace.activeId || (workspace.activeId === null && index === 0) ? 0 : -1"
      aria-keyshortcuts="Alt+ArrowLeft Alt+ArrowRight Delete"
      :title="`${tab.name}\n${t('tabs.keys')}`"
      @pointerdown="onPointerdown($event, tab.id)"
      @click="workspace.activate(tab.id)"
      @keydown="onKeydown($event, tab.id, index)"
    >
      <StatusDot :connected="tab.connected" />
      <span class="name">{{ tab.name }}</span>
      <ProblemMark v-if="tab.problem" :level="tab.problem" :size="14" />
      <span v-if="tab.group" class="group">{{ tab.group }}</span>
      <button type="button" class="close" tabindex="-1" :aria-label="t('tabs.close', { name: tab.name })" :title="t('tabs.close', { name: tab.name })" @pointerdown.stop @click.stop="workspace.closeTab(tab.id)">
        <AppIcon name="close" :size="12" />
      </button>
    </div>
  </div>
</template>

<style scoped>
@layer components {
  .server-tabs {
    display: flex;
    min-width: 0;
    overflow-x: auto;
    scrollbar-width: none;
    touch-action: pan-x;
  }

  .tab {
    display: flex;
    flex: 0 0 auto;
    align-items: center;
    gap: 8px;
    max-width: 240px;
    padding: 0 8px 0 14px;
    border-right: 1px solid var(--line);
    color: var(--muted);
    cursor: default;
    user-select: none;

    &:hover {
      background: var(--hover);
    }

    &.active {
      background: var(--bg);
      box-shadow: inset 0 2px 0 var(--acc);
      color: var(--text);
      font-weight: 600;
    }

    &.dragging {
      opacity: 0.6;
    }
  }

  .name,
  .group {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  .group {
    flex-shrink: 4;
    color: var(--muted);
    font-size: 13px;
    font-weight: 400;
  }

  .close {
    display: grid;
    flex: none;
    place-items: center;
    width: 22px;
    height: 22px;
    border-radius: 4px;
    color: var(--muted);

    &:hover {
      background: var(--raise);
      color: var(--text);
    }
  }
}
</style>
