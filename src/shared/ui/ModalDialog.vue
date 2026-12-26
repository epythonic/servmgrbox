<!--
  Окно поверх каркаса. Пока оно на экране, остальное недоступно: фокус
  удерживает сам элемент <dialog>. Показано всё время, пока существует, поэтому
  снаружи им управляет `v-if`. Окна ложатся друг на друга: вопрос операции
  встаёт поверх формы, и форма под ним остаётся как была.

  Escape перехватывается на нажатии, а не на событии `cancel`: второе нажатие
  подряд WebKit отменить не даёт, и окно закрылось бы вместе с набранным.
-->
<script lang="ts">
/** Открытые окна снизу вверх: Escape достаётся только верхнему. */
const opened: symbol[] = [];
</script>

<script setup lang="ts">
import { onBeforeUnmount, onMounted, useTemplateRef } from "vue";

const { sticky = false } = defineProps<{
  label: string;
  /** Щелчок мимо окна его не закрывает: в нём набранное или вопрос, на который нужен ответ. */
  sticky?: boolean;
}>();
const emit = defineEmits<{ close: [] }>();
const dialog = useTemplateRef("dialog");
const self = Symbol("dialog");
let leaving = false;

onMounted(() => {
  opened.push(self);
  dialog.value?.showModal();
  window.addEventListener("keydown", onKeydown);
});

onBeforeUnmount(() => {
  leaving = true;
  opened.splice(opened.indexOf(self), 1);
  window.removeEventListener("keydown", onKeydown);
  // Закрытие, а не только удаление, возвращает фокус туда, где он был.
  dialog.value?.close();
});

/** Просит закрыть окно по Escape, если клавишу не забрал элемент внутри. */
function onKeydown(event: KeyboardEvent): void {
  if (event.key !== "Escape" || event.defaultPrevented || event.isComposing || opened.at(-1) !== self) return;
  event.preventDefault();
  emit("close");
}

/** Браузер закрыл окно сам: решать это может только тот, кто его открыл. */
function reopen(): void {
  if (!leaving) dialog.value?.showModal();
}

/** Щелчок по затемнению приходит самому <dialog>, а по содержимому — его потомкам. */
function closeFromBackdrop(event: MouseEvent): void {
  if (!sticky && event.target === dialog.value) emit("close");
}
</script>

<template>
  <dialog ref="dialog" class="modal-dialog" :aria-label="label" @cancel.prevent="emit('close')" @close="reopen" @mousedown="closeFromBackdrop">
    <div class="body">
      <slot />
    </div>
  </dialog>
</template>

<style scoped>
@layer components {
  .modal-dialog {
    width: min(560px, calc(100vw - 32px));
    max-height: calc(100vh - 32px);
    padding: 0;
    overflow: hidden;
    border: 1px solid var(--line);
    border-radius: 10px;
    background: var(--panel);
    color: var(--text);
    box-shadow: var(--shadow);

    &::backdrop {
      background: rgb(6 20 15 / 55%);
    }
  }

  .body {
    display: flex;
    flex-direction: column;
    max-height: calc(100vh - 34px);
  }
}
</style>
