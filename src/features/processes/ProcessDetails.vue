<!-- Выбранный процесс: чей он, чем занят, какой службе принадлежит и как его завершить. -->
<script setup lang="ts">
import { computed } from "vue";
import { useI18n } from "vue-i18n";
import type { ProcessList } from "@/shared/api/models";
import { useFormatters } from "@/shared/i18n/format";
import { errorText } from "@/shared/lib/error-text";
import type { SectionId, SectionTarget } from "@/shared/sections";
import AppButton from "@/shared/ui/AppButton.vue";
import { ageOf, untouchable, userOf, type ProcessRow } from "./processes";
import type { Selection } from "./store";

const { selection, list, rows } = defineProps<{
  selection: Selection;
  list: ProcessList;
  /** Все процессы сервера: среди них родитель и дети. */
  rows: readonly ProcessRow[];
  /** Процессу сейчас отправляется сигнал. */
  acting: boolean;
  /** Есть ли на сервере эти разделы. */
  canOpenServices: boolean;
  canOpenContainers: boolean;
}>();
const emit = defineEmits<{ end: [force: boolean]; select: [key: string | null]; open: [section: SectionId, target?: SectionTarget] }>();
const { t } = useI18n();
const format = useFormatters();

const row = computed(() => selection.row);
const details = computed(() => selection.details);
const parent = computed(() => rows.find(({ pid }) => pid === row.value.parent) ?? null);
const children = computed(() => rows.filter((one) => one.parent === row.value.pid).length);
/** Почему завершить нельзя; `null` — можно. */
const reason = computed(() => (selection.ended ? null : untouchable(row.value)));
const unit = computed(() => details.value?.unit ?? null);
const memory = computed(() => {
  const { memoryBytes } = row.value;
  if (memoryBytes === null) return t("processes.unknown");
  return list.memoryTotalBytes === null ? format.bytes(memoryBytes) : `${format.bytes(memoryBytes)} (${format.percent((memoryBytes * 100) / list.memoryTotalBytes, 1)})`;
});
const container = computed(() => {
  const found = details.value?.container;
  return found ? `${found.engine === "docker" ? "Docker" : "Podman"}, ${found.id}` : "";
});
const facts = computed(() => [
  { id: "user", label: t("processes.columns.user"), value: userOf(row.value) },
  { id: "state", label: t("processes.details.state"), value: t(`processes.states.${row.value.state}`) },
  { id: "cpu", label: t("processes.columns.cpu"), value: row.value.cpu === null ? t("processes.unknown") : format.percent(row.value.cpu, 1) },
  { id: "memory", label: t("processes.columns.memory"), value: memory.value },
  { id: "age", label: t("processes.columns.age"), value: format.duration(ageOf(row.value, list)) },
  { id: "threads", label: t("processes.details.threads"), value: format.number(row.value.threads) },
  { id: "children", label: t("processes.details.children"), value: children.value ? format.number(children.value) : "" },
  { id: "unit", label: t("processes.details.unit"), value: unit.value ? (unit.value.user ? t("processes.details.userUnit", { unit: unit.value.name }) : unit.value.name) : "" },
  { id: "container", label: t("processes.details.container"), value: container.value },
  { id: "folder", label: t("processes.details.folder"), value: details.value?.folder ?? "" },
  { id: "program", label: t("processes.details.program"), value: details.value?.program ?? "" },
].filter(({ value }) => value));
</script>

<template>
  <div class="selection" data-processes="selection">
    <div class="line" role="toolbar" :aria-label="t('processes.details.selected', { name: row.name })">
      <strong class="title" data-processes="selected">{{ row.name }} ({{ row.pid }})</strong>
      <template v-if="!selection.ended && !reason">
        <AppButton icon="stop" :disabled="acting" data-processes="end" @click="emit('end', false)">{{ t("processes.actions.end") }}</AppButton>
        <AppButton :disabled="acting" data-processes="kill" @click="emit('end', true)">{{ t("processes.actions.kill") }}</AppButton>
      </template>
      <AppButton v-if="unit && !unit.user && canOpenServices" icon="services" data-processes="open-service" @click="emit('open', 'services', { kind: 'services', query: unit.name })">{{ t("processes.details.openService") }}</AppButton>
      <AppButton v-if="details?.container && canOpenContainers" icon="container" data-processes="open-container" @click="emit('open', 'containers', { kind: 'containers', query: details.container.id })">{{ t("processes.details.openContainer") }}</AppButton>
      <AppButton variant="quiet" icon="close" :label="t('processes.details.clear')" data-processes="clear" @click="emit('select', null)" />
    </div>
    <p v-if="selection.ended" role="status" class="note" data-processes="ended">{{ t("processes.details.ended") }}</p>
    <p v-else-if="reason" class="note" data-processes="untouchable">{{ t(`processes.failure.${reason}`, { process: row.name }) }}</p>
    <p v-else-if="row.guardsAccess" class="note" data-processes="access">{{ t("processes.details.access") }}</p>
    <code v-if="details?.command ?? row.command" class="full" data-processes="command">{{ details?.command ?? row.command }}</code>
    <dl class="facts" data-processes="facts">
      <template v-for="fact in facts" :key="fact.id">
        <dt>{{ fact.label }}</dt>
        <dd :data-processes-fact="fact.id">{{ fact.value }}</dd>
      </template>
      <template v-if="parent">
        <dt>{{ t("processes.details.parent") }}</dt>
        <dd><button type="button" class="link" data-processes="parent" @click="emit('select', parent.key)">{{ parent.name }} ({{ parent.pid }})</button></dd>
      </template>
    </dl>
    <p v-if="selection.error !== null" class="muted" role="status" data-processes="details-error">{{ t("processes.details.failed") }} {{ errorText(selection.error) }}</p>
  </div>
</template>

<style scoped>
@layer components {
  .selection {
    display: flex;
    flex: 1;
    flex-direction: column;
    gap: 6px;
    align-self: stretch;
    min-width: 0;
    max-height: 44vh;
    padding: 8px 12px;
    overflow: auto;
    border: 1px solid var(--line);
    border-radius: 8px;
    background: var(--sel);
    overflow-wrap: anywhere;
  }

  .line {
    display: flex;
    flex: none;
    flex-wrap: wrap;
    align-items: center;
    gap: 8px;
    min-width: 0;
  }

  .title {
    flex: 1 1 80px;
    min-width: 0;
    font-weight: 600;
  }

  .note {
    flex: none;
    padding: 6px 10px;
    border-radius: 6px;
    background: var(--info-soft);
  }

  .full {
    flex: none;
    max-height: 96px;
    overflow: auto;
    font-family: var(--mono);
    font-size: 13px;
    user-select: text;
  }

  .facts {
    display: grid;
    flex: none;
    grid-template-columns: max-content minmax(0, 1fr);
    gap: 4px 12px;
    margin: 0;

    & dt {
      color: var(--muted);
    }

    & dd {
      margin: 0;
      user-select: text;
    }
  }

  .link {
    color: var(--acc);
    text-align: start;
    text-decoration: underline;
  }

  .muted {
    color: var(--muted);
  }
}
</style>
