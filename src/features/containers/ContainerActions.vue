<!--
  Действия над выбранным контейнером. Показаны только применимые. Строка всегда
  в одну линию и одной высоты: когда места мало, подписи уходят в подсказки.
  Иначе, появившись, она сдвинула бы таблицу под вторым щелчком двойного.
-->
<script setup lang="ts">
import { computed } from "vue";
import { useI18n } from "vue-i18n";
import type { Container, ContainerAction } from "@/shared/api/models";
import AppButton from "@/shared/ui/AppButton.vue";
import type { IconName } from "@/shared/ui/icon-paths";
import { actionsFor } from "./containers";

const { container } = defineProps<{
  container: Container;
  /** Действие с этим контейнером ещё не кончилось. */
  acting: boolean;
}>();
const emit = defineEmits<{ run: [action: ContainerAction]; terminal: []; logs: []; details: []; clear: [] }>();
const { t } = useI18n();
const actions = computed(() => actionsFor(container));

/** Действия, подписи которых уходят последними: по значку их не хочется угадывать. */
const named: ReadonlySet<ContainerAction> = new Set(["start", "stop", "unpause", "remove"]);
const icons: Record<ContainerAction, IconName> = { start: "play", stop: "stop", restart: "restart", pause: "pause", unpause: "play", remove: "trash" };
</script>

<template>
  <div class="actions" role="toolbar" :aria-label="t('containers.actions.selected', { name: container.name })" data-containers="actions">
    <span class="selected" :title="container.name" data-containers="selected">{{ container.name }}</span>
    <AppButton v-for="action in actions" :key="action" :icon="icons[action]" :disabled="acting" :title="t(`containers.actions.${action}`)" :aria-label="t(`containers.actions.${action}`)" :data-containers-action="action" @click="emit('run', action)">
      <span :class="['label', { minor: !named.has(action) }]">{{ t(`containers.actions.${action}`) }}</span>
    </AppButton>
    <AppButton v-if="container.state === 'running'" icon="terminalSmall" :title="t('containers.actions.terminal')" :aria-label="t('containers.actions.terminal')" data-containers="open-terminal" @click="emit('terminal')">
      <span class="label minor">{{ t("containers.actions.terminal") }}</span>
    </AppButton>
    <AppButton icon="logs" :title="t('containers.actions.logs')" :aria-label="t('containers.actions.logs')" data-containers="open-logs" @click="emit('logs')">
      <span class="label minor">{{ t("containers.actions.logs") }}</span>
    </AppButton>
    <AppButton icon="info" :title="t('containers.actions.details')" :aria-label="t('containers.actions.details')" data-containers="open-details" @click="emit('details')">
      <span class="label minor">{{ t("containers.actions.details") }}</span>
    </AppButton>
    <AppButton variant="quiet" icon="close" :label="t('containers.actions.clear')" data-containers="clear" @click="emit('clear')" />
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

  /* Пороги — ширина, на которой рядом с русскими подписями самого длинного набора остаётся место имени. */
  @container containers-under (width < 1250px) {
    .minor {
      display: none;
    }
  }

  @container containers-under (width < 640px) {
    .label {
      display: none;
    }
  }
}
</style>
