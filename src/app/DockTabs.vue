<!--
  Вкладки нижней панели: терминалы и журналы сервера, чья вкладка выбрана сверху.
  Щелчок и Enter выбирают вкладку, Delete и средняя кнопка закрывают.
-->
<script setup lang="ts">
import { computed, nextTick, onBeforeUnmount, onMounted, useTemplateRef, watch } from "vue";
import { useI18n } from "vue-i18n";
import AppIcon from "@/shared/ui/AppIcon.vue";
import { useDock } from "./dock";

const { t } = useI18n();
const dock = useDock();
const list = useTemplateRef("list");

const tabs = computed(() => dock.shown.map((tab) => ({ ...tab, title: dock.titleOf(tab) })));

/** Элементы вкладок по порядку. */
function elements(): HTMLElement[] {
  return [...(list.value?.querySelectorAll<HTMLElement>("[role=tab]") ?? [])];
}

/** Закрывает вкладку и ставит фокус на ту, что заняла её место. */
async function closeAndFocus(id: string, index: number): Promise<void> {
  await dock.close(id);
  await nextTick();
  elements().at(Math.min(index, tabs.value.length - 1))?.focus();
}

/** Управление с клавиатуры: стрелки переводят фокус, Enter выбирает. */
function onKeydown(event: KeyboardEvent, id: string, index: number): void {
  const step = { ArrowLeft: index - 1, ArrowRight: index + 1, Home: 0, End: tabs.value.length - 1 }[event.key];
  if (step !== undefined) elements()[Math.max(0, Math.min(tabs.value.length - 1, step))]?.focus();
  else if (event.key === "Enter" || event.key === " ") dock.select(id);
  else if (event.key === "Delete" || event.key === "Backspace") void closeAndFocus(id, index);
  else return;
  event.preventDefault();
}

/** Средняя кнопка закрывает вкладку. */
function onPointerdown(event: PointerEvent, id: string): void {
  if (event.button !== 1) return;
  event.preventDefault();
  void dock.close(id);
}

/** Прокручивает ленту к выбранной вкладке, если та за краем. */
function reveal(): void {
  elements().find((element) => element.dataset.dockTab === dock.activeId)?.scrollIntoView({ block: "nearest", inline: "nearest" });
}

// Выбранная вкладка не должна оставаться за краем: её могли открыть из дерева, а окно — сузить.
watch(() => dock.activeId, async () => { await nextTick(); reveal(); });
const resizing = new ResizeObserver(reveal);
onMounted(() => { if (list.value) resizing.observe(list.value); });
onBeforeUnmount(() => { resizing.disconnect(); });
</script>

<template>
  <div ref="list" class="dock-tabs" role="tablist" :aria-label="t('dock.tabs')">
    <div
      v-for="(tab, index) in tabs"
      :key="tab.id"
      role="tab"
      :class="['tab', { active: tab.id === dock.activeId }]"
      :data-dock-tab="tab.id"
      :data-dock-kind="tab.kind"
      :aria-selected="tab.id === dock.activeId"
      :aria-controls="`dock-pane-${tab.id}`"
      :tabindex="tab.id === dock.activeId ? 0 : -1"
      aria-keyshortcuts="Delete"
      :title="tab.title"
      @pointerdown="onPointerdown($event, tab.id)"
      @click="dock.select(tab.id)"
      @keydown="onKeydown($event, tab.id, index)"
    >
      <AppIcon :name="tab.kind === 'logs' ? 'logs' : 'terminalSmall'" :size="16" />
      <span class="title">{{ tab.title }}</span>
      <button type="button" class="close" tabindex="-1" :aria-label="t('dock.close', { name: tab.title })" :title="t('dock.close', { name: tab.title })" @pointerdown.stop @click.stop="dock.close(tab.id)">
        <AppIcon name="close" :size="12" />
      </button>
    </div>
  </div>
</template>

<style scoped>
@layer components {
  .dock-tabs {
    display: flex;
    flex: 1;
    min-width: 0;
    overflow-x: auto;
    scrollbar-width: none;
  }

  .tab {
    display: flex;
    flex: 0 0 auto;
    align-items: center;
    gap: 8px;
    max-width: 260px;
    padding: 0 6px 0 12px;
    border-right: 1px solid var(--line);
    color: var(--muted);
    font-size: 13px;
    cursor: default;
    user-select: none;

    &:hover {
      background: var(--hover);
    }

    &.active {
      background: var(--bg);
      box-shadow: inset 0 2px 0 var(--acc);
      color: var(--text);
    }
  }

  .title {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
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
