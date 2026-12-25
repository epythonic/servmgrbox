<!-- Почему чужие программы не названы и просьба прочитать их снова. -->
<script setup lang="ts">
import { computed } from "vue";
import { useI18n } from "vue-i18n";
import type { SocketOwners } from "@/shared/api/models";
import { errorText } from "@/shared/lib/error-text";
import AppButton from "@/shared/ui/AppButton.vue";

const { denied, error } = defineProps<{
  denied: Extract<SocketOwners, { status: "unknown" }> | null;
  /** Ошибка последнего чтения программ; `null`, если оно удалось. */
  error: unknown;
  reading: boolean;
}>();
const emit = defineEmits<{ again: [] }>();
const { t } = useI18n();

/** Что сказать; `null`, если всё прочитано. */
const gap = computed(() => {
  if (error !== null) return { title: t("sockets.gap.failed"), detail: errorText(error) };
  return denied ? { title: t(`sockets.gap.${denied.reason}`), detail: denied.detail } : null;
});
</script>

<template>
  <div v-if="gap" class="gap" role="status" data-sockets="gap">
    <div class="words">
      <p>{{ gap.title }}</p>
      <p v-if="gap.detail" class="detail">{{ t("operations.serverMessage") }}: {{ gap.detail }}</p>
    </div>
    <AppButton icon="refresh" :disabled="reading" data-sockets="gap-again" @click="emit('again')">{{ t("sockets.gap.again") }}</AppButton>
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
    background: var(--info-soft);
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
    color: var(--muted);
    white-space: pre-wrap;
  }
}
</style>
