<!--
  Нижняя панель под разделом: вкладки терминалов и журналов, граница, которой
  меняют высоту, и кнопки. Содержимое вкладок всех серверов на месте всегда, а видна
  одна, выбранная у показанного сервера: терминал живёт столько же, сколько вкладка.
-->
<script setup lang="ts">
import { computed, ref, useTemplateRef } from "vue";
import { useI18n } from "vue-i18n";
import LogPane from "@/features/logs/LogPane.vue";
import TerminalPane from "@/features/terminal/TerminalPane.vue";
import { useServers } from "@/features/servers/store";
import AppButton from "@/shared/ui/AppButton.vue";
import { minDockHeight, useDock } from "./dock";
import DockTabs from "./DockTabs.vue";
import { useWorkspace } from "./workspace";

/** На сколько точек стрелка сдвигает границу. */
const keyStep = 24;
/** Сколько места всегда остаётся разделу над панелью, точек; то же число в стилях. */
const sectionRoom = 120;

const { t } = useI18n();
const dock = useDock();
const workspace = useWorkspace();
const servers = useServers();
const panel = useTemplateRef("panel");

/** Где начали тянуть границу; `null`, пока её не тянут. */
const drag = ref<{ y: number; height: number } | null>(null);
/** Высота во время перетаскивания: сохраняется только итог. */
const dragged = ref<number | null>(null);
const height = computed(() => dragged.value ?? dock.height);

/** Высота, которая поместится в окно. */
function fitting(value: number): number {
  const room = (panel.value?.parentElement?.clientHeight ?? Infinity) - sectionRoom;
  return Math.max(minDockHeight, Math.min(room, value));
}

/** Берётся за границу. Начало — видимая высота: сохранённая могла не поместиться в окно. */
function onPointerdown(event: PointerEvent): void {
  if (event.button !== 0 || !panel.value || !(event.currentTarget instanceof HTMLElement)) return;
  event.currentTarget.setPointerCapture(event.pointerId);
  drag.value = { y: event.clientY, height: panel.value.offsetHeight };
}

/** Тянет границу за указателем. */
function onPointermove(event: PointerEvent): void {
  if (drag.value) dragged.value = fitting(drag.value.height + drag.value.y - event.clientY);
}

/** Отпускает границу и запоминает высоту. */
function onPointerup(): void {
  if (dragged.value !== null) dock.height = dragged.value;
  drag.value = null;
  dragged.value = null;
}

/** Двигает границу стрелками. */
function onKeydown(event: KeyboardEvent): void {
  const step = { ArrowUp: keyStep, ArrowDown: -keyStep }[event.key];
  if (step === undefined || !panel.value) return;
  event.preventDefault();
  dock.height = fitting(panel.value.offsetHeight + step);
}
</script>

<template>
  <section v-show="dock.visible" ref="panel" :class="['dock', dock.mode]" :style="{ '--dock-height': `${height}px` }" :aria-label="t('dock.label')" data-shell="dock">
    <div
      v-if="dock.mode !== 'maximized'"
      class="edge"
      role="separator"
      aria-orientation="horizontal"
      tabindex="0"
      :aria-label="t('dock.height')"
      :aria-valuenow="Math.round(height)"
      :aria-valuemin="minDockHeight"
      data-shell="dock-edge"
      @pointerdown="onPointerdown"
      @pointermove="onPointermove"
      @pointerup="onPointerup"
      @pointercancel="onPointerup"
      @keydown="onKeydown"
    />
    <div class="bar">
      <DockTabs />
      <div class="tools">
        <AppButton v-if="dock.active" variant="quiet" icon="plus" :label="t('dock.newTerminal', { server: dock.serverName(dock.active.serverId) })" data-shell="dock-new" @click="workspace.openTerminal(dock.active.serverId)" />
        <AppButton variant="quiet" :icon="dock.mode === 'maximized' ? 'restore' : 'maximize'" :label="dock.mode === 'maximized' ? t('dock.restore') : t('dock.maximize')" data-shell="dock-maximize" @click="dock.toggleMaximized" />
        <AppButton variant="quiet" icon="down" :label="t('dock.collapse')" data-shell="dock-collapse" @click="dock.toggle" />
      </div>
    </div>
    <template v-for="tab in dock.tabs" :key="tab.id">
      <LogPane v-if="tab.kind === 'logs'" v-show="tab.id === dock.activeId" :id="`dock-pane-${tab.id}`" role="tabpanel" :tab-id="tab.id" :server="servers.find(tab.serverId)" :visible="dock.visible && tab.id === dock.activeId" />
      <TerminalPane
        v-else
        v-show="tab.id === dock.activeId"
        :id="`dock-pane-${tab.id}`"
        role="tabpanel"
        :tab-id="tab.id"
        :server="servers.find(tab.serverId)"
        :visible="dock.visible && tab.id === dock.activeId"
        :wanted="tab.id === dock.focusId"
        @focused="dock.focused(tab.id)"
      />
    </template>
  </section>
</template>

<style scoped>
@layer components {
  .dock {
    position: relative;
    display: flex;
    flex: none;
    flex-direction: column;
    min-width: 0;
    height: var(--dock-height);
    min-height: 160px;
    max-height: calc(100% - 120px);
    border-top: 1px solid var(--line-strong);
    background: var(--panel);

    &.maximized {
      flex: 1;
      max-height: none;
      border-top: 0;
    }
  }

  .edge {
    position: absolute;
    z-index: 1;
    top: -4px;
    right: 0;
    left: 0;
    height: 8px;
    cursor: ns-resize;
    touch-action: none;

    &:hover,
    &:focus-visible {
      background: var(--acc);
      opacity: 0.5;
    }
  }

  .bar {
    display: flex;
    flex: none;
    height: 34px;
    border-bottom: 1px solid var(--line);
  }

  .tools {
    display: flex;
    flex: none;
    align-items: center;
    padding: 0 6px;
  }
}
</style>
