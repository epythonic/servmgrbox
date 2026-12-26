<!--
  Сводка сервера в его строке списка: нынешние величины или последние известные с
  их временем. Стоит внутри кнопки, поэтому состоит из строчных элементов.
-->
<script setup lang="ts">
import { computed } from "vue";
import { useI18n } from "vue-i18n";
import type { ProblemLevel } from "@/shared/api/models";
import { isConnected } from "@/shared/api/sessions";
import { useFormatters } from "@/shared/i18n/format";
import ProblemMark from "./ProblemMark.vue";
import { useProblems } from "./store";
import { useSummaries } from "./summaries";
import { shortMount } from "./summary";

const { serverId } = defineProps<{ serverId: string }>();
const { t } = useI18n();
const format = useFormatters();
const problems = useProblems();
const summaries = useSummaries();
const shown = computed(() => summaries.shownOf(serverId));

/** Величина в строке. */
interface Item {
  key: "memory" | "disk" | "load" | "uptime";
  label: string;
  value: string;
  /** Полный путь, если он сокращён. */
  title?: string;
  mark: ProblemLevel | null;
}

const items = computed<Item[]>(() => {
  if (!shown.value) return [];
  const { summary: { memoryPercent, disk, load, cores }, live, uptimeSeconds, marks } = shown.value;
  const unknown = t("summary.noData");
  /** Нагрузка: без числа ядер сравнивать её не с чем. */
  const loadText = (value: number): string => (cores === null ? format.fixed(value, 2) : t("summary.loadValue", { load: format.fixed(value, 2), cores }, cores));
  return [
    { key: "memory", label: t("summary.memory"), value: memoryPercent === null ? unknown : format.percent(memoryPercent), mark: marks.memory },
    { key: "disk", label: disk ? t("summary.disk", { mount: shortMount(disk.mount) }) : t("summary.disks"), value: disk ? format.percent(disk.percent) : unknown, title: disk && shortMount(disk.mount) !== disk.mount ? disk.mount : undefined, mark: marks.disk },
    { key: "load", label: t("summary.load"), value: load === null ? unknown : loadText(load), mark: marks.load },
    ...(live ? [{ key: "uptime" as const, label: t("summary.uptime"), value: uptimeSeconds === null ? unknown : format.duration(uptimeSeconds), mark: null }] : []),
  ];
});

/** Что сказать, пока величин нет: у неподключённого сервера — ничего. */
const waiting = computed(() => {
  if (shown.value || !isConnected(serverId)) return null;
  return problems.stateOf(serverId)?.system.failure ? t("problems.failure.system") : t("summary.reading");
});
</script>

<template>
  <span v-if="shown" :class="['server-summary', { past: !shown.fresh }]" :data-summary="shown.fresh ? 'now' : 'past'">
    <span v-if="!shown.fresh" data-summary-item="time">{{ t("summary.asOf", { time: format.dateTime(shown.summary.readAt) }) }}<span class="visually-hidden">. </span></span>
    <span v-for="item in items" :key="item.key" class="item" :title="item.title" :data-summary-item="item.key">
      <ProblemMark v-if="item.mark" :level="item.mark" :size="13" />
      <span class="label">{{ item.label }}</span>{{ " " }}<span class="value">{{ item.value }}</span><span class="visually-hidden">. </span>
    </span>
    <span v-if="shown.summary.level" class="item" data-summary-item="problems">
      <ProblemMark v-if="shown.live" :level="shown.summary.level" :size="13" />
      <span class="value">{{ t("summary.problems", { level: t(`problems.level.${shown.summary.level}`), count: format.number(shown.summary.problems) }, shown.summary.problems) }}</span>
    </span>
  </span>
  <span v-else-if="waiting" class="server-summary past" data-summary="waiting">{{ waiting }}</span>
</template>

<style scoped>
@layer components {
  .server-summary {
    display: flex;
    flex-wrap: wrap;
    gap: 2px 16px;
    min-width: 0;
    color: var(--muted);
    font-size: 13px;
    font-variant-numeric: tabular-nums;
  }

  .item {
    display: inline-flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 0 5px;
    min-width: 0;
    overflow-wrap: anywhere;
  }

  .value {
    color: var(--text);
  }

  .past .value {
    color: inherit;
  }
}
</style>
