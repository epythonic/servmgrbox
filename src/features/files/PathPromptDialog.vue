<!--
  Окно с просьбой ввести локальный путь текстом. Показывается, только когда
  системное окно выбора файла не открылось: без этого на такой системе нельзя
  было бы ни загрузить, ни скачать.
-->
<script setup lang="ts">
import { onBeforeUnmount, onMounted, ref, useTemplateRef } from "vue";
import { useI18n } from "vue-i18n";
import AppButton from "@/shared/ui/AppButton.vue";
import ModalDialog from "@/shared/ui/ModalDialog.vue";
import { holdNavigation } from "@/shared/lib/navigation-lock";
import { pathPrompt, type PathPrompt } from "./transfers";

const { prompt } = defineProps<{ prompt: PathPrompt }>();
const { t } = useI18n();
const path = ref("");
const field = useTemplateRef("field");

/** Окно держит навигацию: путь относится к серверу, на котором спросили. */
let release: (() => void) | undefined;
onMounted(() => {
  release = holdNavigation();
  field.value?.focus();
});
onBeforeUnmount(() => {
  release?.();
  // Экран убрали с открытым окном (сеанс закрылся): ждущий ответа получает отказ.
  if (pathPrompt.value === prompt) prompt.answer(null);
});
</script>

<template>
  <ModalDialog :label="prompt.title" data-files="path-prompt" @close="prompt.answer(null)">
    <form class="form" @submit.prevent="prompt.answer(path)">
      <h2>{{ prompt.title }}</h2>
      <p class="note">{{ t("files.transfer.pickFailed") }}</p>
      <label class="field">
        <span>{{ prompt.label }}</span>
        <input ref="field" v-model="path" type="text" :placeholder="prompt.placeholder" autocomplete="off" autocapitalize="off" spellcheck="false" data-files="path-input" />
      </label>
      <div class="actions">
        <AppButton @click="prompt.answer(null)">{{ t("files.transfer.cancel") }}</AppButton>
        <AppButton variant="primary" type="submit" :disabled="path.trim() === ''" data-files="path-submit">{{ t("files.transfer.submit") }}</AppButton>
      </div>
    </form>
  </ModalDialog>
</template>

<style scoped>
@layer components {
  .form {
    display: flex;
    flex-direction: column;
    gap: 12px;
    padding: 20px;
  }

  h2 {
    font-size: 16px;
    font-weight: 600;
  }

  .note {
    color: var(--muted);
  }

  .field {
    display: flex;
    flex-direction: column;
    gap: 4px;

    & input {
      min-height: 32px;
      padding: 0 10px;
      border: 1px solid var(--line-strong);
      border-radius: 6px;
      background: var(--bg);
      font-family: var(--mono);
    }
  }

  .actions {
    display: flex;
    justify-content: flex-end;
    gap: 8px;
  }
}
</style>
