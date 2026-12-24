<!-- Выбранная служба: действия, которые не трогают остальные, и то, как она описана в файлах. -->
<script setup lang="ts">
import { computed } from "vue";
import { useI18n } from "vue-i18n";
import { useFormatters } from "@/shared/i18n/format";
import { stateText } from "@/shared/lib/container-state";
import AppButton from "@/shared/ui/AppButton.vue";
import PanelBox from "@/shared/ui/PanelBox.vue";
import { runningCopy } from "./actions";
import { serviceActions, type ServiceAction, type ServiceRow } from "./projects";

const { service } = defineProps<{
  service: ServiceRow;
  /** Действие с этим проектом ещё не кончилось. */
  acting: boolean;
  /** Проект запущен, и его файлы читаются: число копий задать можно. */
  canScale: boolean;
}>();
const emit = defineEmits<{ run: [action: ServiceAction]; scale: []; logs: []; terminal: []; clear: [] }>();
const { t } = useI18n();
const format = useFormatters();
const icons = { start: "play", stop: "stop", restart: "restart" } as const satisfies Record<ServiceAction, string>;

/** Строки сведений; `null` — в файлах этого нет. */
const facts = computed(() => {
  const { definition } = service;
  if (!definition) return [];
  return [
    { key: "image", value: [definition.image, definition.built ? t("compose.service.built") : null].filter(Boolean).join(", ") || null },
    { key: "dependsOn", value: definition.dependsOn.join(", ") || null },
    { key: "environment", value: definition.environment.join(", ") || null },
    { key: "replicas", value: format.number(definition.replicas ?? 1) },
  ] as const;
});
</script>

<template>
  <PanelBox :title="t('compose.service.title', { name: service.name })" data-compose="service">
    <template #actions>
      <AppButton variant="quiet" icon="close" :label="t('compose.actions.clear')" data-compose="clear-service" @click="emit('clear')" />
    </template>
    <div class="actions" role="toolbar" :aria-label="t('compose.actions.service', { name: service.name })">
      <AppButton v-for="action in serviceActions(service)" :key="action" :icon="icons[action]" :disabled="acting" :data-compose-service-action="action" @click="emit('run', action)">{{ t(`compose.actions.${action}`) }}</AppButton>
      <AppButton v-if="canScale && service.definition" icon="layers" :disabled="acting" data-compose-service-action="scale" @click="emit('scale')">{{ t("compose.actions.scale") }}</AppButton>
      <AppButton v-if="runningCopy(service)" icon="terminalSmall" data-compose-service-action="terminal" @click="emit('terminal')">{{ t("compose.actions.terminal") }}</AppButton>
      <AppButton v-if="service.containers.length" icon="logs" data-compose-service-action="logs" @click="emit('logs')">{{ t("compose.actions.logs") }}</AppButton>
    </div>
    <dl>
      <div v-for="fact in facts" :key="fact.key" :data-compose-fact="fact.key">
        <dt>{{ t(`compose.service.${fact.key}`) }}</dt>
        <dd :class="{ muted: fact.value === null }">{{ fact.value ?? t("compose.service.none") }}</dd>
      </div>
      <div v-if="service.containers.length" data-compose-fact="containers">
        <dt>{{ t("compose.service.containers") }}</dt>
        <dd><p v-for="copy in service.containers" :key="copy.id">{{ copy.name }} — {{ stateText(copy) }}</p></dd>
      </div>
    </dl>
    <p v-if="!service.definition" class="muted">{{ t(service.change === "unlisted" ? "compose.change.unlisted" : "compose.service.noFiles") }}</p>
    <p v-else-if="service.definition.environment.length" class="muted note">{{ t("compose.service.environmentNote") }}</p>
  </PanelBox>
</template>

<style scoped>
@layer components {
  .actions {
    display: flex;
    flex-wrap: wrap;
    gap: 8px;
  }

  dl {
    display: grid;
    gap: 8px;
    margin: 0;

    & > div {
      display: grid;
      grid-template-columns: 150px 1fr;
      gap: 12px;
    }
  }

  dt,
  .muted {
    color: var(--muted);
  }

  dd {
    min-width: 0;
    margin: 0;
    overflow-wrap: anywhere;
  }

  .note {
    font-size: 13px;
  }
}
</style>
