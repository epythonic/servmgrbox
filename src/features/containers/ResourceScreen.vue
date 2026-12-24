<!--
  Общий экран образов, томов и сетей: список с поиском, создание или
  скачивание, удаление и полное описание. Чем один раздел отличается от
  другого — столбцы и строки, — сообщает экран раздела.
-->
<script setup lang="ts">
import { computed, onBeforeUnmount, onMounted, ref } from "vue";
import { useI18n } from "vue-i18n";
import { useFormatters } from "@/shared/i18n/format";
import { usePolling } from "@/shared/lib/polling";
import AppButton from "@/shared/ui/AppButton.vue";
import ListFrame from "@/shared/ui/ListFrame.vue";
import RecordTable, { type RecordColumn } from "@/shared/ui/RecordTable.vue";
import SearchField from "@/shared/ui/SearchField.vue";
import { kinds, readFailure, removeResource, type PlainSection } from "./actions";
import { refreshPeriodMs } from "./containers";
import DescriptionDialog from "./DescriptionDialog.vue";
import NameDialog from "./NameDialog.vue";
import { useContainers } from "./store";

/** Строка таблицы: всё в ней уже слова. */
export interface ResourceRow {
  /** Ключ записи: им её называют программе. */
  key: string;
  /** Подпись вместо ключа, если ключ человеку ничего не говорит. */
  label?: string;
  /** Текст ячеек по ключам столбцов; `null` — сервер этого не сообщил. */
  cells: Readonly<Record<string, string | null>>;
  /** Удаление предложить можно. */
  removable: boolean;
}

const { serverId, section, rows } = defineProps<{
  serverId: string;
  section: PlainSection;
  title: string;
  /** Подпись кнопки, которая создаёт или скачивает. */
  createLabel: string;
  columns: readonly RecordColumn[];
  /** Строки, подходящие под поиск, по порядку показа. */
  rows: readonly ResourceRow[];
}>();
const { t } = useI18n();
const format = useFormatters();
const store = useContainers();

const list = computed(() => store.stateOf(serverId).lists[section]);
const failure = computed(() => readFailure(list.value.error));
const total = computed(() => list.value.items?.length ?? 0);
const shown = computed(() => rows.slice(0, list.value.shown));
const chosen = computed(() => rows.find((row) => row.key === list.value.selected) ?? null);
const acting = computed(() => chosen.value !== null && store.stateOf(serverId).acting.has(chosen.value.key));
const query = computed({ get: () => list.value.query, set: (value) => { store.search(serverId, section, value); } });
/** Открыто ли окно, в котором набирают имя. */
const naming = ref(false);
/** Ключ записи, чьё описание открыто: оно не переходит к другой, если эта исчезла. */
const described = ref<string | null>(null);

usePolling(() => store.poll(serverId, section, true), refreshPeriodMs);
onMounted(() => { store.enter(serverId, section); });
onBeforeUnmount(() => { store.leave(serverId, section); });

/** Читает список сейчас, мимо расписания. Пока чтение идёт, просьба не нужна. */
function refreshNow(): void {
  if (!list.value.reading) void store.poll(serverId, section, false);
}

/** Выбирает запись и открывает её описание. */
function describe(key: string): void {
  store.select(serverId, section, key);
  described.value = key;
}
</script>

<template>
  <ListFrame scope="containers" :title="title" :ready="list.items !== null" :incomplete="list.truncated ? t('containers.truncated', { count: format.number(total) }) : null" :read-at="list.readAt" :period-ms="refreshPeriodMs" :failed="list.error !== null" :error="failure.error" :error-title="failure.title" :failed-title="t('containers.failed')" :notice="list.notice" :data-containers-server="serverId" @refresh="refreshNow" @dismiss="store.setNotice(serverId, section, null)">
    <template #actions>
      <AppButton variant="primary" :icon="section === 'images' ? 'download' : 'plus'" data-containers="create" @click="naming = true">{{ createLabel }}</AppButton>
    </template>
    <template #toolbar>
      <div class="toolbar"><SearchField v-model="query" :label="t('containers.toolbar.searchAny')" data-containers="search" /></div>
    </template>

    <p v-if="!shown.length" class="muted" role="status" data-containers="empty">{{ list.query.trim() ? t("containers.list.noMatches", { query: list.query.trim() }) : t("containers.list.none") }}</p>
    <RecordTable v-else scope="containers" :name-label="t('containers.columns.name')" :columns="columns" :rows="shown" :key-of="(row) => row.key" :name-of="(row) => row.label ?? row.key" :selected="list.selected" :has-more="rows.length > shown.length" @select="store.select(serverId, section, $event)" @details="describe" @more="store.more(serverId, section)">
      <template #cell="{ row, column }">
        <span class="muted" :title="row.cells[column] ?? undefined">{{ row.cells[column] ?? t("containers.noData") }}</span>
      </template>
    </RecordTable>
    <div class="under">
      <div v-if="chosen" class="actions" role="toolbar" :aria-label="t('containers.actions.selected', { name: chosen.label ?? chosen.key })" data-containers="actions">
        <span class="selected" :title="chosen.key" data-containers="selected">{{ chosen.label ?? chosen.key }}</span>
        <AppButton v-if="chosen.removable" icon="trash" :disabled="acting" data-containers-action="remove" @click="removeResource(serverId, section, chosen.key)">{{ t("containers.actions.remove") }}</AppButton>
        <AppButton icon="info" data-containers="describe" @click="described = chosen.key">{{ t("containers.actions.describe") }}</AppButton>
        <AppButton variant="quiet" icon="close" :label="t('containers.actions.clear')" data-containers="clear" @click="store.select(serverId, section, null)" />
      </div>
      <p v-else class="muted" data-containers="foot">{{ t("containers.list.shown", { shown: format.number(shown.length), total: format.number(total) }) }}</p>
    </div>

    <NameDialog v-if="naming" :server-id="serverId" :section="section" @close="naming = false" />
    <DescriptionDialog v-if="described !== null" :server-id="serverId" :kind="kinds[section]" :name="described" @close="described = null" />
  </ListFrame>
</template>

<style scoped>
@layer components {
  .toolbar {
    display: flex;
  }

  .muted {
    color: var(--muted);
  }

  /* Действия занимают место подписи и той же высоты: появившись, они не сдвигают строки. */
  .under {
    display: flex;
    flex: none;
    align-items: center;
    min-height: 48px;
  }

  .actions {
    display: flex;
    flex: 1;
    align-items: center;
    gap: 8px;
    min-width: 0;
    padding: 8px 12px;
    border: 1px solid var(--line);
    border-radius: 8px;
    background: var(--sel);
  }

  .selected {
    flex: 1 1 0;
    min-width: 0;
    overflow: hidden;
    font-weight: 600;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
}
</style>
