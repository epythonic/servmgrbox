<!-- Выбранная группа: участники, что она даёт и удаление, если оно возможно. -->
<script setup lang="ts">
import { computed } from "vue";
import { useI18n } from "vue-i18n";
import type { AccountGroup } from "@/shared/api/models";
import AppButton from "@/shared/ui/AppButton.vue";
import { powerOf } from "./accounts";
import RecordDetails from "./RecordDetails.vue";

const { group } = defineProps<{ group: AccountGroup; acting: boolean }>();
const emit = defineEmits<{ remove: []; clear: [] }>();
const { t } = useI18n();

const removable = computed(() => group.local && group.gid !== 0 && !group.primaryOf.length);
const notes = computed(() => [
  ...(powerOf([group.name]).length ? [t("accounts.details.powerNote")] : []),
  ...(group.primaryOf.length ? [t("accounts.details.primaryGroupNote", { names: group.primaryOf.join(", ") })] : []),
  ...(group.local ? [] : [t("accounts.details.isNetworkGroup")]),
  ...(group.system ? [t("accounts.details.systemGroup")] : []),
]);
const facts = computed(() => [
  { id: "members", label: t("accounts.details.members"), value: group.members.join(", ") || t("accounts.details.nobody") },
  ...(group.primaryOf.length ? [{ id: "primaryOf", label: t("accounts.details.primaryOf"), value: group.primaryOf.join(", ") }] : []),
]);
</script>

<template>
  <RecordDetails :name="group.name" :notes="notes" :facts="facts" @clear="emit('clear')">
    <AppButton v-if="removable" icon="trash" :disabled="acting" data-users="remove-group" @click="emit('remove')">{{ t("accounts.details.remove") }}</AppButton>
  </RecordDetails>
</template>
