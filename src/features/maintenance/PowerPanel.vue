<!--
  Перезагрузка и выключение: что назначено и сколько осталось, отмена и кнопки
  новых действий. Пока что-то назначено, другое не предлагается: оно заменило бы
  прежнее молча.
-->
<script setup lang="ts">
import { computed, onBeforeUnmount, ref } from "vue";
import { useI18n } from "vue-i18n";
import type { PowerKind, PowerPlan, PowerState } from "@/shared/api/models";
import { useFormatters } from "@/shared/i18n/format";
import AppButton from "@/shared/ui/AppButton.vue";
import PanelBox from "@/shared/ui/PanelBox.vue";
import { planOf, secondsLeft } from "./maintenance";

const { power, readAt, acting } = defineProps<{
  power: PowerState;
  readAt: number;
  /** Команда ушла на сервер, ответа ещё нет. */
  acting: boolean;
}>();
const emit = defineEmits<{ ask: [kind: PowerKind]; cancel: [plan: PowerPlan] }>();
const { t } = useI18n();
const format = useFormatters();

const now = ref(Date.now());
const clock = window.setInterval(() => { now.value = Date.now(); }, 1000);
onBeforeUnmount(() => { window.clearInterval(clock); });

const plan = computed(() => planOf(power));
const left = computed(() => (plan.value ? secondsLeft(plan.value, power, readAt, now.value) : 0));
const title = computed(() => {
  if (!plan.value) return "";
  return plan.value.kind ? t(`maintenance.power.plan.${plan.value.kind}`) : t("maintenance.power.plan.other", { word: plan.value.word });
});
</script>

<template>
  <PanelBox :title="t('maintenance.power.title')" data-maintenance="power">
    <div v-if="plan" class="plan" role="status" data-maintenance="plan">
      <div class="words">
        <strong>{{ title }}</strong>
        <p data-maintenance="plan-time">{{ left > 0 ? t("maintenance.power.plan.at", { time: format.dateTime(plan.atMicros / 1000), left: format.duration(left) }) : t("maintenance.power.plan.due") }}</p>
        <p v-if="plan.message" class="muted" data-maintenance="plan-message">{{ t("maintenance.power.plan.message", { text: plan.message }) }}</p>
        <p v-if="power.loginClosed" data-maintenance="login-closed">{{ t("maintenance.power.loginClosed") }}</p>
        <p class="muted">{{ t("maintenance.power.plan.first") }}</p>
      </div>
      <AppButton icon="close" :disabled="acting" data-maintenance="cancel-plan" @click="emit('cancel', plan)">{{ t("maintenance.power.plan.cancel") }}</AppButton>
    </div>
    <template v-else>
      <p v-if="!power.keepsTime" class="muted" data-maintenance="no-timer">{{ t("maintenance.power.noTimer") }}</p>
      <p v-else class="muted" data-maintenance="no-plan">{{ t(power.plan.state === "unknown" ? "maintenance.power.plan.unknown" : "maintenance.power.plan.none") }}</p>
      <div class="actions">
        <AppButton icon="refresh" :disabled="acting" data-maintenance="ask-reboot" @click="emit('ask', 'reboot')">{{ t("maintenance.power.reboot") }}</AppButton>
        <!-- Выключение стоит отдельно: сервер после него сам не вернётся. -->
        <AppButton class="off" :disabled="acting" data-maintenance="ask-power-off" @click="emit('ask', 'powerOff')">{{ t("maintenance.power.powerOff") }}</AppButton>
      </div>
    </template>
  </PanelBox>
</template>

<style scoped>
@layer components {
  .plan {
    display: flex;
    flex-wrap: wrap;
    align-items: flex-start;
    gap: 8px 16px;
    padding: 10px 12px;
    border-radius: 8px;
    background: var(--warn-soft);
    overflow-wrap: anywhere;
  }

  .words {
    display: flex;
    flex: 1 1 280px;
    flex-direction: column;
    gap: 4px;
    min-width: 0;

    & strong {
      color: var(--warn);
      font-weight: 600;
    }
  }

  .actions {
    display: flex;
    flex-wrap: wrap;
    justify-content: space-between;
    gap: 8px;
  }

  .off {
    border-color: var(--err);
    color: var(--err);
  }

  .muted {
    color: var(--muted);
  }
}
</style>
