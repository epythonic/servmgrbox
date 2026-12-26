<!--
  Экран «Сохранённые команды» одного сервера: список, полный текст выбранной
  команды и её последний запуск. Сам ничего не запускает и по расписанию не
  перечитывает: команды лежат на этом компьютере, а вывод приходит событиями.
-->
<script setup lang="ts">
import { computed, onBeforeUnmount, onMounted, shallowRef } from "vue";
import { useI18n } from "vue-i18n";
import type { SavedCommand, ServerProfile } from "@/shared/api/models";
import { useFormatters } from "@/shared/i18n/format";
import type { SectionId, SectionTarget } from "@/shared/sections";
import AppButton from "@/shared/ui/AppButton.vue";
import FailureReason from "@/shared/ui/FailureReason.vue";
import ScreenHeader from "@/shared/ui/ScreenHeader.vue";
import SearchField from "@/shared/ui/SearchField.vue";
import { prepareTerminal, remove, start, stop } from "./actions";
import CommandDetails from "./CommandDetails.vue";
import CommandDialog from "./CommandDialog.vue";
import { draftOf, newDraft, visibleCommands, type CommandDraft } from "./commands";
import CommandTable from "./CommandTable.vue";
import { useCommands } from "./store";

const { server } = defineProps<{
  /** Сервер вкладки. Каркас создаёт экран заново для каждого сервера. */
  server: ServerProfile;
}>();
const emit = defineEmits<{ open: [section: SectionId, target: SectionTarget] }>();
const { t } = useI18n();
const format = useFormatters();
const store = useCommands();

/** Поля открытой формы; `null`, если форма закрыта. */
const form = shallowRef<CommandDraft | null>(null);
const state = computed(() => store.stateOf(server.id));
const list = computed(() => state.value.list);
const shown = computed(() => visibleCommands(list.value ?? [], state.value.query));
const chosen = computed(() => list.value?.find(({ id }) => id === state.value.selected) ?? null);
const run = computed(() => (chosen.value ? state.value.runs.get(chosen.value.id) ?? null : null));
const query = computed({ get: () => state.value.query, set: (value) => { store.show(server.id, { query: value }); } });

/** Экран ещё на странице: пользователь мог уйти, пока готовился терминал. */
let onPage = true;
onMounted(() => store.load(server.id));
onBeforeUnmount(() => { onPage = false; });

/** Открывает форму сохранённой команды. */
function edit(command: SavedCommand): void {
  form.value = draftOf(command);
}

/** Открывает команду в терминале этого сервера. */
async function toTerminal(command: SavedCommand): Promise<void> {
  const target = await prepareTerminal(server.id, server.name, command);
  if (target && onPage) emit("open", "terminal", target);
}
</script>

<template>
  <div class="commands" :data-commands-server="server.id">
    <ScreenHeader :title="t('sections.commands')" :subtitle="t('commands.subtitle')">
      <template v-if="list" #actions>
        <AppButton variant="primary" icon="plus" data-commands="add" @click="form = newDraft">{{ t("commands.add") }}</AppButton>
      </template>
    </ScreenHeader>

    <FailureReason v-if="state.error !== null" :error="state.error" :title="t('commands.failed')" data-commands="failed">
      <AppButton icon="refresh" data-commands="retry" @click="store.load(server.id)">{{ t("list.retry") }}</AppButton>
    </FailureReason>
    <div v-if="state.notice" class="notice" role="alert" data-commands="notice">
      <div class="lines"><p v-for="line in state.notice.text" :key="line">{{ line }}</p></div>
      <AppButton variant="quiet" icon="close" :label="t('app.dismiss')" data-commands="dismiss-notice" @click="store.show(server.id, { notice: null })" />
    </div>

    <template v-if="list">
      <p v-if="!list.length" class="muted" data-commands="none">{{ t("commands.none") }}</p>
      <template v-else>
        <SearchField v-model="query" class="search" :label="t('commands.search')" data-commands="search" />
        <p v-if="!shown.length" class="muted" role="status" data-commands="empty">{{ t("commands.noMatches", { query: query.trim() }) }}</p>
        <CommandTable v-else class="table" :commands="shown" :runs="state.runs" :selected="chosen?.id ?? null" @select="store.show(server.id, { selected: $event })" @edit="edit" />
        <CommandDetails v-if="chosen" :key="chosen.id" class="under" :command="chosen" :server-name="server.name" :run="run" @start="start(server.id, server.name, chosen)" @stop="stop(server.id, chosen, $event)" @terminal="toTerminal(chosen)" @edit="edit(chosen)" @remove="remove(server.id, chosen)" @clear="store.show(server.id, { selected: null })" />
        <p v-else-if="shown.length" class="muted" data-commands="foot">{{ t("commands.shown", { shown: format.number(shown.length), total: format.number(list.length) }) }}</p>
      </template>
      <CommandDialog v-if="form" :server="server" :draft="form" @close="form = null" />
    </template>
  </div>
</template>

<style scoped>
@layer components {
  .commands {
    display: flex;
    flex-direction: column;
    gap: 12px;
    height: 100%;
    min-height: 0;
    padding: 20px;
    overflow: auto;
  }

  .search {
    flex: none;
    align-self: flex-start;
  }

  .table {
    flex: 0 1 auto;
    min-height: 108px;
  }

  /* Вывод важнее списка: он забирает всё место, которое списку не нужно. */
  .under {
    flex: 1 0 auto;
  }

  .notice {
    display: flex;
    flex: none;
    align-items: flex-start;
    gap: 12px;
    padding: 10px 12px;
    border: 1px solid var(--err);
    border-radius: 8px;
    background: var(--err-soft);
    overflow-wrap: anywhere;
  }

  .lines {
    display: flex;
    flex: 1;
    flex-direction: column;
    gap: 6px;
    min-width: 0;
  }

  .muted {
    color: var(--muted);
  }
}
</style>
