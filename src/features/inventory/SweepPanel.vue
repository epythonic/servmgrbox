<!--
  Ход обхода и его итог над списком серверов. Удачным итог назван, только если
  обновлены все. Первым стоит изменившийся ключ сервера: это может быть подмена.
-->
<script setup lang="ts">
import { computed } from "vue";
import { useI18n } from "vue-i18n";
import AppButton from "@/shared/ui/AppButton.vue";
import AppIcon from "@/shared/ui/AppIcon.vue";
import { lackLine, missLines, type NameOf } from "./miss-text";
import { useSweep } from "./sweep-store";

const { nameOf } = defineProps<{ nameOf: NameOf }>();
const emit = defineEmits<{ open: [serverId: string] }>();
const { t } = useI18n();
const sweep = useSweep();

/** Строка итога: сервер, который не обновлён или обновлён не весь. */
interface Row {
  id: string;
  name: string;
  lines: string[];
  /** Чем меньше, тем выше: изменившийся ключ, прочие причины, неполные. */
  rank: number;
}

const rows = computed<Row[]>(() => [...sweep.results].flatMap(([id, result]) => {
  const name = nameOf(id);
  // Сервер удалили, пока шёл обход или стоял итог.
  if (result.kind === "updated" || !name) return [];
  if (result.kind === "partial") return [{ id, name, lines: [lackLine(result.records)], rank: 2 }];
  return [{ id, name, lines: missLines(result.miss, id, nameOf), rank: result.miss.code === "hostKeyChanged" ? 0 : 1 }];
}).sort((one, other) => one.rank - other.rank));

/** Сколько серверов кончились так. */
const count = (kind: "updated" | "partial" | "missed"): number => [...sweep.results.values()].filter((result) => result.kind === kind).length;

const summary = computed(() => {
  const updated = count("updated");
  if (updated === sweep.total) return [t("inventory.sweep.all", { count: updated }, updated)];
  const [partial, missed] = [count("partial"), count("missed")];
  return [
    t(sweep.stopping ? "inventory.sweep.stopped" : "inventory.sweep.some", { count: updated, total: sweep.total }),
    ...(partial ? [t("inventory.sweep.partial", { count: partial }, partial)] : []),
    ...(missed ? [t("inventory.sweep.missed", { count: missed }, missed)] : []),
  ];
});
</script>

<template>
  <section v-if="sweep.phase === 'running'" class="sweep" data-sweep="running" :aria-label="t('inventory.sweep.title')">
    <div class="head">
      <p role="status" data-sweep="progress">{{ t(sweep.stopping ? "inventory.sweep.stopping" : "inventory.sweep.progress", { count: sweep.results.size, total: sweep.total }) }}</p>
      <AppButton icon="stop" :disabled="sweep.stopping" data-sweep="stop" @click="sweep.stop()">{{ t("inventory.sweep.stop") }}</AppButton>
    </div>
    <progress :value="sweep.results.size" :max="sweep.total" :aria-label="t('inventory.sweep.title')" />
    <p class="muted" data-sweep="current">{{ sweep.current.map(nameOf).filter(Boolean).join(", ") }}</p>
  </section>
  <section v-else-if="sweep.phase === 'done' || sweep.problem.length" class="sweep" data-sweep="done" :aria-label="t('inventory.sweep.title')">
    <div class="head">
      <div v-if="sweep.problem.length" role="alert"><p v-for="line in sweep.problem" :key="line">{{ line }}</p></div>
      <p v-else role="status" data-sweep="summary">{{ summary.join(" ") }}</p>
      <AppButton variant="quiet" icon="close" :label="t('inventory.sweep.dismiss')" data-sweep="dismiss" @click="sweep.dismiss()" />
    </div>
    <ul v-if="sweep.phase === 'done' && rows.length">
      <li v-for="row in rows" :key="row.id" :class="{ danger: row.rank === 0 }" :data-sweep-row="row.id">
        <button type="button" class="name" :title="t('inventory.sweep.open', { name: row.name })" @click="emit('open', row.id)"><AppIcon v-if="row.rank === 0" name="warning" :size="14" /> {{ row.name }}</button>
        <div class="lines"><p v-for="(line, index) in row.lines" :key="index">{{ line }}</p></div>
      </li>
    </ul>
  </section>
</template>

<style scoped>
@layer components {
  .sweep {
    display: flex;
    flex-direction: column;
    gap: 10px;
    padding: 12px 14px;
    border: 1px solid var(--line);
    border-radius: 8px;
    background: var(--panel);
    overflow-wrap: anywhere;
  }

  .head {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 12px;
  }

  progress {
    width: 100%;
    height: 6px;
    accent-color: var(--acc);
  }

  .muted {
    min-height: 1.4em;
    color: var(--muted);
    font-size: 13px;
  }

  ul {
    max-height: 320px;
    overflow-y: auto;
    scrollbar-color: var(--line-strong) transparent;
  }

  li {
    display: flex;
    align-items: baseline;
    gap: 10px;
    padding: 6px 8px;

    & + li {
      border-top: 1px solid var(--line);
    }
  }

  .danger {
    border-radius: 6px;
    background: var(--err-soft);
  }

  .name {
    flex: 0 0 min(180px, 35%);
    padding: 0;
    border: 0;
    background: none;
    color: var(--text);
    font: inherit;
    font-weight: 600;
    text-align: left;
    text-decoration: underline;
    cursor: pointer;
  }

  .lines {
    flex: 1;
    min-width: 0;
    font-size: 13px;
  }
}
</style>
