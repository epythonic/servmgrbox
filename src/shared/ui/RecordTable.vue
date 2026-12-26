<!--
  Таблица записей: контейнеров, образов, томов или сетей. Щелчок по строке
  выбирает запись, двойной просит открыть сведения. Содержимое ячеек, кроме
  первой, рисует экран. Столбцы с меньшей важностью уходят из узкой таблицы.
-->
<script setup lang="ts" generic="T">
import { useI18n } from "vue-i18n";
import AppButton from "./AppButton.vue";

/** Столбец после имени. */
export interface RecordColumn {
  key: string;
  label: string;
  /** Когда столбец уходит: 1 — последним, 3 — первым; без него остаётся всегда. */
  spare?: 1 | 2 | 3;
}

const { scope } = defineProps<{
  /** Раздел в пометках `data-…`, по которым строки и ячейки находят проверки. */
  scope: string;
  /** Подпись столбца имени. */
  nameLabel: string;
  columns: readonly RecordColumn[];
  rows: readonly T[];
  keyOf: (row: T) => string;
  nameOf: (row: T) => string;
  selected: string | null;
  hasMore: boolean;
  /** Имена короткие: столбец занимает столько, сколько нужно им, и не обрезает их. */
  shortNames?: boolean;
}>();
const emit = defineEmits<{ select: [key: string]; details: [key: string]; more: [] }>();
defineSlots<{ cell: (props: { row: T; column: string }) => unknown; name?: (props: { row: T }) => unknown }>();
const { t } = useI18n();
/** Пометка строки: в ней имя записи. */
const rowMark = `data-${scope}-row`;

/** Пометка части таблицы для проверок интерфейса. */
function mark(part: string): Record<string, string> {
  return { [`data-${scope}`]: part };
}
</script>

<template>
  <div class="scroll">
    <table class="records" v-bind="mark('table')">
      <thead>
        <tr>
          <th scope="col">{{ nameLabel }}</th>
          <th v-for="column in columns" :key="column.key" scope="col" :class="column.spare && `spare-${column.spare}`">{{ column.label }}</th>
        </tr>
      </thead>
      <tbody>
        <tr v-for="row in rows" :key="keyOf(row)" :class="{ selected: keyOf(row) === selected }" :[rowMark]="nameOf(row)" @click="emit('select', keyOf(row))" @dblclick="emit('details', keyOf(row))">
          <th scope="row" class="name" :class="{ short: shortNames }">
            <!-- Щелчок обрабатывает строка: кнопка нужна клавиатуре и экранному диктору. -->
            <button type="button" class="pick" :title="nameOf(row)" :aria-pressed="keyOf(row) === selected" v-bind="mark('name')">
              <span class="text">{{ nameOf(row) }}</span>
              <slot name="name" :row="row" />
            </button>
          </th>
          <td v-for="column in columns" :key="column.key" :class="column.spare && `spare-${column.spare}`" v-bind="mark(column.key)">
            <slot name="cell" :row="row" :column="column.key" />
          </td>
        </tr>
      </tbody>
    </table>
    <div v-if="hasMore" class="more">
      <AppButton v-bind="mark('more')" @click="emit('more')">{{ t("list.more") }}</AppButton>
    </div>
  </div>
</template>

<style scoped>
@layer components {
  .scroll {
    min-height: 0;
    overflow: auto;
    border: 1px solid var(--line);
    border-radius: 8px;
    background: var(--panel);
    container: records-table / inline-size;
  }

  .records {
    width: 100%;
    min-width: 420px;
    border-spacing: 0;
    border-collapse: separate;
  }

  th,
  td {
    height: 36px;
    padding: 0 12px;
    border-bottom: 1px solid var(--line);
    font-weight: 400;
    text-align: start;
    white-space: nowrap;
  }

  td {
    max-width: 340px;
    overflow: hidden;
    text-overflow: ellipsis;
  }

  thead th {
    position: sticky;
    top: 0;
    z-index: 1;
    height: 34px;
    background: var(--panel);
    color: var(--muted);
    font-size: 13px;
  }

  tbody tr {
    cursor: default;

    &:last-child :is(th, td) {
      border-bottom: 0;
    }

    &:hover :is(th, td) {
      background: var(--hover);
    }

    &.selected :is(th, td) {
      background: var(--sel);
    }
  }

  .name {
    width: 40%;
    max-width: 0;

    &.short {
      width: 1px;
      max-width: none;
    }
  }

  .pick {
    display: flex;
    align-items: center;
    gap: 8px;
    width: 100%;
    min-height: 30px;
    border-radius: 6px;
  }

  .text {
    flex: 0 1 auto;
    overflow: hidden;
    text-overflow: ellipsis;

    /* Два пробела подряд — часть имени. */
    white-space: pre;
  }

  .more {
    display: flex;
    justify-content: center;
    padding: 10px;
    border-top: 1px solid var(--line);
  }

  @container records-table (width < 1000px) {
    .spare-3 {
      display: none;
    }
  }

  @container records-table (width < 780px) {
    .spare-2 {
      display: none;
    }
  }

  @container records-table (width < 600px) {
    .spare-1 {
      display: none;
    }
  }
}
</style>
