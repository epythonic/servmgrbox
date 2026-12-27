<!--
  Форма групп пользователя. Открывается с нынешним составом и до записи
  показывает, что добавится и что уберётся.
-->
<script setup lang="ts">
import { computed, ref, shallowRef } from "vue";
import { useI18n } from "vue-i18n";
import type { AccountGroup, AccountUser } from "@/shared/api/models";
import { useAgentLogins } from "@/shared/lib/agent-logins";
import { groupChange } from "./accounts";
import AccountForm from "./AccountForm.vue";
import { changeGroups, failureLines, isUnfinished } from "./actions";
import GroupPicker from "./GroupPicker.vue";
import { useAccounts } from "./store";

const { serverId, user, groups } = defineProps<{
  serverId: string;
  /** Запись, какой она была при открытии формы: с ней сверяется сервер. */
  user: AccountUser;
  groups: readonly AccountGroup[];
}>();
const emit = defineEmits<{ close: [] }>();
const { t } = useI18n();

/** Группы своей записи приложение проверяет новым входом. */
const warning = computed(() => (useAccounts().stateOf(serverId).list?.active === user.name ? useAgentLogins().checkWarning(serverId) : []));
const before = user.supplementaryGroups;
/** Основная группа остаётся всегда, поэтому её в списке нет. */
const offered = computed(() => groups.filter((group) => group.name !== user.primaryGroup));
const chosen = ref<string[]>([...before]);
const problem = shallowRef<readonly string[]>([]);
const saving = ref(false);
const change = computed(() => groupChange(before, chosen.value));
const dirty = computed(() => change.value.added.length + change.value.removed.length > 0);

/** Отправляет новый состав. */
async function submit(): Promise<void> {
  if (saving.value || !dirty.value) return;
  saving.value = true;
  problem.value = [];
  const result = await changeGroups(serverId, user, [...chosen.value]);
  saving.value = false;
  if (result.status === "failed") problem.value = failureLines(result.error);
  else if (result.status === "cancelled") problem.value = [t("accounts.outcome.cancelled")];
  if (!isUnfinished(result)) emit("close");
}
</script>

<template>
  <AccountForm :title="t('accounts.form.groupsTitle', { name: user.name })" :submit-label="t('accounts.form.groupsSubmit')" :dirty="dirty" :saving="saving" :ready="dirty" :problem="problem" @submit="submit" @close="emit('close')">
    <p v-if="user.primaryGroup" class="muted">{{ t("accounts.form.primary", { name: user.primaryGroup }) }}</p>
    <GroupPicker v-model="chosen" :groups="offered" :disabled="saving" />
    <div class="change" role="status" data-users="change">
      <p v-if="change.added.length">{{ t("accounts.form.adding", { names: change.added.join(", ") }) }}</p>
      <p v-if="change.removed.length">{{ t("accounts.form.removing", { names: change.removed.join(", ") }) }}</p>
      <p v-if="!dirty" class="muted">{{ t("accounts.form.unchanged") }}</p>
    </div>
    <p class="muted">{{ t("accounts.form.relogin") }}</p>
    <p v-for="line in warning" :key="line" class="muted" data-users="groups-agent">{{ line }}</p>
  </AccountForm>
</template>

<style scoped>
@layer components {
  .change {
    min-height: 3em;
    overflow-wrap: anywhere;
  }

  .muted {
    color: var(--muted);
  }
}
</style>
