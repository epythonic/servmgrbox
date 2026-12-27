<!--
  Кнопка с выпадающим меню. Содержимое кнопки — слот `button`, пункты приходят
  списком. Как ведёт себя открытое меню, решает `MenuList.vue`.
-->
<script setup lang="ts" generic="T extends string">
import { ref, useId, useTemplateRef } from "vue";
import MenuList, { type MenuItem } from "./MenuList.vue";

const { items, label, buttonClass = "" } = defineProps<{ items: readonly MenuItem<T>[]; label: string; buttonClass?: string }>();
const emit = defineEmits<{ select: [id: T] }>();
const root = useTemplateRef("root");
const button = useTemplateRef("button");
const menuId = useId();
/** Угол открытого меню; `null`, пока оно закрыто. */
const corner = ref<{ left: number; top: number; above: number } | null>(null);

/** Открывает меню под кнопкой, у нижнего края окна — над ней, или закрывает открытое. */
function toggle(): void {
  if (corner.value) { corner.value = null; return; }
  const anchor = button.value?.getBoundingClientRect();
  if (anchor) corner.value = { left: anchor.left, top: anchor.bottom + 4, above: anchor.top - 4 };
}

/** Закрывает меню; `refocus` возвращает фокус на кнопку. */
function hide(refocus: boolean): void {
  corner.value = null;
  if (refocus) button.value?.focus();
}
</script>

<template>
  <div ref="root" class="popup-menu">
    <button ref="button" type="button" :class="buttonClass" :aria-label="label" :title="label" aria-haspopup="menu" :aria-expanded="corner !== null" :aria-controls="corner ? menuId : undefined" @click="toggle">
      <slot name="button" />
    </button>
    <MenuList v-if="corner" :id="menuId" :items="items" :label="label" :left="corner.left" :top="corner.top" :above="corner.above" :owner="root" @close="hide" @select="emit('select', $event)" />
  </div>
</template>
