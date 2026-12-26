<!--
  Вернётся ли доступ к серверу после перезагрузки: ход проверки, найденный риск и
  то, чего узнать не удалось. Слова sshd стоят рядом как есть.
-->
<script setup lang="ts">
import { computed } from "vue";
import { useI18n } from "vue-i18n";
import { describePowerFailure } from "@/shared/lib/power-failure";
import AppButton from "@/shared/ui/AppButton.vue";
import FailureReason from "@/shared/ui/FailureReason.vue";
import { risksOf, unknownsOf } from "./maintenance";
import type { ForecastState } from "./store";

const { forecast } = defineProps<{ forecast: ForecastState }>();
const emit = defineEmits<{ recheck: [] }>();
const { t } = useI18n();

const failure = computed(() => describePowerFailure(forecast.error));
const found = computed(() => {
  const { value } = forecast;
  if (!value) return null;
  // Имя службы известно всегда, когда известен её автозапуск.
  const unit = value.accessUnit ?? "sshd";
  const risks = risksOf(value).map((risk) => t(`maintenance.power.ask.${risk}`, { unit }));
  return {
    risks,
    detail: value.config.state === "invalid" ? value.config.detail : "",
    unknowns: unknownsOf(value).map((one) => t(`maintenance.power.ask.${one}`)),
    safe: value.config.state === "valid" && value.autostart === "yes" ? t("maintenance.power.ask.safe", { unit }) : "",
  };
});
</script>

<template>
  <p v-if="forecast.reading" class="muted" role="status" data-maintenance="forecast-reading">{{ t("maintenance.power.ask.checking") }}</p>
  <FailureReason v-else-if="forecast.error !== null" :error="failure.detail" :title="failure.coded ? t(failure.key) : t('maintenance.power.ask.checkFailed')" data-maintenance="forecast-failed">
    <AppButton icon="refresh" data-maintenance="forecast-again" @click="emit('recheck')">{{ t("list.retry") }}</AppButton>
  </FailureReason>
  <p v-else-if="!found" class="again" data-maintenance="forecast-cancelled">
    <span>{{ t("maintenance.power.ask.checkCancelled") }}</span>
    <AppButton icon="refresh" data-maintenance="forecast-again" @click="emit('recheck')">{{ t("list.retry") }}</AppButton>
  </p>
  <template v-else>
    <div v-if="found.risks.length" class="risk" role="alert" data-maintenance="risk">
      <strong v-for="risk in found.risks" :key="risk">{{ risk }}</strong>
      <code v-if="found.detail">{{ found.detail }}</code>
      <span>{{ t("maintenance.power.ask.returnPath") }}</span>
    </div>
    <p v-for="unknown in found.unknowns" :key="unknown" class="muted" data-maintenance="forecast-unknown">{{ unknown }}</p>
    <p v-if="found.safe" class="muted" data-maintenance="forecast-safe">{{ found.safe }}</p>
  </template>
</template>

<style scoped>
@layer components {
  .risk {
    display: flex;
    flex-direction: column;
    gap: 6px;
    padding: 10px 12px;
    border: 1px solid var(--err);
    border-radius: 8px;
    background: var(--err-soft);
    overflow-wrap: anywhere;

    & strong {
      color: var(--err);
      font-weight: 600;
    }

    & code {
      font-family: var(--mono);
      font-size: 12px;
      white-space: pre-wrap;
    }
  }

  .again {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 8px;
  }

  .muted {
    color: var(--muted);
  }
}
</style>
