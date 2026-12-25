<!--
  Окно формы раздела: заголовок, поля, причина отказа и кнопки. Пока в форме
  есть введённое или идёт изменение, раздел и вкладку не сменить, а закрытие
  спрашивает.
-->
<script setup lang="ts">
import { onBeforeUnmount, onMounted } from "vue";
import { useI18n } from "vue-i18n";
import { holdNavigation } from "@/shared/lib/navigation-lock";
import AppButton from "@/shared/ui/AppButton.vue";
import { confirmAction } from "@/shared/ui/confirm";
import ModalDialog from "@/shared/ui/ModalDialog.vue";

const { dirty, saving } = defineProps<{
  title: string;
  submitLabel: string;
  /** Введено то, что жалко потерять. */
  dirty: boolean;
  saving: boolean;
  /** Можно ли отправлять. */
  ready: boolean;
  /** Почему не вышло; пусто, пока отказа не было. */
  problem: readonly string[];
  /** Согласие стирает данные: главная кнопка формы — отказ. */
  danger?: boolean;
}>();
const emit = defineEmits<{ submit: []; close: [] }>();
const { t } = useI18n();

let release: (() => void) | undefined;
onMounted(() => { release = holdNavigation(() => dirty || saving); });
onBeforeUnmount(() => release?.());

/** Закрывает форму; введённое без спроса не пропадает. */
async function close(): Promise<void> {
  if (saving) return;
  const agreed = !dirty || await confirmAction({ title: t("accounts.form.closeTitle"), text: [t("accounts.form.closeText")], confirmLabel: t("accounts.form.close"), cancelLabel: t("accounts.form.stay") });
  if (agreed) emit("close");
}
</script>

<template>
  <ModalDialog :label="title" data-users="form" @close="close">
    <form class="form" @submit.prevent="emit('submit')">
      <h2>{{ title }}</h2>
      <div class="fields"><slot /></div>
      <div v-if="problem.length" class="problem" role="alert" data-users="problem"><p v-for="line in problem" :key="line">{{ line }}</p></div>
      <div class="actions">
        <AppButton :variant="danger ? 'primary' : 'plain'" :disabled="saving" data-users="cancel" @click="close">{{ t("accounts.form.cancel") }}</AppButton>
        <AppButton :variant="danger ? 'plain' : 'primary'" :class="{ danger }" type="submit" :disabled="saving || !ready" data-users="submit">{{ submitLabel }}</AppButton>
      </div>
    </form>
  </ModalDialog>
</template>

<style scoped>
@layer components {
  .form {
    display: flex;
    flex-direction: column;
    gap: 14px;
    min-height: 0;
    padding: 20px;
  }

  h2 {
    font-size: 16px;
    font-weight: 600;
    overflow-wrap: anywhere;
  }

  /* Прокручиваются поля: заголовок, отказ и кнопки видны всегда. */
  .fields {
    display: flex;
    flex: 0 1 auto;
    flex-direction: column;
    gap: 14px;
    min-height: 0;
    margin-inline: -4px;
    padding-inline: 4px;
    overflow: auto;
  }

  .problem {
    max-height: 30vh;
    padding: 8px 12px;
    overflow: auto;
    border: 1px solid var(--err);
    border-radius: 6px;
    background: var(--err-soft);
    overflow-wrap: anywhere;
    white-space: pre-wrap;
  }

  .actions {
    display: flex;
    justify-content: flex-end;
    gap: 8px;
  }

  .danger {
    border-color: var(--err);
    color: var(--err);
  }
}
</style>
