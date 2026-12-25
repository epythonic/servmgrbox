<!--
  Форма нового пользователя. Что видно без сервера, проверяет бэкенд местной
  командой до отправки; отказ сервера называет поле, а введённое остаётся.
-->
<script setup lang="ts">
import { computed, onMounted, ref, shallowRef, useTemplateRef, watch } from "vue";
import { useI18n } from "vue-i18n";
import type { AccountList, AccountReason, NewAccount } from "@/shared/api/models";
import AccountForm from "./AccountForm.vue";
import { checkNew, createUser, failureLines, isUnfinished, reasonOf } from "./actions";
import FormField from "./FormField.vue";
import GroupPicker from "./GroupPicker.vue";

const { serverId, list } = defineProps<{ serverId: string; list: AccountList }>();
const emit = defineEmits<{ close: [] }>();
const { t } = useI18n();

/** Поле, под которым показать причину; остальные причины стоят внизу формы. */
type Field = "name" | "password" | "home" | "shell";
const fieldOf: Partial<Record<AccountReason, Field>> = {
  badName: "name", nameTaken: "name", groupNameTaken: "name", badPassword: "password", badHome: "home", homeExists: "home",
  homeParentMissing: "home", badShell: "shell", shellMissing: "shell",
};

const name = ref("");
const access = ref<"password" | "key">("password");
const password = ref("");
const repeated = ref("");
const home = ref("");
const shell = ref("");
const groups = ref<string[]>([]);
const wrong = shallowRef<Partial<Record<Field, string>>>({});
const problem = shallowRef<readonly string[]>([]);
const saving = ref(false);
const nameField = useTemplateRef("nameField");

const byPassword = computed(() => access.value === "password");
const mismatch = computed(() => byPassword.value && repeated.value !== "" && repeated.value !== password.value);
const dirty = computed(() => [name.value, password.value, home.value].some(Boolean) || groups.value.length > 0);
const ready = computed(() => name.value.trim() !== "" && (!byPassword.value || (password.value !== "" && repeated.value === password.value)));

onMounted(() => { nameField.value?.focus(); });
// Причина относится к прежнему вводу: исправленное поле ошибочным не остаётся.
watch(name, () => { wrong.value = { ...wrong.value, name: "" }; });
watch(home, () => { wrong.value = { ...wrong.value, home: "" }; });
watch(shell, () => { wrong.value = { ...wrong.value, shell: "" }; });
watch(password, () => { wrong.value = { ...wrong.value, password: "" }; });

/** Показывает отказ под его полем или внизу формы. */
function refuse(error: unknown): void {
  const lines = failureLines(error);
  const reason = reasonOf(error);
  const field = reason === null ? undefined : fieldOf[reason];
  if (field) wrong.value = { [field]: lines.join(" ") };
  else problem.value = lines;
}

/** Проверяет поля и создаёт пользователя. */
async function submit(): Promise<void> {
  if (saving.value || !ready.value) return;
  const input: NewAccount = { name: name.value.trim(), home: home.value.trim(), shell: shell.value, groups: [...groups.value], password: byPassword.value ? password.value : null };
  saving.value = true;
  [wrong.value, problem.value] = [{}, []];
  try {
    await checkNew(input);
    const result = await createUser(serverId, input);
    if (result.status === "failed") refuse(result.error);
    else if (result.status === "cancelled") problem.value = [t("accounts.outcome.cancelled")];
    if (!isUnfinished(result)) emit("close");
  } catch (error) {
    refuse(error);
  } finally {
    saving.value = false;
  }
}
</script>

<template>
  <AccountForm :title="t('accounts.form.userTitle')" :submit-label="t('accounts.form.userSubmit')" :dirty="dirty" :saving="saving" :ready="ready" :problem="problem" @submit="submit" @close="emit('close')">
    <FormField ref="nameField" v-model="name" :label="t('accounts.form.name')" :hint="t('accounts.form.nameHint')" :error="wrong.name" :readonly="saving" data-users="form-name" />

    <fieldset class="access" :disabled="saving">
      <legend>{{ t("accounts.form.access") }}</legend>
      <label class="choice"><input v-model="access" type="radio" name="account-access" value="password" data-users="access-password" />{{ t("accounts.form.byPassword") }}</label>
      <label class="choice"><input v-model="access" type="radio" name="account-access" value="key" data-users="access-key" />{{ t("accounts.form.byKey") }}</label>
    </fieldset>
    <template v-if="byPassword">
      <FormField v-model="password" type="password" :label="t('accounts.form.password')" :error="wrong.password" :readonly="saving" autocomplete="new-password" data-users="form-password" />
      <FormField v-model="repeated" type="password" :label="t('accounts.form.repeat')" :error="mismatch ? t('accounts.form.mismatch') : ''" :readonly="saving" autocomplete="new-password" data-users="form-repeat" />
    </template>
    <p v-else class="muted" data-users="key-hint">{{ t("accounts.form.byKeyHint") }}</p>

    <GroupPicker v-model="groups" :groups="list.groups" :disabled="saving" />
    <FormField v-model="home" :label="t('accounts.form.home')" :hint="t('accounts.form.homeHint', { name: name.trim() || 'ivan' })" :error="wrong.home" :readonly="saving" data-users="form-home" />
    <div class="field">
      <label for="account-shell">{{ t("accounts.form.shell") }}</label>
      <select id="account-shell" v-model="shell" :disabled="saving" data-users="form-shell">
        <option value="">{{ t("accounts.form.shellDefault") }}</option>
        <option v-for="option in list.shells" :key="option" :value="option">{{ option }}</option>
      </select>
      <p class="error" role="status">{{ wrong.shell }}</p>
    </div>
  </AccountForm>
</template>

<style scoped>
@layer components {
  .access {
    display: flex;
    flex-wrap: wrap;
    gap: 6px 20px;
    margin: 0;
    padding: 0;
    border: 0;

    & legend {
      margin-block-end: 6px;
      padding: 0;
    }
  }

  .choice {
    display: flex;
    align-items: center;
    gap: 8px;
  }

  .field {
    display: flex;
    flex-direction: column;
    gap: 6px;

    & select {
      width: 100%;
      min-height: 32px;
      padding: 6px 10px;
      border: 1px solid var(--line-strong);
      border-radius: 6px;
      background: var(--bg);
    }
  }

  .muted {
    color: var(--muted);
  }

  .error {
    min-height: 1.5em;
    color: var(--err);
  }
}
</style>
