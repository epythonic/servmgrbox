<!-- Форма новой группы. -->
<script setup lang="ts">
import { onMounted, ref, shallowRef, useTemplateRef, watch } from "vue";
import { useI18n } from "vue-i18n";
import AccountForm from "./AccountForm.vue";
import { createGroup, failureLines, isUnfinished, reasonOf } from "./actions";
import FormField from "./FormField.vue";

const { serverId } = defineProps<{ serverId: string }>();
const emit = defineEmits<{ close: [] }>();
const { t } = useI18n();

const name = ref("");
const wrong = ref("");
const problem = shallowRef<readonly string[]>([]);
const saving = ref(false);
const field = useTemplateRef("field");

onMounted(() => { field.value?.focus(); });
watch(name, () => { wrong.value = ""; });

/** Создаёт группу. */
async function submit(): Promise<void> {
  if (saving.value || !name.value.trim()) return;
  saving.value = true;
  [wrong.value, problem.value] = ["", []];
  const result = await createGroup(serverId, name.value.trim());
  saving.value = false;
  if (result.status === "failed") {
    const lines = failureLines(result.error);
    if (["badName", "nameTaken"].includes(reasonOf(result.error) ?? "")) wrong.value = lines.join(" ");
    else problem.value = lines;
  } else if (result.status === "cancelled") problem.value = [t("accounts.outcome.cancelled")];
  if (!isUnfinished(result)) emit("close");
}
</script>

<template>
  <AccountForm :title="t('accounts.form.groupTitle')" :submit-label="t('accounts.form.groupSubmit')" :dirty="name.trim() !== ''" :saving="saving" :ready="name.trim() !== ''" :problem="problem" @submit="submit" @close="emit('close')">
    <FormField ref="field" v-model="name" :label="t('accounts.form.name')" :hint="t('accounts.form.nameHint')" :error="wrong" :readonly="saving" data-users="form-name" />
  </AccountForm>
</template>
