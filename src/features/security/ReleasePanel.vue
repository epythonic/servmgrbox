<!--
  Выпуск системы: до какого дня его поддерживают и когда источник исправлений
  менялся последний раз. Срок показан, только если его знает сам сервер.
-->
<script setup lang="ts">
import { computed } from "vue";
import { useI18n } from "vue-i18n";
import type { SecurityState } from "@/shared/api/models";
import { useFormatters } from "@/shared/i18n/format";
import PanelBox from "@/shared/ui/PanelBox.vue";
import { supportStage } from "./security";

const { state } = defineProps<{ state: SecurityState }>();
const { t } = useI18n();
const format = useFormatters();

const stage = computed(() => supportStage(state.support, state.now));
/** Срок словами; без сведений сервера — что он неизвестен. */
const support = computed(() => {
  const { ends, extendedEnds } = state.support;
  const days = { day: ends ? format.day(ends) : "", extended: extendedEnds ? format.day(extendedEnds) : "" };
  if (!stage.value) return t("security.release.unknown");
  if (stage.value === "current" && extendedEnds) return t("security.release.currentThenExtended", days);
  return t(`security.release.${stage.value}`, days);
});
</script>

<template>
  <PanelBox :title="t('security.release.title')" data-security="release">
    <p v-if="state.support.release"><strong>{{ state.support.release }}</strong></p>
    <p :class="stage === 'over' ? 'warn' : 'muted'" :data-security-support="stage ?? 'unknown'">{{ support }}</p>
    <p v-if="state.updates?.sourceChangedAt" class="muted" data-security="source">{{ t("security.release.source", { time: format.dateTime(state.updates.sourceChangedAt * 1000) }) }}</p>
  </PanelBox>
</template>

<style scoped>
@layer components {
  p {
    overflow-wrap: anywhere;
  }

  strong {
    font-weight: 600;
  }

  .muted {
    color: var(--muted);
  }

  .warn {
    color: var(--warn);
  }
}
</style>
