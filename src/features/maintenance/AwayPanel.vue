<!--
  Сервер перезагружается или выключается: сколько приложение его ждёт и что можно
  сделать. Молчащий сервер неработающим не называется.
-->
<script setup lang="ts">
import { computed, onBeforeUnmount, ref } from "vue";
import { useI18n } from "vue-i18n";
import { errorText } from "@/shared/lib/error-text";
import { connectionFailureOf } from "@/shared/lib/connection-failure";
import { formatElapsed } from "@/shared/lib/format-duration";
import AppButton from "@/shared/ui/AppButton.vue";
import FailureReason from "@/shared/ui/FailureReason.vue";
import PanelBox from "@/shared/ui/PanelBox.vue";
import { waitLimitMs } from "./maintenance";
import type { Departure } from "./store";

const { departure } = defineProps<{ departure: Departure }>();
const emit = defineEmits<{ stop: []; wait: []; check: []; back: [] }>();
const { t } = useI18n();

const now = ref(Date.now());
const clock = window.setInterval(() => { now.value = Date.now(); }, 1000);
onBeforeUnmount(() => { window.clearInterval(clock); });

const title = computed(() => t(`maintenance.power.away.${departure.phase}`, { minutes: waitLimitMs / 60_000 }));
const text = computed(() => t(`maintenance.power.away.${departure.phase}Text`, { time: formatElapsed(Math.max(0, now.value - departure.since) / 1000) }));
/** Причина с кодом подключения показывается по коду, прочая — своим текстом. */
const silence = computed(() => (connectionFailureOf(departure.silence) ? departure.silence : errorText(departure.silence)));
</script>

<template>
  <PanelBox :title="title" data-maintenance="away" :data-maintenance-phase="departure.phase">
    <p role="status" data-maintenance="away-text">{{ text }}</p>
    <p v-if="departure.checking" class="muted" role="status" data-maintenance="away-checking">{{ t("maintenance.power.away.checking") }}</p>
    <FailureReason v-if="departure.silence !== null" :error="silence" :title="t('maintenance.power.away.silent')" data-maintenance="away-silent" />
    <div class="actions">
      <AppButton v-if="departure.phase === 'waiting'" data-maintenance="away-stop" @click="emit('stop')">{{ t("maintenance.power.away.stop") }}</AppButton>
      <template v-else>
        <AppButton v-if="departure.kind === 'reboot'" data-maintenance="away-wait" @click="emit('wait')">{{ t("maintenance.power.away.again") }}</AppButton>
        <AppButton icon="refresh" :disabled="departure.checking" data-maintenance="away-check" @click="emit('check')">{{ t("maintenance.power.away.check") }}</AppButton>
        <AppButton v-if="departure.same" data-maintenance="away-back" @click="emit('back')">{{ t("maintenance.power.away.back") }}</AppButton>
      </template>
    </div>
  </PanelBox>
</template>

<style scoped>
@layer components {
  .actions {
    display: flex;
    flex-wrap: wrap;
    gap: 8px;
  }

  .muted {
    color: var(--muted);
  }
}
</style>
