<!-- Таблица команд: имя, начало текста, где доступна и чем закончился последний запуск. -->
<script setup lang="ts">
import { computed, onMounted, useTemplateRef, watch } from "vue";
import { useI18n } from "vue-i18n";
import type { SavedCommand } from "@/shared/api/models";
import RecordTable, { type RecordColumn } from "@/shared/ui/RecordTable.vue";
import { isGood } from "./commands";
import type { Run } from "./store";

const { commands, runs, selected } = defineProps<{
  commands: readonly SavedCommand[];
  runs: ReadonlyMap<string, Run>;
  selected: string | null;
}>();
const emit = defineEmits<{ select: [id: string]; edit: [command: SavedCommand] }>();
const { t } = useI18n();
const table = useTemplateRef<HTMLElement>("table");

/** Возвращает выбранную строку на вид. */
function reveal(): void {
  table.value?.querySelector("tr.selected")?.scrollIntoView({ block: "nearest" });
}
// Сведения о команде и вывод запуска укорачивают таблицу, а новая команда
// встаёт по имени: выбранная строка иначе ушла бы из вида.
watch(() => [selected, selected !== null && runs.get(selected)?.id], reveal, { flush: "post" });
onMounted(reveal);

const columns = computed((): RecordColumn[] => [
  { key: "text", label: t("commands.columns.text") },
  { key: "scope", label: t("commands.columns.scope"), spare: 2 },
  { key: "last", label: t("commands.columns.last"), spare: 1 },
]);

/** Последний запуск одним словом и его цвет; `null`, если запусков не было. */
function lastOf({ id }: SavedCommand): { text: string; tone: "good" | "bad" | "going" } | null {
  const run = runs.get(id);
  if (!run) return null;
  if (run.refusal) return { text: t("commands.last.refused"), tone: "bad" };
  const { outcome } = run;
  if (!outcome) return { text: t("commands.last.running"), tone: "going" };
  if (outcome.status !== "finished") return { text: t(`commands.last.${outcome.status}`), tone: outcome.status === "unknown" ? "bad" : "going" };
  return isGood(outcome) ? { text: t("commands.last.done"), tone: "good" } : { text: t("commands.last.code", { code: String(outcome.exitCode) }), tone: "bad" };
}

/** Просит открыть форму команды. */
function edit(id: string): void {
  const command = commands.find((item) => item.id === id);
  if (command) emit("edit", command);
}
</script>

<template>
  <div ref="table" class="table">
    <RecordTable scope="commands" :name-label="t('commands.columns.name')" :columns="columns" :rows="commands" :key-of="(row) => row.id" :name-of="(row) => row.name" :selected="selected" :has-more="false" @select="emit('select', $event)" @details="edit">
      <template #cell="{ row, column }">
        <code v-if="column === 'text'" class="text" :title="row.command">{{ row.command.split("\n", 1)[0] }}<template v-if="row.command.includes('\n')"> …</template></code>
        <span v-else-if="column === 'scope'" class="muted">{{ t(row.serverId === null ? "commands.scope.everywhere" : "commands.scope.here") }}</span>
        <span v-else-if="lastOf(row)" :class="lastOf(row)?.tone">{{ lastOf(row)?.text }}</span>
      </template>
    </RecordTable>
  </div>
</template>

<style scoped>
@layer components {
  .table {
    display: flex;
    flex-direction: column;
    min-height: 0;
  }

  .text {
    font-family: var(--mono);
  }

  .muted {
    color: var(--muted);
  }

  /* Исход назван словом; цвет только помогает его найти. */
  .good {
    color: var(--acc);
  }

  .going {
    color: var(--warn);
  }

  .bad {
    color: var(--err);
  }
}
</style>
