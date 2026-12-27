<!--
  Карточка сервера: что о нём знает только владелец. Всё необязательно и
  соединений не касается. День — обычный текст: системное поле даты в WebKit
  показывает незаполненным сегодняшнее число, и пустое читалось бы как «копии
  проверены сегодня».
-->
<script setup lang="ts">
import { useI18n } from "vue-i18n";
import type { ServerField } from "@/shared/api/models";
import AppButton from "@/shared/ui/AppButton.vue";
import TextAreaField from "@/shared/ui/TextAreaField.vue";
import TextField from "@/shared/ui/TextField.vue";
import FormSection from "./FormSection.vue";
import { dayOf, type ServerFields } from "./server-form";

defineProps<{ errors: Partial<Record<ServerField, string>> }>();
const fields = defineModel<ServerFields>("fields", { required: true });
const emit = defineEmits<{ touched: [field: ServerField] }>();
const { t } = useI18n();

/** Отмечает, что копии проверены сегодня. */
function checkedToday(): void {
  fields.value.card.backupCheckedOn = dayOf(new Date());
  emit("touched", "backupCheckedOn");
}
</script>

<template>
  <FormSection :title="t('servers.card.title')">
    <p class="note">{{ t("servers.card.note") }}</p>
    <div class="grid">
      <TextField v-model="fields.card.responsible" :label="t('servers.card.responsible')" :error="errors.responsible" data-server-field="responsible" @input="emit('touched', 'responsible')" />
      <TextField v-model="fields.card.hosting" :label="t('servers.card.hosting')" :error="errors.hosting" data-server-field="hosting" @input="emit('touched', 'hosting')" />
      <TextField v-model="fields.card.backupPlace" :label="t('servers.card.backupPlace')" :error="errors.backupPlace" data-server-field="backupPlace" @input="emit('touched', 'backupPlace')" />
      <div class="day">
        <TextField v-model="fields.card.backupCheckedOn" class="mono" :hint="t('servers.card.dayHint')" :label="t('servers.card.backupCheckedOn')" :error="errors.backupCheckedOn" data-server-field="backupCheckedOn" @input="emit('touched', 'backupCheckedOn')" />
        <AppButton data-server-form="checked-today" @click="checkedToday">{{ t("servers.card.today") }}</AppButton>
      </div>
    </div>
    <TextAreaField v-model="fields.card.caution" :rows="2" :label="t('servers.card.caution')" :hint="t('servers.card.cautionHint')" :error="errors.caution" data-server-field="caution" @input="emit('touched', 'caution')" />
  </FormSection>
</template>

<style scoped>
@layer components {
  .note {
    color: var(--muted);
  }

  .grid {
    display: grid;
    grid-template-columns: repeat(auto-fit, minmax(min(240px, 100%), 1fr));
    gap: 12px 16px;
  }

  .day {
    display: flex;
    /* Кнопка стоит вровень с полем: под ним бывают пояснение и ошибка. */
    align-items: flex-start;
    gap: 8px;

    & .text-field {
      flex: 1;
    }

    & .app-button {
      margin-top: 27px;
    }
  }
}
</style>
