<!--
  Форма задачи cron. Набранное принадлежит окну: обновление списка его не
  меняет, а отказ сервера не закрывает форму. Пока расписание набирают, под
  полем видны ближайшие запуски или ошибка в нём.
-->
<script setup lang="ts">
import { computed, onBeforeUnmount, onMounted, ref, shallowRef, useTemplateRef, watch } from "vue";
import { useI18n } from "vue-i18n";
import type { CronForecast, CronJob } from "@/shared/api/models";
import { holdNavigation } from "@/shared/lib/navigation-lock";
import AppButton from "@/shared/ui/AppButton.vue";
import { confirmAction } from "@/shared/ui/confirm";
import ModalDialog from "@/shared/ui/ModalDialog.vue";
import { failureLines, forecastSchedule, landedJob, saveJob, type UncertainSave } from "./actions";
import { cutsAtPercent, escapePercent, normalSchedule, presets, serverOffset } from "./jobs";
import SchedulePreview from "./SchedulePreview.vue";
import { ownJobs, useCron } from "./store";

const { serverId, job, user } = defineProps<{
  serverId: string;
  /** Изменяемая задача; `null` — новая. */
  job: CronJob | null;
  /** От чьего имени задача будет выполняться. */
  user: string;
}>();
const emit = defineEmits<{ close: [] }>();
const { t } = useI18n();
const store = useCron();
const list = computed(() => store.stateOf(serverId).list);
const program = computed(() => list.value?.program ?? "other");

/** Задача, какой она была при открытии: список может смениться под формой. */
const original = { schedule: job?.schedule ?? presets.hourly, command: job?.command ?? "", enabled: job?.enabled ?? true };
/** Какую задачу заменит сохранение; `null` — добавит новую. */
const target = ref(job?.id ?? null);
const schedule = ref(original.schedule);
const command = ref(original.command);
const enabled = ref(original.enabled);
const field = useTemplateRef("field");

const dirty = computed(() => schedule.value !== original.schedule || command.value !== original.command || enabled.value !== original.enabled);
const saving = ref(false);
const problem = shallowRef<readonly string[]>([]);
/** Связь прервалась во время записи: задача могла быть записана. */
const uncertain = shallowRef<UncertainSave | null>(null);
/** Она записана: в списке появилась строка с отправленным содержимым. */
const landed = computed(() => uncertain.value && landedJob(ownJobs(list.value), uncertain.value));
/** Сервер ответил, что изменяемой строки больше нет. */
const lost = ref(false);
/** Изменяемой задачи нет и в свежем списке: сохранить набранное можно только новой. */
const gone = computed(() => lost.value || (target.value !== null && !saving.value && list.value?.userFailure === null && !ownJobs(list.value).some((own) => own.id === target.value)));

const forecast = shallowRef<CronForecast | null>(null);
/** Почему расписание не принято; `null`, если оно годится. */
const refusal = shallowRef<unknown>(null);
/** Расписание прежнее: сервер его уже принял, даже если приложение не понимает. */
const kept = computed(() => target.value !== null && !gone.value && normalSchedule(schedule.value) === original.schedule);
const multiline = computed(() => /[\r\n]/u.test(command.value.trim()));

let release: (() => void) | undefined;
onMounted(() => {
  release = holdNavigation(() => dirty.value);
  field.value?.focus();
});
onBeforeUnmount(() => release?.());

watch(schedule, async (text) => {
  try {
    const answer = await forecastSchedule(serverId, text);
    if (text === schedule.value) [forecast.value, refusal.value] = [answer, null];
  } catch (error) {
    if (text === schedule.value) [forecast.value, refusal.value] = [null, error];
  }
}, { immediate: true });

// Список может перечитаться и позже, по расписанию экрана. Если текст с тех пор
// изменили, форма остаётся и правит уже записанную задачу.
watch(landed, (written) => {
  if (!written || !uncertain.value) return;
  const { draft } = uncertain.value;
  uncertain.value = null;
  store.select(serverId, written.id);
  if (draft.schedule === schedule.value && draft.command === command.value && draft.enabled === enabled.value) {
    emit("close");
    return;
  }
  target.value = written.id;
  problem.value = [];
}, { flush: "sync" });

/** Закрывает форму; набранное без спроса не пропадает. */
async function close(): Promise<void> {
  if (saving.value) return;
  const agreed = !dirty.value || await confirmAction({ title: t("cron.confirm.closeTitle"), text: [t("cron.confirm.closeText")], confirmLabel: t("cron.confirm.close"), cancelLabel: t("cron.confirm.back") });
  if (agreed) emit("close");
}

/**
 * Перечитывает список после записи с неизвестным исходом: повтор вслепую записал
 * бы задачу дважды. Отвечает, можно ли отправлять ещё раз.
 */
async function reread(): Promise<boolean> {
  saving.value = true;
  await store.refresh(serverId);
  saving.value = false;
  return uncertain.value !== null && store.stateOf(serverId).error === null;
}

