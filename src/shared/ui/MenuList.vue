<!--
  Открытый список меню: встаёт у заданного места экрана, забирает фокус, ходит
  по пунктам стрелками. Открывает и убирает его владелец — кнопка
  (`PopupMenu.vue`) или правый щелчок.
-->
<script setup lang="ts" generic="T extends string">
import { onBeforeUnmount, onMounted, ref, useTemplateRef } from "vue";
import AppIcon from "./AppIcon.vue";
import type { IconName } from "./icon-paths";

/** Пункт меню. */
export interface MenuItem<Id extends string> {
  id: Id;
  label: string;
  icon?: IconName;
  /** Клавиши, которые делают то же самое. */
  keys?: string;
  /** Почему пункт недоступен. Он остаётся в меню вместе с этой причиной. */
  unavailable?: string;
  selected?: boolean;
  /** Заголовок над пунктами, которые стоят подряд с тем же заголовком. */
  group?: string;
}

const { items, label, left, top, above = null, owner = null } = defineProps<{
  items: readonly MenuItem<T>[];
  label: string;
  /** Левый верхний угол меню; у края окна оно сдвигается, чтобы поместиться. */
  left: number;
  top: number;
  /** Где кончиться меню, если вниз от `top` оно не помещается, а сверху места больше: иначе оно закрыло бы свою кнопку. */
  above?: number | null;
  /** Щелчок внутри владельца меню не закрывает: владелец решает сам. */
  owner?: HTMLElement | null;
}>();
const emit = defineEmits<{
  select: [id: T];
  /** Меню пора убрать; `refocus` — вернуть фокус туда, откуда его открыли. */
  close: [refocus: boolean];
}>();
const menu = useTemplateRef("menu");
/** Место меню на экране: список внутри дерева прокручивается и обрезал бы его. */
const place = ref<{ left: string; top: string; maxHeight?: string }>({ left: "0px", top: "0px" });

/** Пункты, на которые можно встать. */
function focusable(): HTMLElement[] {
  return [...(menu.value?.querySelectorAll<HTMLElement>("[role=menuitem]") ?? [])];
}

/** Ходит по пунктам и закрывает меню с клавиатуры. */
function onKeydown(event: KeyboardEvent): void {
  if (event.key === "Escape" || event.key === "Tab") {
    if (event.key === "Escape") event.preventDefault();
    event.stopPropagation();
    emit("close", event.key === "Escape");
    return;
  }
  const targets = focusable();
  const index = targets.findIndex((item) => item === document.activeElement);
  const next = { ArrowDown: index + 1, ArrowUp: index - 1, Home: 0, End: targets.length - 1 }[event.key];
  if (next === undefined) return;
  event.preventDefault();
  event.stopPropagation();
  targets.at(next % targets.length)?.focus();
}

/** Выбирает пункт, если он доступен. */
function choose(item: MenuItem<T>): void {
  if (item.unavailable) return;
  emit("close", true);
  emit("select", item.id);
}

/** Щелчок мимо закрывает меню, не забирая фокус у того, по чему щёлкнули. */
function closeFromOutside(event: PointerEvent): void {
  if (event.target instanceof Node && !menu.value?.contains(event.target) && !owner?.contains(event.target)) emit("close", false);
}

onMounted(() => {
  document.addEventListener("pointerdown", closeFromOutside, true);
  if (!menu.value) return;
  const { offsetWidth, offsetHeight } = menu.value;
  const lowest = window.innerHeight - offsetHeight - 8;
  const upwards = above !== null && top > lowest && above > window.innerHeight - top;
  // Длинное меню кончается над кнопкой и прокручивается, а не накрывает её.
  const room = upwards ? above - 8 : window.innerHeight - 16;
  place.value = {
    left: `${Math.max(8, Math.min(left, window.innerWidth - offsetWidth - 8))}px`,
    top: `${Math.max(8, upwards ? above - Math.min(offsetHeight, room) : Math.min(top, lowest))}px`,
    maxHeight: `${room}px`,
  };
  focusable()[0]?.focus();
});
onBeforeUnmount(() => { document.removeEventListener("pointerdown", closeFromOutside, true); });
</script>

<template>
  <div ref="menu" class="menu" role="menu" :aria-label="label" :style="place" @keydown="onKeydown">
    <template v-for="(item, index) in items" :key="item.id">
      <!-- Заголовок входит в имя каждого пункта: программе чтения с экрана он иначе не слышен. -->
      <div v-if="item.group && item.group !== items[index - 1]?.group" class="group" aria-hidden="true">{{ item.group }}</div>
      <button type="button" role="menuitem" tabindex="-1" :class="['item', { selected: item.selected }]" :data-menu-item="item.id" :aria-disabled="Boolean(item.unavailable)" :aria-current="item.selected ? 'page' : undefined" :aria-label="item.group ? [item.group, item.label, item.unavailable].filter(Boolean).join(' · ') : undefined" @click="choose(item)">
        <AppIcon v-if="item.icon" :name="item.icon" :size="16" />
        <span class="text">
          <span>{{ item.label }}</span>
          <small v-if="item.unavailable">{{ item.unavailable }}</small>
        </span>
        <kbd v-if="item.keys">{{ item.keys }}</kbd>
      </button>
    </template>
  </div>
</template>

<style scoped>
@layer components {
  .menu {
    position: fixed;
    z-index: 60;
    display: flex;
    flex-direction: column;
    min-width: 200px;
    max-width: 300px;
    max-height: calc(100vh - 16px);
    overflow-y: auto;
    padding: 6px;
    border: 1px solid var(--line);
    border-radius: 8px;
    background: var(--panel);
    box-shadow: var(--shadow);
  }

  .group {
    padding: 8px 10px 4px;
    color: var(--muted);
    font-size: 13px;
    font-weight: 600;
    overflow-wrap: anywhere;
  }

  .item {
    display: flex;
    flex: none;
    align-items: center;
    gap: 10px;
    min-height: 34px;
    padding: 4px 10px;
    border-radius: 6px;

    &:hover,
    &:focus-visible {
      background: var(--hover);
    }

    &.selected {
      background: var(--sel);
      font-weight: 600;
    }

    &[aria-disabled="true"] {
      color: var(--muted);
      cursor: not-allowed;
    }
  }

  .text {
    display: flex;
    flex-direction: column;
    min-width: 0;
    overflow-wrap: anywhere;
  }

  kbd {
    margin-left: auto;
    padding-left: 16px;
    color: var(--muted);
    font: inherit;
    font-size: 13px;
    white-space: nowrap;
  }

  small {
    color: var(--muted);
    font-size: 13px;
    font-weight: 400;
  }
}
</style>
