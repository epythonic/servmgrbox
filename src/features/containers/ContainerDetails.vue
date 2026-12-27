<!--
  Сведения о выбранном контейнере и последние строки его журнала: панель справа
  от списка, а в узком окне — поверх него. Значений переменных окружения здесь
  нет: их показывает полное описание по отдельной просьбе.
-->
<script setup lang="ts">
import { computed } from "vue";
import { useI18n } from "vue-i18n";
import type { ContainerProfile } from "@/shared/api/models";
import { useFormatters } from "@/shared/i18n/format";
import { stateText } from "@/shared/lib/container-state";
import AppButton from "@/shared/ui/AppButton.vue";
import { failureLines } from "./actions";

const { profile } = defineProps<{
  name: string;
  /** Сведения; `null`, пока не прочитаны. */
  profile: ContainerProfile | null;
  /** Ошибка последнего чтения сведений; прежние при ней остаются. */
  error: unknown;
}>();
const emit = defineEmits<{ close: []; retry: []; describe: [] }>();
const { t } = useI18n();
const format = useFormatters();

/** Политики перезапуска в записи программы. */
const policies: Record<string, string> = { always: "always", "unless-stopped": "unlessStopped", "on-failure": "onFailure" };

const state = computed(() => {
  if (!profile) return null;
  const { container } = profile;
  return container.health ? `${stateText(container)} · ${t(`containers.health.${container.health}`)}` : stateText(container);
});
const restart = computed(() => {
  const policy = profile?.container.restartPolicy;
  if (!policy) return t(profile?.container.autoRemove ? "containers.restart.removed" : "containers.restart.no");
  return policies[policy] ? t(`containers.restart.${policies[policy]}`) : policy;
});
const limits = computed(() => {
  if (!profile) return null;
  const memory = profile.memoryLimitBytes === null ? [] : [t("containers.details.memory", { value: format.bytes(profile.memoryLimitBytes) })];
  const cpus = profile.cpuLimit === null ? [] : [t("containers.details.cpus", { value: format.number(Number(profile.cpuLimit), 2) })];
  return [...memory, ...cpus].join(", ") || null;
});
const mounts = computed(() => profile?.mounts.map((mount) => `${mount.source} → ${mount.destination}${mount.readOnly ? ` (${t("containers.details.readOnly")})` : ""}`).join("\n") || null);

/** Поля, которые программа может не сообщить. */
const unreported: ReadonlySet<string> = new Set(["started", "finished", "command"]);

/** Время в секундах Unix словами. */
function moment(seconds: number | null): string | null {
  return seconds === null ? null : format.dateTime(seconds * 1000);
}

/**
 * Строки сведений: ключ подписи, значение и то, что это значение — текст
 * сервера. Пустое значение здесь — ответ «этого нет», а не пропуск; чего сервер
 * не сообщил, перечислено в `unreported`.
 */
const rows = computed(() => {
  if (!profile) return [];
  const { container } = profile;
  return [
    { key: "state", value: state.value, code: false },
    { key: "started", value: moment(container.startedAt), code: false },
    // У работающего контейнера время завершения — о прошлом запуске.
    ...(container.state === "running" || container.state === "paused" ? [] : [{ key: "finished", value: moment(container.finishedAt), code: false } as const]),
    { key: "image", value: container.image, code: true },
    { key: "command", value: profile.command, code: true },
    { key: "ports", value: container.ports.join("\n") || null, code: true },
    { key: "mounts", value: mounts.value, code: true },
    { key: "networks", value: profile.networks.join(", ") || null, code: false },
    { key: "restart", value: restart.value, code: false },
    { key: "project", value: container.project, code: false },
    { key: "limits", value: limits.value, code: false },
    { key: "id", value: container.id.slice(0, 12), code: true },
    { key: "environment", value: profile.environment.join(", ") || null, code: true },
  ] as const;
});
</script>

<template>
  <section class="details" :aria-label="t('containers.details.title', { name })" data-containers="details" @keydown.esc.prevent="emit('close')">
    <header>
      <h2>{{ name }}</h2>
      <AppButton class="back" icon="back" data-containers="back" @click="emit('close')">{{ t("containers.details.back") }}</AppButton>
      <AppButton class="cross" variant="quiet" icon="close" :label="t('containers.details.close')" data-containers="close-details" @click="emit('close')" />
    </header>

    <div v-if="error" class="failed" role="alert" data-containers="details-failed">
      <strong>{{ t("containers.details.failed") }}</strong>
      <p v-for="line in failureLines(error)" :key="line">{{ line }}</p>
      <AppButton icon="refresh" data-containers="details-retry" @click="emit('retry')">{{ t("list.retry") }}</AppButton>
    </div>
    <p v-else-if="!profile" class="muted" role="status">{{ t("containers.details.reading") }}</p>

    <template v-if="profile">
      <dl>
        <div v-for="row in rows" :key="row.key" :data-containers-fact="row.key">
          <dt>{{ t(`containers.details.${row.key}`) }}</dt>
          <dd :class="{ code: row.code && row.value, muted: row.value === null }">{{ row.value ?? t(unreported.has(row.key) ? "containers.noData" : "containers.details.none") }}</dd>
        </div>
      </dl>
      <p v-if="profile.environment.length" class="muted note">{{ t("containers.details.environmentNote") }}</p>
      <AppButton icon="file" class="describe" data-containers="describe" @click="emit('describe')">{{ t("containers.actions.describe") }}</AppButton>
      <h3>{{ t("containers.details.journal") }}</h3>
      <p v-if="profile.journal === null" class="muted" data-containers="no-journal">{{ t("containers.details.noJournal", { reason: profile.journalError ?? t("containers.noData") }) }}</p>
      <p v-else-if="!profile.journal.length" class="muted" data-containers="empty-journal">{{ t("containers.details.emptyJournal") }}</p>
      <pre v-else tabindex="0" data-containers="journal">{{ profile.journal.join("\n") }}</pre>
    </template>
  </section>
</template>

<style scoped>
@layer components {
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

  h2 {
    flex: 1;
    min-width: 0;
    font-size: 16px;
    font-weight: 600;
    overflow-wrap: anywhere;
  }

  h3 {
    font-size: 14px;
    font-weight: 600;
  }

  .back {
    display: none;
  }

  .describe {
    align-self: flex-start;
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
    white-space: pre-wrap;
  }

  .code {
    font-family: var(--mono);
    font-size: 13px;
  }

  .muted {
    color: var(--muted);
  }

  .note {
    font-size: 13px;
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

  @container list-screen (width < 1000px) {
    .details {
      flex-basis: 350px;
    }

    dl > div {
      grid-template-columns: 110px 1fr;
    }
  }

  /* Рядом со списком места нет: сведения ложатся поверх него. */
  @container list-screen (width < 860px) {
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
