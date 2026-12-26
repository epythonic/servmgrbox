<!--
  Автоматические обновления APT: ставятся ли они на самом деле, что мешает и когда
  расписание работало последний раз. Включение и выключение спрашивают согласие.
-->
<script setup lang="ts">
import { computed } from "vue";
import { useI18n } from "vue-i18n";
import type { AutoUpdates } from "@/shared/api/models";
import { useFormatters } from "@/shared/i18n/format";
import AppButton from "@/shared/ui/AppButton.vue";
import { confirmAction } from "@/shared/ui/confirm";
import PanelBox from "@/shared/ui/PanelBox.vue";
import { canSwitchOn, limitTexts, problemText } from "./security";

const { auto } = defineProps<{ auto: AutoUpdates; acting: boolean }>();
const emit = defineEmits<{ set: [enabled: boolean]; install: [] }>();
const { t } = useI18n();
const format = useFormatters();

const works = computed(() => !auto.problems.length);
/** Перезагрузит ли сервер себя сам. */
const reboots = computed(() => {
  if (!auto.reboots) return t("security.auto.reboot.never");
  return auto.rebootTime && auto.rebootTime !== "now" ? t("security.auto.reboot.at", { time: auto.rebootTime }) : t("security.auto.reboot.now");
});

/** Спрашивает и меняет настройку. */
async function ask(enabled: boolean): Promise<void> {
  const text = enabled ? [t("security.auto.question.onText"), t("security.auto.question.restarts"), reboots.value] : [t("security.auto.question.offText")];
  const agreed = await confirmAction({ title: t(`security.auto.question.${enabled ? "on" : "off"}`), text, confirmLabel: t(`security.auto.${enabled ? "switchOn" : "switchOff"}`), cancelLabel: t("security.auto.question.cancel") });
  if (agreed) emit("set", enabled);
}
</script>

<template>
  <PanelBox :title="t('security.auto.title')" data-security="auto">
    <template #actions>
      <div class="buttons">
        <AppButton v-if="!auto.installed" data-security="auto-install" @click="emit('install')">{{ t("security.auto.install") }}</AppButton>
        <AppButton v-if="canSwitchOn(auto)" :disabled="acting" data-security="auto-on" @click="ask(true)">{{ t("security.auto.switchOn") }}</AppButton>
        <AppButton v-if="auto.installed && auto.switchedOn" :disabled="acting" data-security="auto-off" @click="ask(false)">{{ t("security.auto.switchOff") }}</AppButton>
      </div>
    </template>
    <p :class="['state', { works }]" role="status" :data-security-auto="works ? 'works' : 'blocked'">{{ t(works ? "security.auto.works" : "security.auto.blocked") }}</p>
    <ul v-if="!works">
      <li v-for="problem in auto.problems" :key="`${problem.kind} ${problem.kind === 'timerOff' ? problem.name : ''}`" :data-security-problem="problem.kind">{{ problemText(problem) }}</li>
    </ul>
    <p v-for="limit in limitTexts(auto)" :key="limit" class="limit" data-security="auto-limit">{{ limit }}</p>
    <p class="muted" data-security="last-run">{{ auto.lastRunAt ? t("security.auto.lastRun", { time: format.dateTime(auto.lastRunAt * 1000) }) : t("security.auto.neverRan") }}</p>
    <p v-if="auto.installed" class="muted" data-security="auto-reboot">{{ reboots }}</p>
  </PanelBox>
</template>

<style scoped>
@layer components {
  .buttons {
    display: flex;
    flex-wrap: wrap;
    gap: 8px;
  }

  .state {
    color: var(--warn);
    font-weight: 600;

    &.works {
      color: var(--acc);
    }
  }

  ul {
    display: flex;
    flex-direction: column;
    gap: 4px;
    margin: 0;
    padding-left: 18px;
    overflow-wrap: anywhere;
  }

  .limit {
    color: var(--warn);
    overflow-wrap: anywhere;
  }

  .muted {
    color: var(--muted);
  }
}
</style>
