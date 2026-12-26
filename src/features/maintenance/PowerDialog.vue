<!--
  Вопрос перед перезагрузкой или выключением: когда, вернётся ли доступ и чья
  работа прервётся. Пока доступ не проверен, согласиться нельзя. При риске для
  доступа и при выключении главная кнопка — отказ. Закрытие ничего не меняет.
-->
<script setup lang="ts">
import { computed, onBeforeUnmount, onMounted, ref } from "vue";
import { useI18n } from "vue-i18n";
import type { PowerKind, PowerState } from "@/shared/api/models";
import { workOf } from "@/shared/api/operations";
import { holdNavigation } from "@/shared/lib/navigation-lock";
import AppButton from "@/shared/ui/AppButton.vue";
import ModalDialog from "@/shared/ui/ModalDialog.vue";
import DelayChoice from "./DelayChoice.vue";
import ForecastNotes from "./ForecastNotes.vue";
import { delays, isDelay, risksOf, uniqueNames } from "./maintenance";
import type { ForecastState } from "./store";

const { serverId, kind, power, forecast } = defineProps<{
  serverId: string;
  serverName: string;
  kind: PowerKind;
  power: PowerState;
  forecast: ForecastState;
}>();
const emit = defineEmits<{ submit: [minutes: number | null, accessLossAccepted: boolean]; close: []; recheck: [] }>();
const { t } = useI18n();

/** Выбранный срок в минутах; `null` — сразу. */
const minutes = ref<number | null>(power.keepsTime ? delays[0] ?? null : null);
const accepted = ref(false);

const risky = computed(() => (forecast.value ? risksOf(forecast.value).length > 0 : false));
/** Приложение само ещё работает на сервере: немедленное действие оборвало бы эту работу. */
const queued = computed(() => minutes.value === null && workOf(serverId).length > 0);
const busy = computed(() => power.work.status === "busy");
const ready = computed(() => forecast.value !== null && !busy.value && !queued.value && (!risky.value || accepted.value) && (minutes.value === null || isDelay(minutes.value)));
const careful = computed(() => risky.value || kind === "powerOff");

/** Отправляет то, на что согласился пользователь. */
function agree(): void {
  if (ready.value) emit("submit", minutes.value, risky.value && accepted.value);
}

/** Enter в поле срока. Там, где главная кнопка — отказ, согласие даёт только кнопка. */
function submitByEnter(): void {
  if (!careful.value) agree();
}

/** Чья работа прервётся и что ещё стоит знать. */
const notes = computed(() => {
  const people = uniqueNames((power.people ?? []).map(({ name }) => name));
  const holders = uniqueNames(power.holders.map(({ who, why }) => (why ? `${who} (${why})` : who)));
  return [
    ...(people ? [{ id: "people", text: t("maintenance.power.ask.people", { names: people }) }] : []),
    ...(holders ? [{ id: "holders", text: t("maintenance.power.ask.holders", { names: holders }) }] : []),
    ...(power.interrupted ? [{ id: "interrupted", text: t("maintenance.power.ask.interrupted") }] : []),
    ...(busy.value ? [{ id: "busy", text: t("maintenance.power.ask.busy") }] : []),
    ...(queued.value ? [{ id: "queue", text: t("maintenance.power.ask.queue") }] : []),
  ];
});

let release: (() => void) | undefined;
onMounted(() => { release = holdNavigation(); });
onBeforeUnmount(() => release?.());
</script>

<template>
  <ModalDialog :label="t(`maintenance.power.ask.${kind}Title`, { server: serverName })" data-maintenance="dialog" @close="emit('close')">
    <form class="question" @submit.prevent="submitByEnter">
      <h2>{{ t(`maintenance.power.ask.${kind}Title`, { server: serverName }) }}</h2>
      <div class="content">
        <p>{{ t(`maintenance.power.ask.${kind}Text`) }}</p>
        <!-- Риск стоит первым: на малом экране остальное уходит под прокрутку. -->
        <ForecastNotes :forecast="forecast" @recheck="emit('recheck')" />
        <DelayChoice v-if="power.keepsTime" v-model="minutes" />
        <p v-else class="muted">{{ t("maintenance.power.noTimer") }}</p>
        <p v-for="note in notes" :key="note.id" class="warn" :data-maintenance-note="note.id">{{ note.text }}</p>
        <label v-if="risky" class="consent"><input v-model="accepted" type="checkbox" data-maintenance="consent" /><span>{{ t("maintenance.power.ask.consent") }}</span></label>
      </div>
      <div class="actions">
        <AppButton :variant="careful ? 'primary' : 'plain'" autofocus data-maintenance="decline" @click="emit('close')">{{ t("maintenance.power.ask.cancel") }}</AppButton>
        <AppButton :type="careful ? 'button' : 'submit'" :variant="careful ? 'plain' : 'primary'" :class="{ danger: careful }" :disabled="!ready" data-maintenance="accept" @click="careful && agree()">{{ t(`maintenance.power.ask.${kind}${minutes === null ? "Now" : "Later"}`) }}</AppButton>
      </div>
    </form>
  </ModalDialog>
</template>

<style scoped>
@layer components {
  .question {
    display: flex;
    flex-direction: column;
    gap: 14px;
    min-height: 0;
    padding: 20px;
  }

  h2 {
    font-size: 16px;
    font-weight: 600;
    overflow-wrap: anywhere;
  }

  /* Прокручивается содержимое: заголовок и кнопки видны всегда. */
  .content {
    display: flex;
    flex: 0 1 auto;
    flex-direction: column;
    gap: 12px;
    min-height: 0;
    margin-inline: -4px;
    padding-inline: 4px;
    overflow: auto;
    overflow-wrap: anywhere;

    > * {
      flex: none;
    }
  }

  .warn {
    padding: 8px 12px;
    border-radius: 6px;
    background: var(--warn-soft);
    color: var(--warn);
  }

  .consent {
    display: flex;
    align-items: baseline;
    gap: 8px;
  }

  .muted {
    color: var(--muted);
  }

  .actions {
    display: flex;
    justify-content: flex-end;
    gap: 8px;
  }

  .danger {
    border-color: var(--err);
    color: var(--err);
  }
}
</style>
