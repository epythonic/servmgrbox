<!--
  Кнопка с выпадающим меню. Содержимое кнопки — слот `button`, пункты приходят
  списком. Стрелки ходят по пунктам, Escape и щелчок мимо закрывают меню.
-->
<script setup lang="ts" generic="T extends string">
import { nextTick, onBeforeUnmount, ref, useId, useTemplateRef, watch } from "vue";
import AppIcon from "./AppIcon.vue";
import type { IconName } from "./icon-paths";

/** Пункт меню. */
export interface MenuItem<Id extends string> {
  id: Id;
  label: string;
  icon?: IconName;
  /** Почему пункт недоступен. Он остаётся в меню вместе с этой причиной. */
  unavailable?: string;
  selected?: boolean;
}

const { items, label, buttonClass = "" } = defineProps<{ items: readonly MenuItem<T>[]; label: string; buttonClass?: string }>();
const emit = defineEmits<{ select: [id: T] }>();
const open = ref(false);
const root = useTemplateRef("root");
const button = useTemplateRef("button");
const menu = useTemplateRef("menu");
const menuId = useId();
/** Место меню на экране: список внутри дерева прокручивается и обрезал бы его. */
const place = ref({ left: "0px", top: "0px" });

/** Пункты, на которые можно встать. */
function focusable(): HTMLElement[] {
  return [...(menu.value?.querySelectorAll<HTMLElement>("[role=menuitem]") ?? [])];
}

/** Открывает меню рядом с кнопкой и ставит фокус на первый пункт. */
async function show(): Promise<void> {
  open.value = true;
  await nextTick();
  if (!button.value || !menu.value) return;
  const anchor = button.value.getBoundingClientRect();
  const { offsetWidth, offsetHeight } = menu.value;
  place.value = {
    left: `${Math.max(8, Math.min(anchor.left, window.innerWidth - offsetWidth - 8))}px`,
    top: `${Math.max(8, Math.min(anchor.bottom + 4, window.innerHeight - offsetHeight - 8))}px`,
  };
  focusable()[0]?.focus();
}

/** Закрывает меню; `refocus` возвращает фокус на кнопку. */
function hide(refocus = false): void {
  open.value = false;
  if (refocus) button.value?.focus();
}

/** Ходит по пунктам и закрывает меню с клавиатуры. */
function onKeydown(event: KeyboardEvent): void {
  if (!open.value) return;
  if (event.key === "Escape" || event.key === "Tab") {
    if (event.key === "Escape") event.preventDefault();
    event.stopPropagation();
    hide(event.key === "Escape");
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
  hide(true);
  emit("select", item.id);
}

/** Щелчок мимо закрывает меню, не забирая фокус у того, по чему щёлкнули. */
function closeFromOutside(event: PointerEvent): void {
  if (event.target instanceof Node && !root.value?.contains(event.target)) hide();
}

watch(open, (value) => {
  if (value) document.addEventListener("pointerdown", closeFromOutside, true);
  else document.removeEventListener("pointerdown", closeFromOutside, true);
});
onBeforeUnmount(() => { document.removeEventListener("pointerdown", closeFromOutside, true); });
</script>

<template>
  <div ref="root" class="popup-menu" @keydown="onKeydown">
    <button ref="button" type="button" :class="buttonClass" :aria-label="label" :title="label" aria-haspopup="menu" :aria-expanded="open" :aria-controls="open ? menuId : undefined" @click="open ? hide() : show()">
      <slot name="button" />
    </button>
    <div v-if="open" :id="menuId" ref="menu" class="menu" role="menu" :aria-label="label" :style="place">
      <button v-for="item in items" :key="item.id" type="button" role="menuitem" tabindex="-1" :class="['item', { selected: item.selected }]" :data-menu-item="item.id" :aria-disabled="Boolean(item.unavailable)" :aria-current="item.selected ? 'page' : undefined" @click="choose(item)">
        <AppIcon v-if="item.icon" :name="item.icon" :size="16" />
        <span class="text">
          <span>{{ item.label }}</span>
          <small v-if="item.unavailable">{{ item.unavailable }}</small>
        </span>
      </button>
    </div>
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
    padding: 6px;
    border: 1px solid var(--line);
    border-radius: 8px;
    background: var(--panel);
    box-shadow: var(--shadow);
  }

  .item {
    display: flex;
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
  }

  small {
    color: var(--muted);
    font-size: 13px;
    font-weight: 400;
  }
}
</style>
