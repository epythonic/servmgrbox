<!--
  Выбранная задача: команда целиком, действия и объяснение, если с задачей
  что-то не так. Системные задачи только показываются.
-->
<script setup lang="ts">
import { computed } from "vue";
import { useI18n } from "vue-i18n";
import type { CronAction, CronJob, CronProgram } from "@/shared/api/models";
import AppButton from "@/shared/ui/AppButton.vue";
import { explanations } from "./jobs";

const { job, program } = defineProps<{
  job: CronJob;
  program: CronProgram;
  /** Действие с этой задачей ещё не кончилось. */
  acting: boolean;
}>();
const emit = defineEmits<{ run: [action: CronAction]; edit: []; clear: [] }>();
const { t } = useI18n();
const notes = computed(() => explanations(job, program));
/** Включённую задачу можно отключить, а отключённую включить. */
const toggle = computed(() => (job.enabled ? "disable" : "enable"));
</script>

<template>
  <div class="selection" data-cron="selection">
    <div class="line" role="toolbar" :aria-label="t('cron.actions.selected', { command: job.command })" data-cron="actions">
      <code class="command" :title="job.command" data-cron="selected">{{ job.command }}</code>
      <template v-if="job.origin.kind === 'user'">
        <AppButton icon="edit" :disabled="acting" :title="t('cron.actions.edit')" :aria-label="t('cron.actions.edit')" data-cron-action="edit" @click="emit('edit')"><span class="label">{{ t("cron.actions.edit") }}</span></AppButton>
        <AppButton :icon="job.enabled ? 'minus' : 'check'" :disabled="acting" :title="t(`cron.actions.${toggle}`)" :aria-label="t(`cron.actions.${toggle}`)" :data-cron-action="toggle" @click="emit('run', toggle)"><span class="label">{{ t(`cron.actions.${toggle}`) }}</span></AppButton>
        <AppButton icon="trash" :disabled="acting" :title="t('cron.actions.delete')" :aria-label="t('cron.actions.delete')" data-cron-action="delete" @click="emit('run', 'delete')"><span class="label">{{ t("cron.actions.delete") }}</span></AppButton>
      </template>
      <span v-else class="muted" data-cron="read-only">{{ t("cron.originLine", { path: job.origin.path, line: job.origin.line }) }}</span>
      <AppButton variant="quiet" icon="close" :label="t('cron.actions.clear')" data-cron="clear" @click="emit('clear')" />
    </div>
    <p v-for="note in notes" :key="note" class="note" data-cron="note">{{ note }}</p>
    <p v-if="job.origin.kind === 'system' && !notes.length" class="muted">{{ t("cron.actions.readOnly") }}</p>
  </div>
</template>

<style scoped>
@layer components {
  .selection {
    display: flex;
    flex: 1;
    flex-direction: column;
    gap: 6px;
    min-width: 0;
    padding: 8px 12px;
    border: 1px solid var(--line);
    border-radius: 8px;
    background: var(--sel);
  }

  .line {
    display: flex;
    align-items: center;
    gap: 8px;
    min-width: 0;
  }

  .command {
    flex: 1 1 0;
    min-width: 0;
    overflow: hidden;
    font-family: var(--mono);
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  .note {
    overflow-wrap: anywhere;
  }

  .muted {
    color: var(--muted);
  }

  /* Уже этого подписи кнопок не оставляют места команде. */
  @container cron-under (width < 640px) {
    .label {
      display: none;
    }
  }
}
</style>
