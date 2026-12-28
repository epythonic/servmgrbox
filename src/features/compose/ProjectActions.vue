<!-- Действия с проектом. Показаны только применимые; когда места мало, кнопки переносятся на новую строку. -->
<script setup lang="ts">
import { useI18n } from "vue-i18n";
import type { ComposeAction } from "@/shared/api/models";
import AppButton from "@/shared/ui/AppButton.vue";
import type { IconName } from "@/shared/ui/icon-paths";

/** Действие со всем проектом: число копий задаётся службе. */
type ProjectAction = Exclude<ComposeAction, "scale">;

const { started } = defineProps<{
  name: string;
  actions: readonly ComposeAction[];
  /** У проекта есть контейнеры. */
  started: boolean;
  /** Действие с этим проектом ещё не кончилось. */
  acting: boolean;
  /** На сервере есть программа, которая прочитает журнал проекта. */
  canLog: boolean;
}>();
const emit = defineEmits<{ run: [action: ProjectAction]; logs: []; containers: [] }>();
const { t } = useI18n();

const icons: Record<ProjectAction, IconName> = { up: "check", start: "play", stop: "stop", restart: "restart", pull: "download", rebuild: "wrench", down: "trash" };

/** Подпись: для проекта, который ещё не запускали, применить файлы и значит запустить. */
function labelOf(action: ProjectAction): string {
  return t(action === "up" && !started ? "compose.actions.upNew" : `compose.actions.${action}`);
}

/** Отличает действие с проектом от смены числа копий. */
function isOwn(action: ComposeAction): action is ProjectAction {
  return action !== "scale";
}
</script>

<template>
  <div class="actions" role="toolbar" :aria-label="t('compose.actions.project', { name })" data-compose="actions">
    <AppButton v-for="action in actions.filter(isOwn)" :key="action" :variant="action === 'up' ? 'primary' : 'plain'" :icon="action === 'up' && !started ? 'play' : icons[action]" :disabled="acting" :data-compose-action="action" @click="emit('run', action)">{{ labelOf(action) }}</AppButton>
    <AppButton v-if="started && canLog" icon="logs" data-compose="open-logs" @click="emit('logs')">{{ t("compose.actions.logs") }}</AppButton>
    <AppButton v-if="started" icon="container" data-compose="open-containers" @click="emit('containers')">{{ t("compose.actions.containers") }}</AppButton>
  </div>
</template>

<style scoped>
@layer components {
  .actions {
    display: flex;
    flex-wrap: wrap;
    gap: 8px;
  }
}
</style>
