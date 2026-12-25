<!-- Выбранная команда: полный текст, что с ней можно сделать и её последний запуск. -->
<script setup lang="ts">
import { computed } from "vue";
import { useI18n } from "vue-i18n";
import type { SavedCommand } from "@/shared/api/models";
import { operations } from "@/shared/api/operations";
import AppButton from "@/shared/ui/AppButton.vue";
import CommandRunView from "./CommandRunView.vue";
import type { Run } from "./store";

const { command, run } = defineProps<{
  command: SavedCommand;
  serverName: string;
  /** Последний запуск; `null`, если его не было. */
  run: Run | null;
}>();
const emit = defineEmits<{ start: []; stop: [waiting: boolean]; terminal: []; edit: []; remove: []; clear: [] }>();
const { t } = useI18n();

const active = computed(() => run?.finishedAt === null);
/** Операция идущего запуска: из неё видно, ждёт ли он очереди и останавливается ли. */
const operation = computed(() => (active.value ? operations.value.active.find(({ id }) => id === run?.id) ?? null : null));
const waiting = computed(() => operation.value?.state === "queued");
const stopping = computed(() => operation.value?.cancelling ?? false);
</script>

<template>
  <div class="selection" data-commands="selection">
    <div class="line" role="toolbar" :aria-label="t('commands.details.selected', { name: command.name })">
      <strong class="name" data-commands="selected">{{ command.name }}</strong>
      <AppButton v-if="active" icon="stop" :disabled="stopping" data-commands="stop" @click="emit('stop', waiting)">{{ t(stopping ? "commands.details.stopping" : waiting ? "commands.details.unqueue" : "commands.details.stop") }}</AppButton>
      <AppButton v-else variant="primary" icon="play" data-commands="run" @click="emit('start')">{{ t("commands.details.run", { server: serverName }) }}</AppButton>
      <AppButton icon="terminalSmall" :title="t('commands.details.terminalHint')" data-commands="terminal" @click="emit('terminal')">{{ t("commands.details.terminal") }}</AppButton>
      <AppButton icon="edit" data-commands="edit" @click="emit('edit')">{{ t("commands.details.edit") }}</AppButton>
      <AppButton icon="trash" data-commands="remove" @click="emit('remove')">{{ t("commands.details.remove") }}</AppButton>
      <AppButton variant="quiet" icon="close" :label="t('commands.details.clear')" data-commands="clear" @click="emit('clear')" />
    </div>
    <pre class="text" tabindex="0" :aria-label="t('commands.columns.text')" data-commands="full-text">{{ command.command }}</pre>
    <p class="muted" data-commands="marks">{{ [t(command.serverId === null ? "commands.scope.everywhere" : "commands.scope.here"), ...(command.asRoot ? [t("commands.details.asRoot")] : []), ...(command.ask ? [t("commands.details.asks")] : [])].join(" · ") }}</p>
    <CommandRunView v-if="run" :run="run" :command="command" :waiting="waiting" />
  </div>
</template>

<style scoped>
@layer components {
  .selection {
    display: flex;
    flex-direction: column;
    gap: 8px;
    min-width: 0;
    padding: 8px 12px 12px;
    border: 1px solid var(--line);
    border-radius: 8px;
    background: var(--sel);
    overflow-wrap: anywhere;
  }

  .line {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 8px;
    min-width: 0;
  }

  .name {
    flex: 1 1 120px;
    min-width: 0;
    font-weight: 600;
  }

  .text {
    max-height: 160px;
    margin: 0;
    overflow: auto;
    font-family: var(--mono);
    font-size: 13px;
    white-space: pre-wrap;
    user-select: text;
  }

  .muted {
    color: var(--muted);
  }
}
</style>
