<!--
  Главное о пакетах над списком: есть ли обновления, когда сервер в последний
  раз спрашивал репозитории и что о них сказал менеджер.
-->
<script setup lang="ts">
import { computed } from "vue";
import { useI18n } from "vue-i18n";
import type { PackageState } from "@/shared/api/models";
import { useFormatters } from "@/shared/i18n/format";
import AppButton from "@/shared/ui/AppButton.vue";
import { countUpgrades } from "./packages";

const { packages, occupied } = defineProps<{
  packages: PackageState;
  /** Идёт другая работа с пакетами: новую начинать нельзя. */
  occupied: boolean;
}>();
const emit = defineEmits<{ refreshLists: []; upgradeAll: [] }>();
const { t } = useI18n();
const format = useFormatters();

const upgrades = computed(() => countUpgrades(packages));
const headline = computed(() => {
  const { all, security } = upgrades.value;
  if (!packages.upgradesKnown) return t("packages.summary.unknown");
  if (!all) return t("packages.summary.none");
  const count = t("packages.summary.upgrades", { count: format.number(all) }, all);
  return security ? `${count}, ${t("packages.summary.security", { count: format.number(security) })}` : count;
});
const lists = computed(() => (packages.listsUpdatedAt === null ? t("packages.summary.noLists") : t("packages.summary.lists", { time: format.dateTime(packages.listsUpdatedAt * 1000) })));
</script>

<template>
  <section class="summary" data-packages="summary">
    <div class="words">
      <p :class="['headline', { warn: !packages.upgradesKnown || upgrades.security > 0 }]" role="status" data-packages="headline">
        <strong>{{ headline }}</strong> <span class="muted">{{ t(`packages.managers.${packages.manager}`) }}</span>
      </p>
      <p class="muted" data-packages="lists">{{ lists }}</p>
      <p v-if="packages.detail" class="detail" data-packages="remarks">{{ t(packages.upgradesKnown ? "packages.summary.remarks" : "packages.summary.unread") }}: {{ packages.detail }}</p>
    </div>
    <div class="actions">
      <AppButton :disabled="occupied" data-packages="refresh-lists" @click="emit('refreshLists')">{{ t("packages.summary.refresh") }}</AppButton>
      <AppButton v-if="upgrades.all" variant="primary" :disabled="occupied || packages.interrupted" data-packages="upgrade-all" @click="emit('upgradeAll')">{{ t("packages.summary.upgradeAll") }}</AppButton>
    </div>
  </section>
</template>

<style scoped>
@layer components {
  .summary {
    display: flex;
    flex: none;
    flex-wrap: wrap;
    align-items: center;
    gap: 8px 16px;
    padding: 10px 12px;
    border: 1px solid var(--line);
    border-radius: 8px;
    background: var(--panel);
  }

  .words {
    display: flex;
    flex: 1 1 260px;
    flex-direction: column;
    gap: 4px;
    min-width: 0;
    overflow-wrap: anywhere;
  }

  .headline {
    & strong {
      font-weight: 600;
    }

    &.warn strong {
      color: var(--warn);
    }
  }

  .muted {
    color: var(--muted);
  }

  /* Менеджер предупреждает о каждом источнике: длинный ответ прокручивается. */
  .detail {
    max-height: 84px;
    overflow: auto;
    color: var(--warn);
    white-space: pre-wrap;
  }

  .actions {
    display: flex;
    flex-wrap: wrap;
    gap: 8px;
  }
}
</style>
