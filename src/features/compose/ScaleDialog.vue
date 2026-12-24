<!-- Окно числа копий службы. Закрывается сразу: дальше ход и итог показывает страница проекта. -->
<script setup lang="ts">
import { computed, onBeforeUnmount, onMounted, ref, useTemplateRef } from "vue";
import { useI18n } from "vue-i18n";
import { useFormatters } from "@/shared/i18n/format";
import { holdNavigation } from "@/shared/lib/navigation-lock";
import AppButton from "@/shared/ui/AppButton.vue";
import ModalDialog from "@/shared/ui/ModalDialog.vue";
import { maxReplicas } from "./projects";

const { service, count } = defineProps<{
  service: string;
  /** Сколько копий есть сейчас. */
  count: number;
}>();
const emit = defineEmits<{ close: []; submit: [replicas: number] }>();
const { t } = useI18n();
const format = useFormatters();
/** Пустое поле даёт пустую строку, а не ноль. */
const typed = ref<number | "">(count || 1);
const field = useTemplateRef("field");
const valid = computed(() => typed.value !== "" && Number.isInteger(typed.value) && typed.value >= 1 && typed.value <= maxReplicas);

let release: (() => void) | undefined;
onMounted(() => {
  release = holdNavigation();
  field.value?.select();
});
onBeforeUnmount(() => release?.());

/** Отправляет число, если оно годится. */
function submit(): void {
  if (valid.value && typed.value !== "") emit("submit", typed.value);
}
</script>

<template>
  <ModalDialog :label="t('compose.scale.title', { name: service })" data-compose="scale-dialog" @close="emit('close')">
    <form class="form" @submit.prevent="submit">
      <h2>{{ t("compose.scale.title", { name: service }) }}</h2>
      <label class="field">
        <span>{{ t("compose.scale.count") }}</span>
        <input ref="field" v-model="typed" type="number" min="1" :max="maxReplicas" step="1" data-compose="scale-count" />
      </label>
      <p class="muted">{{ t("compose.scale.hint", { count: format.number(count) }) }}</p>
      <div class="actions">
        <AppButton data-compose="scale-cancel" @click="emit('close')">{{ t("compose.scale.cancel") }}</AppButton>
        <AppButton variant="primary" type="submit" :disabled="!valid || typed === count" data-compose="scale-submit">{{ t("compose.scale.submit") }}</AppButton>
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
    overflow-wrap: anywhere;
  }

  .field {
    display: flex;
    flex-direction: column;
    gap: 4px;

    & input {
      width: 120px;
      min-height: 32px;
      padding: 0 10px;
      border: 1px solid var(--line-strong);
      border-radius: 6px;
      background: var(--bg);
    }
  }

  .muted {
    color: var(--muted);
  }

  .actions {
    display: flex;
    justify-content: flex-end;
    gap: 8px;
  }
}
</style>
