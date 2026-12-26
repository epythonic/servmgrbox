<!-- Чего измерение не узнало и почему и сходится ли найденное с занятым. -->
<script setup lang="ts">
import { computed } from "vue";
import { useI18n } from "vue-i18n";
import type { DiskMeasurement } from "@/shared/api/models";
import { useFormatters } from "@/shared/i18n/format";
import { accountOf } from "./disk";

const { result } = defineProps<{ result: DiskMeasurement }>();
const { t } = useI18n();
const format = useFormatters();

/** Почему результат неполон, словами. */
const gaps = computed(() => [
  ...(result.cut ? [t("disk.result.cut")] : []),
  ...(result.unread ? [t("disk.result.unread", { count: format.number(result.unread) }, result.unread)] : []),
  ...(result.capped ? [t("disk.result.capped")] : []),
]);
const account = computed(() => accountOf(result));
/** Занято, найдено и удерживается одной строкой. */
const sums = computed(() => {
  if (!account.value) return "";
  const { usedBytes, foundBytes, heldBytes } = account.value;
  return [
    t("disk.account.used", { size: format.bytes(usedBytes) }),
    t("disk.account.found", { size: format.bytes(foundBytes) }),
    ...(heldBytes ? [t("disk.account.held", { size: format.bytes(heldBytes) })] : []),
  ].join(", ");
});
</script>

<template>
  <div v-if="result.gap" class="note" role="status" data-disk="rights">
    <p>{{ t(`disk.result.gap.${result.gap.reason}`) }}</p>
    <p v-if="result.gap.detail" class="muted detail">{{ t("operations.serverMessage") }}: {{ result.gap.detail }}</p>
  </div>
  <p v-for="gap in gaps" :key="gap" class="note warning" data-disk="gap">{{ gap }}</p>
  <div v-if="account" class="account" data-disk="account">
    <p>{{ sums }}.</p>
    <template v-if="account.gapBytes > 0">
      <p data-disk="unexplained">{{ t("disk.account.unexplained", { size: format.bytes(account.gapBytes) }) }}</p>
      <ul>
        <li v-for="reason in account.reasons" :key="reason">{{ t(`disk.account.reasons.${reason}`) }}</li>
      </ul>
    </template>
    <p v-else-if="account.gapBytes < 0" data-disk="found-more">{{ t("disk.account.more", { size: format.bytes(-account.gapBytes) }) }}</p>
  </div>
</template>

<style scoped>
@layer components {
  .note {
    display: flex;
    flex-direction: column;
    gap: 4px;
    padding: 8px 12px;
    border-radius: 6px;
    background: var(--info-soft);
    overflow-wrap: anywhere;

    &.warning {
      background: var(--warn-soft);
      color: var(--warn);
    }
  }

  .account {
    display: flex;
    flex-direction: column;
    gap: 4px;

    ul {
      padding-inline-start: 20px;
      color: var(--muted);
      list-style: disc;
    }
  }

  .muted {
    color: var(--muted);
  }

  .detail {
    white-space: pre-wrap;
  }
}
</style>
