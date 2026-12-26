<!--
  Сброс хранилища. Мастер-пароль не нужен: сюда приходят и те, кто его забыл.
  От случайного согласия защищает слово, которое надо набрать.
-->
<script setup lang="ts">
import { computed, ref } from "vue";
import { useI18n } from "vue-i18n";
import type { CredentialStatus } from "@/shared/api/models";
import { resetVault } from "@/shared/api/vault";
import AppButton from "@/shared/ui/AppButton.vue";
import TextField from "@/shared/ui/TextField.vue";

const { busy } = defineProps<{ busy: boolean }>();
const emit = defineEmits<{ cancel: []; submitted: [command: Promise<CredentialStatus>] }>();
const { t } = useI18n();
const typed = ref("");
const agreed = computed(() => typed.value.trim().toLocaleLowerCase() === t("vault.reset.word").toLocaleLowerCase());

/** Просит удалить всё, если слово набрано. */
function submit(): void {
  if (!busy && agreed.value) emit("submitted", resetVault());
}
</script>

<template>
  <form class="form" data-vault="reset-form" @submit.prevent="submit">
    <h3>{{ t("vault.reset.title") }}</h3>
    <p>{{ t("vault.reset.text") }}</p>
    <TextField v-model="typed" autofocus :readonly="busy" :label="t('vault.reset.label', { word: t('vault.reset.word') })" data-vault="word" />
    <div class="actions">
      <AppButton variant="primary" :disabled="busy" data-vault="cancel" @click="emit('cancel')">{{ t("vault.reset.keep") }}</AppButton>
      <AppButton type="submit" class="danger" :disabled="busy || !agreed" data-vault="submit">{{ t("vault.reset.submit") }}</AppButton>
    </div>
  </form>
</template>

<style scoped>
@layer components {
  .form {
    display: flex;
    flex-direction: column;
    gap: 12px;
  }

  h3 {
    font-size: 14px;
    font-weight: 600;
  }

  p {
    color: var(--muted);
  }

  .actions {
    display: flex;
    flex-wrap: wrap;
    justify-content: flex-end;
    gap: 8px;

    & .danger:not(:disabled) {
      border-color: var(--err);
      color: var(--err);
    }
  }
}
</style>
