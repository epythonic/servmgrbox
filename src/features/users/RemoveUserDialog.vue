<!--
  Вопрос об удалении пользователя: что удалится, что останется и отдельная
  отметка, без которой домашний каталог не стирается. Закрытие окна ничего не
  удаляет.
-->
<script setup lang="ts">
import { computed, ref, shallowRef } from "vue";
import { useI18n } from "vue-i18n";
import type { AccountRemovalPlan } from "@/shared/api/models";
import { obstacleWords } from "./accounts";
import AccountForm from "./AccountForm.vue";
import { failureLines, isUnfinished, removeUser } from "./actions";

const { serverId, plan } = defineProps<{ serverId: string; plan: AccountRemovalPlan }>();
const emit = defineEmits<{ close: [] }>();
const { t } = useI18n();

const erase = ref(false);
const problem = shallowRef<readonly string[]>([]);
const saving = ref(false);
/** Что будет с каталогом, если стереть его нельзя. */
const kept = computed(() => {
  if (!plan.home) return t("accounts.form.noHome");
  return plan.homeKept && t("accounts.form.homeStays", { home: plan.home, reason: obstacleWords(plan.homeKept, plan.homeSharedWith) });
});

/** Удаляет пользователя. */
async function submit(): Promise<void> {
  if (saving.value) return;
  saving.value = true;
  problem.value = [];
  const result = await removeUser(serverId, plan, erase.value);
  saving.value = false;
  if (result.status === "failed") problem.value = failureLines(result.error);
  else if (result.status === "cancelled") problem.value = [t("accounts.outcome.cancelled")];
  if (!isUnfinished(result)) emit("close");
}
</script>

<template>
  <AccountForm :title="t('accounts.form.removeTitle', { name: plan.name })" :submit-label="t(erase ? 'accounts.form.removeEraseSubmit' : 'accounts.form.removeSubmit')" :dirty="false" :saving="saving" ready :problem="problem" danger @submit="submit" @close="emit('close')">
    <p data-users="removal-text">{{ t("accounts.form.removeText", { name: plan.name, uid: plan.uid }) }}</p>
    <p v-if="kept" data-users="home-kept">{{ kept }}</p>
    <div v-else>
      <label class="erase"><input v-model="erase" type="checkbox" :disabled="saving" data-users="erase-home" /><span>{{ t("accounts.form.eraseHome", { home: plan.home }) }}</span></label>
      <p class="muted">{{ t("accounts.form.eraseHint") }}</p>
    </div>
    <p v-if="plan.crontab" data-users="crontab">{{ t("accounts.form.crontab") }}</p>
  </AccountForm>
</template>

<style scoped>
@layer components {
  p,
  .erase {
    overflow-wrap: anywhere;
  }

  .erase {
    display: flex;
    align-items: baseline;
    gap: 8px;
    min-height: 28px;
  }

  .muted {
    color: var(--muted);
  }
}
</style>
