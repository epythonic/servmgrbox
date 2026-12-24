<!--
  Действия над выбранной службой. Показаны только применимые. Строка всегда в
  одну линию и одной высоты: когда места мало, подписи кнопок уходят в
  подсказки. Иначе, появившись, она сдвинула бы таблицу, и второй щелчок
  двойного попал бы не в ту службу.
-->
<script setup lang="ts">
import { computed } from "vue";
import { useI18n } from "vue-i18n";
import type { ServiceAction, ServiceUnit } from "@/shared/api/models";
import AppButton from "@/shared/ui/AppButton.vue";
import type { IconName } from "@/shared/ui/icon-paths";
import { actionsFor } from "./units";

const { unit, canReload } = defineProps<{
  unit: ServiceUnit;
  /** Умеет ли служба перечитывать настройки; `null`, пока это не прочитано. */
  canReload: boolean | null;
  /** Действие с этой службой ещё не кончилось. */
  acting: boolean;
}>();
const emit = defineEmits<{ run: [action: ServiceAction]; details: []; clear: [] }>();
const { t } = useI18n();
const actions = computed(() => actionsFor(unit, canReload));

/** Действия, подписи которых уходят последними: по значку их не хочется угадывать. */
const named: ReadonlySet<ServiceAction> = new Set(["start", "stop", "restart"]);
const icons: Record<ServiceAction, IconName> = { start: "play", stop: "stop", restart: "restart", reload: "settings", enable: "check", disable: "minus" };
</script>

<template>
  <div class="actions" role="toolbar" :aria-label="t('services.actions.selected', { name: unit.name })" data-services="actions">
    <span class="selected" :title="unit.name" data-services="selected">{{ unit.name }}</span>
    <AppButton v-for="action in actions" :key="action" :icon="icons[action]" :disabled="acting" :title="t(`services.actions.${action}`)" :aria-label="t(`services.actions.${action}`)" :data-services-action="action" @click="emit('run', action)">
      <span :class="['label', { minor: !named.has(action) }]">{{ t(`services.actions.${action}`) }}</span>
    </AppButton>
    <AppButton icon="info" :title="t('services.actions.details')" :aria-label="t('services.actions.details')" data-services="open-details" @click="emit('details')">
      <span class="label minor">{{ t("services.actions.details") }}</span>
    </AppButton>
    <AppButton variant="quiet" icon="close" :label="t('services.actions.clear')" data-services="clear" @click="emit('clear')" />
  </div>
</template>

<style scoped>
@layer components {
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

  /* Пороги — ширина, на которой рядом с русскими подписями самого длинного набора остаётся место имени службы. */
  @container services-under (width < 1300px) {
    .minor {
      display: none;
    }
  }

  @container services-under (width < 640px) {
    .label {
      display: none;
    }
  }
}
</style>
