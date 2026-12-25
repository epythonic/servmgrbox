<!-- Почему состояние входа неизвестно и просьба проверить его снова. -->
<script setup lang="ts">
import { computed } from "vue";
import { useI18n } from "vue-i18n";
import type { AccountLogins } from "@/shared/api/models";
import { errorText } from "@/shared/lib/error-text";
import AppButton from "@/shared/ui/AppButton.vue";

const { logins, error } = defineProps<{
  logins: AccountLogins | null;
  /** Ошибка последнего чтения; `null`, если оно удалось. */
  error: unknown;
  reading: boolean;
}>();
const emit = defineEmits<{ again: [] }>();
const { t } = useI18n();

/** Что сказать; `null`, если состояние прочитано или ещё читается впервые. */
const gap = computed(() => {
  if (error !== null) return { title: t("accounts.gap.failed"), detail: errorText(error) };
  return logins?.status === "unknown" ? { title: t(`accounts.gap.${logins.reason}`), detail: logins.detail } : null;
});
</script>

<template>
  <div v-if="gap" class="gap" role="status" data-users="gap">
    <div class="words">
      <p>{{ gap.title }}</p>
      <p v-if="gap.detail" class="detail">{{ t("operations.serverMessage") }}: {{ gap.detail }}</p>
    </div>
    <AppButton icon="refresh" :disabled="reading" data-users="gap-again" @click="emit('again')">{{ t("accounts.gap.again") }}</AppButton>
  </div>
</template>

<style scoped>
@layer components {
  .gap {
    display: flex;
    flex: none;
    align-items: center;
    gap: 12px;
    padding: 8px 12px;
    border-radius: 6px;
    background: var(--warn-soft);
    color: var(--warn);
    overflow-wrap: anywhere;
  }

  .words {
    display: flex;
    flex: 1;
    flex-direction: column;
    gap: 4px;
    min-width: 0;
  }

  .detail {
    color: var(--text);
    white-space: pre-wrap;
  }
}
</style>
