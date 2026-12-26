<!--
  Сведения о выбранной службе и последние строки её журнала: панель справа от
  списка, а в узком окне — поверх него. Чего сервер не сообщил, о том сказано
  «нет данных». Терять в панели нечего, поэтому навигацию она не держит.
-->
<script setup lang="ts">
import { computed } from "vue";
import { useI18n } from "vue-i18n";
import type { ServiceProfile } from "@/shared/api/models";
import { useFormatters } from "@/shared/i18n/format";
import AppButton from "@/shared/ui/AppButton.vue";
import { failureLines } from "./actions";

const { name, profile, error } = defineProps<{
  name: string;
  /** Сведения; `null`, пока не прочитаны. */
  profile: ServiceProfile | null;
  /** Ошибка последнего чтения сведений; прежние сведения при ней остаются. */
  error: unknown;
}>();
const emit = defineEmits<{ close: []; retry: []; follow: [] }>();
const { t } = useI18n();
const format = useFormatters();

/** Итог последнего запуска: слово systemd и код выхода, если запуск неудачный. */
const lastRun = computed(() => {
  if (!profile?.result) return null;
  return profile.exitStatus ? t("services.details.resultWithCode", { result: profile.result, code: profile.exitStatus }) : profile.result;
});
const autostart = computed(() => {
  const unit = profile?.unit;
  if (!unit?.autostart) return null;
  return unit.autostart === "other" ? unit.autostartRaw : t(`services.autostart.${unit.autostart}`);
});
/** Строки сведений: ключ подписи, значение и то, что это значение — текст сервера. */
const rows = computed(() => {
  if (!profile) return [];
  const { unit } = profile;
  const activity = t(`services.active.${unit.active}`);
  return [
    { key: "state", value: unit.sub && unit.sub !== activity ? `${activity} · ${unit.sub}` : activity, code: false },
    { key: "since", value: profile.since === null ? null : format.dateTime(profile.since * 1000), code: false },
    { key: "autostart", value: autostart.value, code: false },
    { key: "pid", value: profile.mainPid?.toString() ?? null, code: false },
    { key: "memory", value: profile.memoryBytes === null ? null : format.bytes(profile.memoryBytes), code: false },
    { key: "tasks", value: profile.tasks === null ? null : format.number(profile.tasks), code: false },
    { key: "result", value: lastRun.value, code: false },
    { key: "command", value: profile.command, code: true },
    { key: "unitFile", value: profile.unitFile, code: true },
  ] as const;
});
</script>

<template>
  <section class="details" :aria-label="t('services.details.title', { name })" data-services="details" @keydown.esc.prevent="emit('close')">
    <header>
      <div class="titles">
        <h2>{{ name }}</h2>
        <p v-if="profile">{{ profile.unit.description ?? t("services.noData") }}</p>
      </div>
      <AppButton class="back" icon="back" data-services="back" @click="emit('close')">{{ t("services.details.back") }}</AppButton>
      <AppButton class="cross" variant="quiet" icon="close" :label="t('services.details.close')" data-services="close-details" @click="emit('close')" />
    </header>

    <div v-if="error" class="failed" role="alert" data-services="details-failed">
      <strong>{{ t("services.details.failed") }}</strong>
      <p v-for="line in failureLines(error)" :key="line">{{ line }}</p>
      <AppButton icon="refresh" data-services="details-retry" @click="emit('retry')">{{ t("services.retry") }}</AppButton>
    </div>
    <p v-else-if="!profile" class="muted" role="status">{{ t("services.details.reading") }}</p>

    <template v-if="profile">
      <p v-if="profile.unit.guardsAccess" class="access">{{ t("services.access") }}</p>
      <dl>
        <div v-for="row in rows" :key="row.key" :data-services-fact="row.key">
          <dt>{{ t(`services.details.${row.key}`) }}</dt>
          <dd :class="{ code: row.code && row.value, muted: row.value === null }">{{ row.value ?? t("services.noData") }}</dd>
        </div>
      </dl>
      <div class="journal-head">
        <h3>{{ t("services.details.journal") }}</h3>
        <AppButton v-if="profile.journal !== null" icon="logs" data-services="follow-journal" @click="emit('follow')">{{ t("services.details.follow") }}</AppButton>
      </div>
      <p v-if="profile.journal === null" class="muted" data-services="no-journal">{{ t("services.details.noJournal") }}</p>
      <p v-if="profile.journal !== null && profile.journalPartial" class="muted" data-services="partial-journal">{{ t("services.details.partialJournal") }}</p>
      <p v-else-if="profile.journal?.length === 0" class="muted" data-services="empty-journal">{{ t("services.details.emptyJournal") }}</p>
      <pre v-if="profile.journal?.length" tabindex="0" data-services="journal">{{ profile.journal.join("\n") }}</pre>
    </template>
  </section>
</template>

<style scoped>
@layer components {
  .journal-head {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 12px;
  }

  .details {
    display: flex;
    flex: 0 0 400px;
    flex-direction: column;
    gap: 12px;
    min-width: 0;
    padding: 16px;
    overflow: auto;
    border: 1px solid var(--line);
    border-radius: 8px;
    background: var(--panel);
  }

  header {
    display: flex;
    align-items: flex-start;
    gap: 8px;
  }

  .titles {
    flex: 1;
    min-width: 0;
    overflow-wrap: anywhere;

    & p {
      color: var(--muted);
    }
  }

  h2 {
    font-size: 16px;
    font-weight: 600;
  }

  h3 {
    font-size: 14px;
    font-weight: 600;
  }

  .back {
    display: none;
  }

  .failed {
    display: flex;
    flex-direction: column;
    align-items: flex-start;
    gap: 6px;
    padding: 10px 12px;
    border: 1px solid var(--err);
    border-radius: 8px;
    background: var(--err-soft);
    overflow-wrap: anywhere;
  }

  .access {
    padding: 8px 12px;
    border-radius: 6px;
    background: var(--warn-soft);
    color: var(--warn);
  }

  dl {
    display: grid;
    gap: 8px;
    margin: 0;

    & > div {
      display: grid;
      grid-template-columns: 130px 1fr;
      gap: 12px;
    }
  }

  dt {
    color: var(--muted);
  }

  dd {
    min-width: 0;
    margin: 0;
    overflow-wrap: anywhere;
  }

  .code {
    font-family: var(--mono);
    font-size: 13px;
  }

  .muted {
    color: var(--muted);
  }

  pre {
    flex: 1 0 160px;
    min-height: 160px;
    margin: 0;
    padding: 10px 12px;
    overflow: auto;
    border: 1px solid var(--line);
    border-radius: 6px;
    background: var(--bg);
    font-family: var(--mono);
    font-size: 12px;
    line-height: 1.5;
    white-space: pre;
  }

  @container services-screen (width < 1000px) {
    .details {
      flex-basis: 350px;
    }

    dl > div {
      grid-template-columns: 110px 1fr;
    }
  }

  /* Рядом со списком места нет: сведения ложатся поверх него. */
  @container services-screen (width < 860px) {
    .details {
      position: absolute;
      inset: 0;
    }

    .back {
      display: inline-flex;
    }

    .cross {
      display: none;
    }
  }
}
</style>
