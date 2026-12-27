<!--
  Исправления, которые ждут установки, и можно ли верить ответу «их нет».
  Предупреждения стоят рядом с ответом: по старым спискам и по источнику, который
  больше не меняется, ноль ничего не значит.
-->
<script setup lang="ts">
import { computed, ref } from "vue";
import { useI18n } from "vue-i18n";
import type { SecurityState } from "@/shared/api/models";
import { useFormatters } from "@/shared/i18n/format";
import AppButton from "@/shared/ui/AppButton.vue";
import PanelBox from "@/shared/ui/PanelBox.vue";
import { areListsOld, isSourceSilent, verdictOf } from "@/shared/lib/security-updates";
import { canInstall, pageSize } from "./security";

const { state } = defineProps<{ state: SecurityState }>();
const emit = defineEmits<{ install: []; packages: [] }>();
const { t } = useI18n();
const format = useFormatters();

const verdict = computed(() => verdictOf(state));
const updates = computed(() => state.updates);
const fixes = computed(() => updates.value?.fixes ?? []);
/** Сколько строк показано. */
const shown = ref(pageSize);

const headline = computed(() => t(`security.verdict.${verdict.value}`, { count: format.number(fixes.value.length), manager: state.managerName }, fixes.value.length));
/** Спокойным бывает только ответ «их нет», которому можно верить. */
const calm = computed(() => verdict.value === "none" && !areListsOld(state) && !isSourceSilent(state));
/** Что сказать об остальных обновлениях; `null` — сказать нечего. */
const others = computed(() => {
  const found = updates.value;
  if (!found || found.answer === "unread" || found.answer === "noLists") return null;
  const count = t("security.others.count", { count: format.number(found.others) }, found.others);
  if (found.answer === "untold") return found.others ? count : t("security.others.none");
  // Без источника исправлений неизвестно, есть ли они среди этих обновлений.
  if (found.answer === "noSource") return found.others ? count : null;
  return found.others ? t("security.others.rest", { upgrades: count }) : null;
});
/** О чём предупредить, даже если исправлений ноль. */
const warnings = computed(() => {
  const found = updates.value;
  if (!found) return [];
  return [
    ...(areListsOld(state) && found.listsUpdatedAt !== null ? [{ kind: "lists", text: t("security.warning.oldLists", { time: format.dateTime(found.listsUpdatedAt * 1000) }) }] : []),
    ...(isSourceSilent(state) && found.sourceChangedAt !== null ? [{ kind: "source", text: t("security.warning.silentSource", { time: format.dateTime(found.sourceChangedAt * 1000) }) }] : []),
  ];
});
</script>

<template>
  <PanelBox :title="t('security.fixes.title')" data-security="fixes">
    <template #actions>
      <div class="buttons">
        <AppButton data-security="to-packages" @click="emit('packages')">{{ t(verdict === "noLists" ? "security.fixes.loadLists" : "security.fixes.open") }}</AppButton>
        <AppButton v-if="canInstall(state)" variant="primary" data-security="install" @click="emit('install')">{{ t("security.fixes.install") }}</AppButton>
      </div>
    </template>
    <p :class="['headline', { calm }]" role="status" :data-security-verdict="verdict">{{ headline }}</p>
    <p v-for="warning in warnings" :key="warning.kind" class="warn" role="status" :data-security-warning="warning.kind">{{ warning.text }}</p>
    <ul v-if="fixes.length">
      <li v-for="fix in fixes.slice(0, shown)" :key="fix.name" :data-security-fix="fix.name">
        <span class="name">{{ fix.name }}</span>
        <span class="muted">{{ fix.from }} → {{ fix.to }}</span>
        <span v-if="fix.held" class="held">{{ t("security.fixes.held") }}</span>
      </li>
    </ul>
    <AppButton v-if="fixes.length > shown" class="more" data-security="more-fixes" @click="shown += pageSize">{{ t("security.fixes.more", { count: format.number(fixes.length - shown) }) }}</AppButton>
    <p v-if="others" class="muted" data-security="others">{{ others }}</p>
    <p v-if="updates?.listsUpdatedAt" class="muted" data-security="lists">{{ t("security.fixes.lists", { time: format.dateTime(updates.listsUpdatedAt * 1000) }) }}</p>
    <p v-if="updates?.detail" class="detail" data-security="detail">{{ t("operations.serverMessage") }}: {{ updates.detail }}</p>
  </PanelBox>
</template>

<style scoped>
@layer components {
  .buttons {
    display: flex;
    flex-wrap: wrap;
    gap: 8px;
  }

  .headline {
    color: var(--warn);
    font-weight: 600;
    overflow-wrap: anywhere;

    &.calm {
      color: var(--acc);
    }
  }

  .warn {
    padding: 8px 12px;
    border-radius: 6px;
    background: var(--warn-soft);
    color: var(--warn);
    overflow-wrap: anywhere;
  }

  ul {
    margin: 0;
    padding: 0;
    list-style: none;
  }

  li {
    display: flex;
    flex-wrap: wrap;
    gap: 0 10px;
    padding: 4px 0;
    border-bottom: 1px solid var(--line);
    overflow-wrap: anywhere;
  }

  .name {
    font-weight: 600;
  }

  .muted {
    color: var(--muted);
  }

  .held {
    color: var(--warn);
    font-size: 12px;
  }

  .more {
    align-self: flex-start;
  }

  .detail {
    max-height: 84px;
    overflow: auto;
    color: var(--warn);
    overflow-wrap: anywhere;
    white-space: pre-wrap;
  }
}
</style>
