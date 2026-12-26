<!-- Смена мастер-пароля. Нынешний проверяет бэкенд; при отказе набранное остаётся. -->
<script setup lang="ts">
import { ref } from "vue";
import { useI18n } from "vue-i18n";
import type { CredentialStatus } from "@/shared/api/models";
import { changeMasterPassword } from "@/shared/api/vault";
import { newPasswordProblem } from "@/shared/lib/master-password";
import AppButton from "@/shared/ui/AppButton.vue";
import TextField from "@/shared/ui/TextField.vue";

const { busy } = defineProps<{ busy: boolean }>();
const emit = defineEmits<{ cancel: []; submitted: [command: Promise<CredentialStatus>] }>();
const { t } = useI18n();
const current = ref("");
const next = ref("");
const repeated = ref("");
/** Чем плох новый пароль: слишком короткий или повторён с ошибкой. */
const wrong = ref<ReturnType<typeof newPasswordProblem>>(null);

/** Проверяет новый пароль и просит сменить. */
function submit(): void {
  if (busy) return;
  wrong.value = newPasswordProblem(next.value, repeated.value);
  if (!wrong.value) emit("submitted", changeMasterPassword(current.value, next.value));
}
</script>

<template>
  <form class="form" novalidate data-vault="change-form" @submit.prevent="submit">
    <h3>{{ t("vault.change.title") }}</h3>
    <TextField v-model="current" type="password" autofocus autocomplete="current-password" :readonly="busy" :label="t('vault.fields.current')" data-vault="current" />
    <TextField v-model="next" type="password" autocomplete="new-password" :readonly="busy" :label="t('vault.fields.next')" :hint="t('vault.fields.lengthHint')" :error="wrong === 'tooShort' ? t('vault.failure.tooShort') : ''" data-vault="next" />
    <TextField v-model="repeated" type="password" autocomplete="new-password" :readonly="busy" :label="t('vault.fields.repeat')" :error="wrong === 'mismatch' ? t('vault.failure.mismatch') : ''" data-vault="repeat" />
    <div class="actions">
      <AppButton :disabled="busy" data-vault="cancel" @click="emit('cancel')">{{ t("vault.cancel") }}</AppButton>
      <AppButton type="submit" variant="primary" :disabled="busy" data-vault="submit">{{ t("vault.change.submit") }}</AppButton>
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

  .actions {
    display: flex;
    flex-wrap: wrap;
    justify-content: flex-end;
    gap: 8px;
  }
}
</style>
