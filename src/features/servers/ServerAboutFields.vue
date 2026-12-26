<!-- Что помогает найти сервер и вспомнить, зачем он: метки, заметки, избранное. Соединений это не касается. -->
<script setup lang="ts">
import { useId } from "vue";
import { useI18n } from "vue-i18n";
import type { ServerField } from "@/shared/api/models";
import TextField from "@/shared/ui/TextField.vue";
import FormSection from "./FormSection.vue";
import type { ServerFields } from "./server-form";

defineProps<{ errors: Partial<Record<ServerField, string>> }>();
const fields = defineModel<ServerFields>("fields", { required: true });
const emit = defineEmits<{ touched: [field: ServerField] }>();
const { t } = useI18n();
const id = useId();
</script>

<template>
  <FormSection :title="t('servers.form.about')">
    <TextField v-model="fields.tags" :label="t('servers.form.tags')" :hint="t('servers.form.tagsHint')" data-server-field="tags" />
    <div class="notes">
      <label :for="id">{{ t("servers.form.notes") }}</label>
      <textarea :id="id" v-model="fields.notes" rows="4" :aria-invalid="Boolean(errors.notes)" :aria-describedby="`${id}-error`" data-server-field="notes" @input="emit('touched', 'notes')" />
      <p :id="`${id}-error`" class="error" role="status">{{ errors.notes }}</p>
    </div>
    <label class="favorite">
      <input v-model="fields.favorite" type="checkbox" data-server-field="favorite" />
      <span>{{ t("servers.form.favorite") }}</span>
    </label>
  </FormSection>
</template>

<style scoped>
@layer components {
  .notes {
    display: flex;
    flex-direction: column;
    gap: 6px;

    & textarea {
      width: 100%;
      padding: 8px 10px;
      border: 1px solid var(--line-strong);
      border-radius: 6px;
      background: var(--bg);
      line-height: 1.5;
      resize: vertical;
    }
  }

  .error {
    color: var(--err);

    &:empty {
      display: none;
    }
  }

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
