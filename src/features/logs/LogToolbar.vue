<!--
  Управление журналом вкладки: какой журнал, сколько строк, с какого времени, какой
  важности, поиск по полученному, пауза, копирование. Чего источник не понимает,
  того здесь нет.
-->
<script setup lang="ts">
import { computed } from "vue";
import { useI18n } from "vue-i18n";
import type { LogLevel, LogPeriod } from "@/shared/api/models";
import { useFormatters } from "@/shared/i18n/format";
import AppButton from "@/shared/ui/AppButton.vue";
import type { IconName } from "@/shared/ui/icon-paths";
import SearchField from "@/shared/ui/SearchField.vue";
import { knowsPeriod, sourceName } from "./sources";
import { lineCounts, type LogView } from "./store";

const { view, found, copied } = defineProps<{
  view: LogView;
  /** Сколько строк подошло под поиск; `null`, если ничего не ищут. */
  found: number | null;
  /** Строки только что скопированы. */
  copied: boolean;
}>();
const emit = defineEmits<{
  choose: [];
  change: [choice: { lines?: number; since?: LogPeriod | null; level?: LogLevel | null }];
  search: [query: string];
  pause: [paused: boolean];
  copy: [];
  clear: [];
}>();
const { t } = useI18n();
const format = useFormatters();

const icons: Record<LogView["source"]["kind"], IconName> = { system: "logs", service: "services", container: "container", compose: "stack", file: "file" };
const origin = computed(() => view.started?.origin ?? null);
const query = computed({ get: () => view.query, set: (value) => { emit("search", value); } });
const lines = computed({ get: () => view.lines, set: (value) => { emit("change", { lines: value }); } });
const since = computed({ get: () => view.since, set: (value) => { emit("change", { since: value }); } });
const level = computed({ get: () => view.level, set: (value) => { emit("change", { level: value }); } });
</script>

<template>
  <div class="toolbar">
    <AppButton class="source" :icon="icons[view.source.kind]" :title="t('logs.choose')" data-logs="choose" @click="emit('choose')">
      <span class="name">{{ sourceName(view.source) }}</span>
    </AppButton>
    <select v-model="lines" :aria-label="t('logs.count.label')" data-logs="count">
      <option v-for="count in lineCounts" :key="count" :value="count">{{ t("logs.count.last", { count: format.number(count) }, count) }}</option>
    </select>
    <select v-if="origin && knowsPeriod(origin)" v-model="since" :aria-label="t('logs.since.label')" data-logs="since">
      <option :value="null">{{ t("logs.since.any") }}</option>
      <option value="hour">{{ t("logs.since.hour") }}</option>
      <option value="today">{{ t("logs.since.today") }}</option>
    </select>
    <select v-if="origin?.kind === 'journal'" v-model="level" :aria-label="t('logs.level.label')" data-logs="level">
      <option :value="null">{{ t("logs.level.any") }}</option>
      <option value="warning">{{ t("logs.level.warning") }}</option>
      <option value="error">{{ t("logs.level.error") }}</option>
    </select>
    <SearchField v-model="query" class="search" :label="t('logs.search')" data-logs="search" />
    <span v-if="found !== null" class="muted" role="status" data-logs="found">{{ t("logs.found", { count: format.number(found) }, found) }}</span>
    <span class="space" />
    <AppButton v-if="view.state === 'live' || view.paused" :icon="view.paused ? 'play' : 'pause'" :pressed="view.paused" data-logs="pause" @click="emit('pause', !view.paused)">
      {{ !view.paused ? t("logs.pause") : view.waiting ? t("logs.continueWaiting", { count: format.number(view.waiting) }, view.waiting) : t("logs.continue") }}
    </AppButton>
    <AppButton variant="quiet" :icon="copied ? 'check' : 'copy'" :label="copied ? t('logs.copied') : t('logs.copy')" data-logs="copy" @click="emit('copy')" />
    <AppButton variant="quiet" icon="trash" :label="t('logs.clear')" data-logs="clear" @click="emit('clear')" />
  </div>
</template>

<style scoped>
@layer components {
  .toolbar {
    display: flex;
    flex: none;
    flex-wrap: wrap;
    align-items: center;
    gap: 6px 8px;
    padding: 6px 8px 6px 12px;
  }

  .source {
    max-width: 320px;
  }

  .name {
    overflow: hidden;
    text-overflow: ellipsis;
  }

  select {
    min-height: 30px;
    padding: 0 6px;
    border: 1px solid var(--line);
    border-radius: 6px;
    background: var(--panel);
  }

  .search {
    flex: 0 1 220px;
  }

  .muted {
    color: var(--muted);
    font-size: 13px;
    white-space: nowrap;
  }

  .space {
    flex: 1;
  }
}
</style>