/** Отправляет набранное, если оно годится; о задаче, которая никогда не запустится, сначала спрашивает. */
async function submit(): Promise<void> {
  if (saving.value) return;
  if (refusal.value !== null && !kept.value) {
    field.value?.focus();
    return;
  }
  if (forecast.value?.run.kind === "never" && !(await confirmAction({
    title: t("cron.confirm.neverTitle"),
    text: [t("cron.confirm.neverText", { schedule: normalSchedule(schedule.value) })],
    confirmLabel: t("cron.confirm.neverSave"),
    cancelLabel: t("cron.confirm.back"),
  }))) return;
  if (uncertain.value && !(await reread())) return;
  const id = gone.value ? null : target.value;
  saving.value = true;
  problem.value = [];
  const outcome = await saveJob(serverId, { id, schedule: schedule.value, command: command.value, enabled: enabled.value });
  uncertain.value = outcome.status === "uncertain" ? outcome.save : null;
  saving.value = false;
  if (outcome.status === "done") emit("close");
  else if (outcome.status === "gone") lost.value = true;
  else if (outcome.status === "failed" || outcome.status === "uncertain") problem.value = failureLines(outcome.error);
  else problem.value = [t(outcome.status === "changed" ? "cron.outcome.formChanged" : "cron.outcome.cancelled")];
}
</script>

<template>
  <ModalDialog :label="t(job ? 'cron.form.editTitle' : 'cron.form.addTitle')" data-cron="form" @close="close">
    <form class="form" @submit.prevent="submit">
      <h2>{{ t(job ? "cron.form.editTitle" : "cron.form.addTitle") }}</h2>

      <div class="field">
        <label for="cron-schedule">{{ t("cron.form.schedule") }}</label>
        <input id="cron-schedule" ref="field" v-model="schedule" class="mono" :readonly="saving" :aria-invalid="refusal !== null && !kept" aria-describedby="cron-schedule-hint cron-preview" autocomplete="off" autocapitalize="off" spellcheck="false" data-cron="form-schedule" />
        <p id="cron-schedule-hint" class="muted">{{ t("cron.form.scheduleHint") }}</p>
        <div class="presets" role="group" :aria-label="t('cron.form.presets')">
          <AppButton v-for="(text, name) in presets" :key="name" :pressed="normalSchedule(schedule) === text" :disabled="saving" :data-cron-preset="name" @click="schedule = text">{{ t(`cron.preset.${name}`) }}</AppButton>
        </div>
        <SchedulePreview id="cron-preview" :forecast="forecast" :problem="refusal === null || kept ? [] : failureLines(refusal)" :odd="refusal !== null && kept" :offset="serverOffset(list?.clock ?? null)" />
      </div>

      <div class="field">
        <label for="cron-command">{{ t("cron.form.command") }}</label>
        <textarea id="cron-command" v-model="command" class="mono" rows="3" :readonly="saving" :aria-invalid="multiline" aria-describedby="cron-command-hint" autocomplete="off" autocapitalize="off" spellcheck="false" data-cron="form-command" />
        <p id="cron-command-hint" class="muted">{{ t("cron.form.commandHint", { user }) }}</p>
        <p v-if="multiline" class="error" role="status" data-cron="multiline">{{ t("cron.failure.command") }}</p>
        <div v-if="cutsAtPercent(command, program)" class="warning" role="status" data-cron="percent-warning">
          <p>{{ t("cron.form.percent") }}</p>
          <AppButton :disabled="saving" data-cron="escape-percent" @click="command = escapePercent(command)">{{ t("cron.form.escapePercent") }}</AppButton>
        </div>
      </div>

      <label class="check"><input v-model="enabled" type="checkbox" :disabled="saving" data-cron="enabled" />{{ t("cron.form.enabled") }}</label>

      <p v-if="gone" class="warning" role="alert" data-cron="gone">{{ t("cron.form.gone") }}</p>
      <div v-if="problem.length" class="problem" role="alert" data-cron="problem"><p v-for="line in problem" :key="line">{{ line }}</p></div>

      <div class="actions">
        <AppButton :disabled="saving" data-cron="cancel" @click="close">{{ t("cron.form.cancel") }}</AppButton>
        <AppButton variant="primary" type="submit" :disabled="saving || multiline || !command.trim()" data-cron="submit">{{ t(gone ? "cron.form.addAsNew" : job ? "cron.form.save" : "cron.form.add") }}</AppButton>
      </div>
    </form>
  </ModalDialog>
</template>

<style scoped>
@layer components {
  .form {
    display: flex;
    flex-direction: column;
    gap: 14px;
    padding: 20px;
    overflow: auto;
  }

  h2 {
    font-size: 16px;
    font-weight: 600;
  }

  .field {
    display: flex;
    flex-direction: column;
    gap: 6px;

    & :is(input, textarea) {
      width: 100%;
      min-height: 32px;
      padding: 6px 10px;
      border: 1px solid var(--line-strong);
      border-radius: 6px;
      background: var(--bg);

      &[aria-invalid="true"] {
        border-color: var(--err);
      }
    }

    & textarea {
      resize: vertical;
    }
  }

  .mono {
    font-family: var(--mono);
  }

  .presets {
    display: flex;
    flex-wrap: wrap;
    gap: 6px;
  }

  .check {
    display: flex;
    align-items: center;
    gap: 8px;
  }

  .muted {
    color: var(--muted);
  }

  .error {
    color: var(--err);
  }

  .warning,
  .problem {
    display: flex;
    flex-direction: column;
    align-items: flex-start;
    gap: 8px;
    padding: 8px 12px;
    border-radius: 6px;
    background: var(--warn-soft);
    color: var(--warn);
    overflow-wrap: anywhere;
  }

  .problem {
    border: 1px solid var(--err);
    background: var(--err-soft);
    color: var(--text);
    white-space: pre-wrap;
  }

  .actions {
    display: flex;
    justify-content: flex-end;
    gap: 8px;
  }
}
</style>
