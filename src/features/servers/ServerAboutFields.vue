<!-- Что помогает найти сервер и вспомнить, зачем он: метки, заметки, избранное. Соединений это не касается. -->
<script setup lang="ts">
import { useI18n } from "vue-i18n";
import type { ServerField } from "@/shared/api/models";
import TextAreaField from "@/shared/ui/TextAreaField.vue";
import TextField from "@/shared/ui/TextField.vue";
import FormSection from "./FormSection.vue";
import type { ServerFields } from "./server-form";

defineProps<{ errors: Partial<Record<ServerField, string>> }>();
const fields = defineModel<ServerFields>("fields", { required: true });
const emit = defineEmits<{ touched: [field: ServerField] }>();
const { t } = useI18n();
</script>

<template>
  <FormSection :title="t('servers.form.about')">
    <TextField v-model="fields.tags" :label="t('servers.form.tags')" :hint="t('servers.form.tagsHint')" data-server-field="tags" />
    <TextAreaField v-model="fields.notes" :label="t('servers.form.notes')" :error="errors.notes" data-server-field="notes" @input="emit('touched', 'notes')" />
    <label class="favorite">
      <input v-model="fields.favorite" type="checkbox" data-server-field="favorite" />
      <span>{{ t("servers.form.favorite") }}</span>
    </label>
  </FormSection>
</template>

<style scoped>
@layer components {
  .favorite {
    display: flex;
    align-items: center;
    gap: 8px;

    & input {
      accent-color: var(--acc);
    }
  }
}
</style>
