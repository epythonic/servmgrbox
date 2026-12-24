<!--
  Окно вопроса каркаса (`confirm.ts`). Escape и щелчок мимо окна означают
  отказ; фокус стоит на кнопке отказа, чтобы Enter не согласился за пользователя.
-->
<script setup lang="ts">
import AppButton from "./AppButton.vue";
import { openConfirm } from "./confirm";
import ModalDialog from "./ModalDialog.vue";
</script>

<template>
  <ModalDialog v-if="openConfirm" :label="openConfirm.title" data-shell="confirm" @close="openConfirm.answer(false)">
    <div class="confirm">
      <h2>{{ openConfirm.title }}</h2>
      <p v-for="paragraph in openConfirm.text" :key="paragraph">{{ paragraph }}</p>
      <div class="actions">
        <AppButton autofocus :variant="openConfirm.danger ? 'primary' : 'plain'" data-shell="confirm-no" @click="openConfirm.answer(false)">{{ openConfirm.cancelLabel }}</AppButton>
        <AppButton :variant="openConfirm.danger ? 'plain' : 'primary'" :class="{ danger: openConfirm.danger }" data-shell="confirm-yes" @click="openConfirm.answer(true)">{{ openConfirm.confirmLabel }}</AppButton>
      </div>
    </div>
  </ModalDialog>
</template>

<style scoped>
@layer components {
  .confirm {
    display: flex;
    flex-direction: column;
    gap: 12px;
    padding: 20px;

    h2 {
      font-size: 17px;
      font-weight: 600;
    }

    p {
      color: var(--muted);
      line-height: 1.5;
      overflow-wrap: anywhere;
    }
  }

  .actions {
    display: flex;
    justify-content: flex-end;
    gap: 8px;
    margin-top: 8px;

    & .danger {
      border-color: var(--err);
      color: var(--err);
    }
  }
}
</style>
