<!-- Форма нового пароля пользователя. Введённое нигде не сохраняется и уходит вместе с формой. -->
<script setup lang="ts">
import { computed, onMounted, ref, shallowRef, useTemplateRef } from "vue";
import { useI18n } from "vue-i18n";
import type { AccountUser } from "@/shared/api/models";
import AccountForm from "./AccountForm.vue";
import { changePassword, failureLines, isUnfinished } from "./actions";
import FormField from "./FormField.vue";

const { serverId, user } = defineProps<{
  serverId: string;
  user: AccountUser;
  /** Что новый пароль сделает с закрытым входом. */
  effect: "staysClosed" | "opens" | null;
}>();
const emit = defineEmits<{ close: [] }>();
const { t } = useI18n();

const password = ref("");
const repeated = ref("");
const problem = shallowRef<readonly string[]>([]);
const saving = ref(false);
const field = useTemplateRef("field");
const mismatch = computed(() => repeated.value !== "" && repeated.value !== password.value);
const ready = computed(() => password.value !== "" && repeated.value === password.value);

onMounted(() => { field.value?.focus(); });

/** Отправляет пароль. */
async function submit(): Promise<void> {
  if (saving.value || !ready.value) return;
  saving.value = true;
  problem.value = [];
  const result = await changePassword(serverId, user, password.value);
  saving.value = false;
  if (result.status === "failed") problem.value = failureLines(result.error);
  else if (result.status === "cancelled") problem.value = [t("accounts.outcome.cancelled")];
  if (!isUnfinished(result)) emit("close");
}
</script>

<template>
  <AccountForm :title="t('accounts.form.passwordTitle', { name: user.name })" :submit-label="t('accounts.form.passwordSubmit')" :dirty="password !== ''" :saving="saving" :ready="ready" :problem="problem" @submit="submit" @close="emit('close')">
    <p class="muted">{{ t("accounts.form.passwordHint") }}</p>
    <p v-if="effect" class="warning" data-users="password-effect">{{ t(`accounts.form.passwordEffect.${effect}`) }}</p>
    <FormField ref="field" v-model="password" type="password" :label="t('accounts.form.newPassword')" :readonly="saving" autocomplete="new-password" data-users="form-password" />
    <FormField v-model="repeated" type="password" :label="t('accounts.form.repeat')" :error="mismatch ? t('accounts.form.mismatch') : ''" :readonly="saving" autocomplete="new-password" data-users="form-repeat" />
  </AccountForm>
</template>

<style scoped>
@layer components {
  .muted {
    color: var(--muted);
  }

  .warning {
    padding: 8px 12px;
    border-radius: 6px;
    background: var(--warn-soft);
    color: var(--warn);
  }
}
</style>
