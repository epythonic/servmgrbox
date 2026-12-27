<!--
  Что совпало с запросом у сервера, найденного не по имени: до трёх строк, число
  остальных и время сведений. Стоит внутри кнопки, поэтому состоит из строчных
  элементов.
-->
<script setup lang="ts">
import { computed } from "vue";
import { useI18n } from "vue-i18n";
import { useFormatters } from "@/shared/i18n/format";
import type { InventoryHit } from "./search";

const { hits } = defineProps<{ hits: readonly InventoryHit[] }>();
const { t } = useI18n();
const format = useFormatters();
/** Сколько совпадений помещается в строку сервера. */
const limit = 3;
const shown = computed(() => hits.slice(0, limit));
/** Время самых старых из показанных сведений: остальные не старше. */
const readAt = computed(() => {
  const times = shown.value.flatMap((hit) => (hit.readAt === null ? [] : [hit.readAt]));
  return times.length ? Math.min(...times) : null;
});
</script>

<template>
  <span class="inventory-hits" data-inventory="hits">
    <span v-for="(hit, index) in shown" :key="index" class="hit" :data-inventory-hit="hit.kind">
      <span class="kind">{{ t(`inventory.kind.${hit.kind}`) }}</span>{{ " " }}<strong>{{ hit.text }}</strong><span v-if="hit.detail" class="detail"> · {{ hit.detail }}</span>
    </span>
    <span v-if="hits.length > limit" class="kind" data-inventory="more">{{ t("inventory.more", { count: hits.length - limit }, hits.length - limit) }}</span>
    <span v-if="readAt !== null" class="kind" data-inventory="time">{{ t("inventory.asOf", { time: format.dateTime(readAt) }) }}</span>
  </span>
</template>

<style scoped>
@layer components {
  .inventory-hits {
    display: flex;
    flex-direction: column;
    gap: 2px;
    min-width: 0;
    font-size: 13px;
  }

  .hit {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  strong {
    font-weight: 600;
  }

  .kind,
  .detail {
    color: var(--muted);
  }
}
</style>
