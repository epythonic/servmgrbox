<!--
  Фраза нового ключа. Обычный путь — с фразой: пароль сервера лежал в
  зашифрованном хранилище, а файл ключа без неё открыт любому, кто его получит.
-->
<script setup lang="ts">
import { useI18n } from "vue-i18n";
import TextField from "@/shared/ui/TextField.vue";
import type { NewKeyPhrase } from "./new-key";

const { errors } = defineProps<{
  errors: { phrase: string; repeated: string };
}>();
const fields = defineModel<NewKeyPhrase>({ required: true });
const { t } = useI18n();
</script>

<template>
  <div class="new-key">
    <template v-if="!fields.bare">
      <TextField v-model="fields.phrase" type="password" autocomplete="new-password" :label="t('keys.switch.phraseNew')" :hint="t('keys.switch.phraseHint')" :error="errors.phrase" data-switch="phrase-new" />
      <TextField v-model="fields.repeated" type="password" autocomplete="new-password" :label="t('keys.switch.phraseRepeat')" :error="errors.repeated" data-switch="phrase-repeat" />
    </template>
    <label class="bare"><input v-model="fields.bare" type="checkbox" data-switch="bare" /> <span>{{ t("keys.switch.bare") }}</span></label>
    <p v-if="fields.bare" class="warning" role="status" data-switch="bare-warning">{{ t("keys.switch.bareWarning") }}</p>
  </div>
</template>

<style scoped>
@layer components {
  .new-key {
    display: flex;
    flex-direction: column;
    gap: 12px;
  }

  .bare {
    display: flex;
    align-items: baseline;
    gap: 8px;

    & input {
      accent-color: var(--acc);
    }
  }

  .warning {
    padding: 8px 12px;
    border-radius: 6px;
    background: var(--warn-soft);
    color: var(--warn);
  }
}
</style>
