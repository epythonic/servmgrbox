<!--
  Одна готовая очистка: что это, сколько занято, кнопка и чем закончился последний
  запуск. Очистка, которая ничего не освободила, успехом не названа.
-->
<script setup lang="ts">
import { computed } from "vue";
import { useI18n } from "vue-i18n";
import { useFormatters } from "@/shared/i18n/format";
import { describeCleanupFailure } from "@/shared/lib/cleanup-failure";
import AppButton from "@/shared/ui/AppButton.vue";
import FailureReason from "@/shared/ui/FailureReason.vue";
import type { CleanupKind, CleanupResult } from "./cleanup-store";
import { hasFreed } from "./maintenance";

const { kind, running, result } = defineProps<{
  kind: CleanupKind;
  /** Сколько занято, словами. */
  taken: string;
  /** Какая очистка сервера идёт сейчас. */
  running: CleanupKind | null;
  result: CleanupResult | null;
}>();
const emit = defineEmits<{ clean: [] }>();
const { t } = useI18n();
const format = useFormatters();

const failure = computed(() => (result && "error" in result ? describeCleanupFailure(result.error) : null));
/** Итог очистки строками. */
const lines = computed(() => {
  if (!result || !("outcome" in result)) return [];
  const { outcome } = result;
  if (outcome.outcome === "unknown") return [t("maintenance.cleanup.outcome.unknown"), ...(outcome.detail ? [outcome.detail] : [])];
  if (outcome.outcome === "measured") {
    const left = format.bytes(outcome.afterBytes);
    return [hasFreed(outcome) ? t("maintenance.cleanup.outcome.freed", { size: format.bytes(outcome.beforeBytes - outcome.afterBytes), left }) : t("maintenance.cleanup.outcome.none", { left })];
  }
  return [
    ...(outcome.imagesRemoved === null ? [] : [t("maintenance.cleanup.outcome.images", { count: format.number(outcome.imagesRemoved) })]),
    ...(outcome.imagesFreed === null ? [] : [t("maintenance.cleanup.outcome.imagesFreed", { size: outcome.imagesFreed })]),
    ...(outcome.cacheFreed === null ? [] : [t("maintenance.cleanup.outcome.cacheFreed", { size: outcome.cacheFreed })]),
    ...(outcome.problem ? [t("maintenance.cleanup.outcome.problem", { detail: outcome.problem })] : []),
  ];
});
</script>

<template>
  <section class="cleanup" :data-maintenance-cleanup="kind">
    <div class="words">
      <h3>{{ t(`maintenance.cleanup.${kind}.title`) }}</h3>
      <p class="taken" data-maintenance="taken">{{ taken }}</p>
      <p class="muted">{{ t(`maintenance.cleanup.${kind}.text`) }}</p>
    </div>
    <div class="actions">
      <slot />
      <AppButton :disabled="running !== null" data-maintenance="clean" @click="emit('clean')">{{ t("maintenance.cleanup.clean") }}</AppButton>
    </div>
    <p v-if="running === kind" class="outcome muted" role="status" data-maintenance="cleaning">{{ t("maintenance.cleanup.running") }}</p>
    <FailureReason v-if="failure" class="outcome" :error="failure.detail" :title="failure.coded ? t(failure.key) : t('maintenance.cleanup.failure.failed')" data-maintenance="clean-failed" />
    <div v-else-if="lines.length" class="outcome" role="status" data-maintenance="clean-outcome"><p v-for="line in lines" :key="line">{{ line }}</p></div>
  </section>
</template>

<style scoped>
@layer components {
  .cleanup {
    display: flex;
    flex-wrap: wrap;
    align-items: flex-start;
    gap: 8px 16px;
    padding-block-start: 12px;
    border-block-start: 1px solid var(--line);
    overflow-wrap: anywhere;
  }

  .words {
    display: flex;
    flex: 1 1 260px;
    flex-direction: column;
    gap: 4px;
    min-width: 0;
  }

  h3 {
    font-size: 14px;
    font-weight: 600;
  }

  .actions {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 8px 12px;
  }

  .outcome {
    flex: 1 1 100%;
  }

  .muted {
    color: var(--muted);
  }
}
</style>
