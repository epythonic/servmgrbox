<!-- Форма оболочки: предлагает те, что есть на сервере, но принимает и другой путь. -->
<script setup lang="ts">
import { computed, onMounted, ref, shallowRef, useTemplateRef, watch } from "vue";
import { useI18n } from "vue-i18n";
import type { AccountUser } from "@/shared/api/models";
import { useAgentLogins } from "@/shared/lib/agent-logins";
import AccountForm from "./AccountForm.vue";
import { changeShell, failureLines, isUnfinished, reasonOf } from "./actions";
import FormField from "./FormField.vue";

const { serverId, user } = defineProps<{
  serverId: string;
  user: AccountUser;
  /** Под этим пользователем приложение подключено. */
  own: boolean;
  shells: readonly string[];
}>();
const emit = defineEmits<{ close: [] }>();
const { t } = useI18n();
const agentLogins = useAgentLogins();

const shell = ref(user.shell);
const wrong = ref("");
const problem = shallowRef<readonly string[]>([]);
const saving = ref(false);
const field = useTemplateRef("field");
const dirty = computed(() => shell.value.trim() !== user.shell);

onMounted(() => { field.value?.focus(); });
watch(shell, () => { wrong.value = ""; });

/** Отправляет оболочку. */
async function submit(): Promise<void> {
  if (saving.value || !dirty.value || !shell.value.trim()) return;
  saving.value = true;
  [wrong.value, problem.value] = ["", []];
  const result = await changeShell(serverId, user, shell.value.trim());
  saving.value = false;
  if (result.status === "failed") {
    const lines = failureLines(result.error);
    if (["badShell", "shellMissing", "ownShell"].includes(reasonOf(result.error) ?? "")) wrong.value = lines.join(" ");
    else problem.value = lines;
  } else if (result.status === "cancelled") problem.value = [t("accounts.outcome.cancelled")];
  if (!isUnfinished(result)) emit("close");
}
</script>

<template>
  <AccountForm :title="t('accounts.form.shellTitle', { name: user.name })" :submit-label="t('accounts.form.shellSubmit')" :dirty="dirty" :saving="saving" :ready="dirty && shell.trim() !== ''" :problem="problem" @submit="submit" @close="emit('close')">
    <FormField ref="field" v-model="shell" :label="t('accounts.form.shell')" :hint="t('accounts.form.shellHint')" :error="wrong" :options="shells" :readonly="saving" data-users="form-shell" />
    <p v-if="own" class="muted" data-users="shell-own">{{ [t("accounts.form.shellOwn"), ...agentLogins.checkWarning(serverId)].join(" ") }}</p>
  </AccountForm>
</template>

<style scoped>
@layer components {
  .muted {
    color: var(--muted);
  }
}
</style>
