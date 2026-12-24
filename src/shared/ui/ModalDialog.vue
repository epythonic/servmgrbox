<!--
  Окно поверх каркаса. Пока оно на экране, остальное недоступно: фокус
  удерживает сам элемент <dialog>, он же закрывается по Escape. Показано всё
  время, пока существует, поэтому снаружи им управляет `v-if`.

  Исключение — вопрос операции (мастер-пароль, ключ сервера): его показывает
  другой слой, и это окно заслонило бы его. На время вопроса окно прячется,
  а потом возвращается с тем же содержимым.
-->
<script setup lang="ts">
import { onMounted, useTemplateRef, watch } from "vue";
import { questionOpen } from "../lib/open-questions";

defineProps<{ label: string }>();
const emit = defineEmits<{ close: [] }>();
const dialog = useTemplateRef("dialog");

onMounted(() => {
  if (!questionOpen.value) dialog.value?.showModal();
});

watch(questionOpen, (asking) => {
  if (asking) dialog.value?.close();
  else if (!dialog.value?.open) dialog.value?.showModal();
});

/** Щелчок по затемнению приходит самому <dialog>, а по содержимому — его потомкам. */
function closeFromBackdrop(event: MouseEvent): void {
  if (event.target === dialog.value) emit("close");
}
</script>

<template>
  <dialog ref="dialog" class="modal-dialog" :aria-label="label" @cancel.prevent="emit('close')" @mousedown="closeFromBackdrop">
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
