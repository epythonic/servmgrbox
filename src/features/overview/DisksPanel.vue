<!--
  Файловые системы: смонтированная в «/» и до пяти самых заполненных остальных.
  Занятая больше чем на 90 % и молчащая выделены, и не только цветом: рядом стоит подпись.
-->
<script setup lang="ts">
import { computed } from "vue";
import { useI18n } from "vue-i18n";
import type { FileSystem } from "@/shared/api/models";
import { useFormatters } from "@/shared/i18n/format";
import { fullPercent } from "@/shared/lib/file-systems";
import MeterBar from "@/shared/ui/MeterBar.vue";
import PanelBox from "@/shared/ui/PanelBox.vue";
import { pickDisks } from "./metrics";

const { disks } = defineProps<{ disks: readonly FileSystem[] }>();
const emit = defineEmits<{
  /** Пользователь просит раздел «Место на диске»; его открывает каркас. */
  more: [];
}>();
const { t } = useI18n();
const format = useFormatters();

const shown = computed(() => pickDisks(disks));
const rows = computed(() => [...(shown.value.root ? [shown.value.root] : []), ...shown.value.others]);
</script>

<template>
  <PanelBox :title="t('overview.disks.title')" data-overview="disks">
    <template #actions>
      <button type="button" class="link" data-overview="open-disk" @click="emit('more')">{{ t("overview.disks.more") }}</button>
    </template>
    <ul v-if="rows.length" class="rows">
      <li v-for="disk in rows" :key="disk.mount" :data-overview-disk="disk.mount">
        <span class="mount">{{ disk.mount }}</span>
        <template v-if="disk.space">
          <strong>{{ format.percent(disk.space.percent) }}</strong>
          <MeterBar :share="disk.space.percent / 100" :tone="disk.space.percent > fullPercent ? 'warn' : 'normal'" :label="t('overview.disk.meter', { mount: disk.mount })" />
          <span class="amount">{{ t("overview.usedOf", { used: format.bytes(disk.space.usedBytes), total: format.bytes(disk.space.totalBytes) }) }} · {{ disk.source }}</span>
          <span v-if="disk.space.percent > fullPercent" class="warning" data-overview="disk-warning">{{ t("overview.disk.nearlyFull", { percent: format.percent(fullPercent) }) }}</span>
        </template>
        <template v-else>
          <span class="amount">{{ disk.source }}</span>
          <span v-if="disk.silent" class="warning" data-overview="disk-silent">{{ t("overview.disk.silent") }}</span>
          <span v-else class="amount">{{ t("overview.disk.noSize") }}</span>
        </template>
      </li>
    </ul>
    <p v-else class="empty">{{ t("overview.disks.empty") }}</p>
    <p v-if="shown.hidden" class="empty">{{ t("overview.disks.hidden", { count: format.number(shown.hidden) }, shown.hidden) }}</p>
  </PanelBox>
</template>

<style scoped>
@layer components {
  .rows {
    display: grid;
    gap: 12px;

    li {
      display: grid;
      grid-template-columns: 1fr auto;
      align-items: baseline;
      gap: 4px 12px;
    }

    strong {
      font-variant-numeric: tabular-nums;
    }

    .meter-bar,
    .amount,
    .warning {
      grid-column: 1 / -1;
    }
  }

  .mount {
    font-family: var(--mono);
    overflow-wrap: anywhere;
  }

  .amount,
  .empty {
    color: var(--muted);
    font-size: 13px;
    overflow-wrap: anywhere;
  }

  .warning {
    justify-self: start;
    padding: 1px 8px;
    border-radius: 4px;
    background: var(--warn-soft);
    color: var(--warn);
    font-size: 13px;
    font-weight: 500;
  }

  .link {
    color: var(--acc);
    font-size: 13px;
    cursor: pointer;

    &:hover {
      text-decoration: underline;
    }
  }
}
</style>
