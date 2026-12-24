<!--
  Экран «Файлы» одного сервера: папка с порядком и поиском по всей папке,
  выбор записей и действия над ними. Папка читается при показе экрана, при
  переходе и после каждого действия; расписания у экрана нет. Когда папку
  прочитать нельзя, названа причина, а путь остаётся на месте.
-->
<script setup lang="ts">
import { computed, onBeforeUnmount, onMounted, ref } from "vue";
import { useI18n } from "vue-i18n";
import type { FolderEntry, ServerProfile } from "@/shared/api/models";
import { useFormatters } from "@/shared/i18n/format";
import { parentOf } from "@/shared/lib/remote-path";
import type { SectionId } from "@/shared/sections";
import AppButton from "@/shared/ui/AppButton.vue";
import ScreenHeader from "@/shared/ui/ScreenHeader.vue";
import AccessDialog from "./AccessDialog.vue";
import { deleteEntries } from "./actions";
import FilesToolbar from "./FilesToolbar.vue";
import FileTable from "./FileTable.vue";
import FolderProblem from "./FolderProblem.vue";
import NameDialog, { type NameTask } from "./NameDialog.vue";
import SelectionBar from "./SelectionBar.vue";
import { useFiles } from "./store";

/** Предел чтения папки в бэкенде: о нём говорит пометка «показана не вся папка». */
const folderReadLimit = 50_000;

const { server } = defineProps<{
  /** Сервер вкладки. Каркас создаёт экран заново для каждого сервера. */
  server: ServerProfile;
}>();
const emit = defineEmits<{
  /** Пользователь просит другой раздел этого сервера; его открывает каркас. */
  open: [section: SectionId];
}>();
const { t } = useI18n();
const format = useFormatters();
const store = useFiles();

const state = computed(() => store.stateOf(server.id));
const chosen = computed(() => state.value.entries.filter((entry) => state.value.selected.has(entry.path)));
/** Окно, открытое над экраном; `null`, если окна нет. */
const dialog = ref<{ kind: "name"; task: NameTask } | { kind: "access"; entries: readonly FolderEntry[] } | null>(null);

onMounted(() => { void store.enter(server.id); });
onBeforeUnmount(() => { store.leave(server.id); });

/** Открывает папку записи; путь идёт через ссылку, если это ссылка. */
function openEntry(entry: FolderEntry): void {
  void store.open(server.id, entry.path);
}

/** Что сказать о пустом списке. */
const emptyText = computed(() => {
  if (state.value.filter) return t("files.list.noMatches", { query: state.value.filter });
  return state.value.hiddenCount > 0 ? t("files.list.emptyHidden") : t("files.list.empty");
});
</script>

<template>
  <div class="files-screen" :data-files-server="server.id">
    <ScreenHeader :title="t('sections.files')">
      <template #actions>
        <AppButton icon="refresh" :disabled="state.reading" data-files="refresh" @click="store.read(server.id)">{{ t("files.refresh") }}</AppButton>
      </template>
    </ScreenHeader>

    <FilesToolbar
      :path="state.path"
      :show-hidden="state.showHidden"
      :filter="state.filter"
      @open="store.open(server.id, $event)"
      @hidden="store.setHidden(server.id, $event)"
      @search="store.search(server.id, $event)"
      @create="dialog = { kind: 'name', task: { kind: $event, folder: state.path } }"
    />

    <div v-if="state.notice" :class="['notice', { failed: state.notice.failed }]" :role="state.notice.failed ? 'alert' : 'status'" data-files="notice">
      <div class="lines">
        <p v-for="line in state.notice.text" :key="line">{{ line }}</p>
      </div>
      <AppButton variant="quiet" icon="close" :label="t('app.dismiss')" data-files="dismiss-notice" @click="store.setNotice(server.id, null)" />
    </div>

    <SelectionBar
      v-if="chosen.length"
      :entries="chosen"
      @rename="dialog = { kind: 'name', task: { kind: 'rename', entry: $event } }"
      @access="dialog = { kind: 'access', entries: chosen }"
      @delete="deleteEntries(server.id, chosen)"
      @clear="store.selectAll(server.id, false)"
    />

    <FolderProblem
      v-if="state.error"
      :error="state.error"
      :user="server.username"
      :at-root="state.path === '/'"
      @retry="store.read(server.id)"
      @up="store.open(server.id, parentOf(state.path))"
      @terminal="emit('open', 'terminal')"
    />
    <p v-else-if="!state.loaded" class="status" role="status" data-files="reading">{{ t("files.list.reading") }}</p>
    <template v-else>
      <p v-if="state.truncated" class="warning" role="status" data-files="truncated">{{ t("files.list.truncated", { count: format.number(folderReadLimit) }) }}</p>
      <p v-if="!state.entries.length" class="status" role="status" data-files="empty">{{ emptyText }}</p>
      <FileTable
        v-else
        :entries="state.entries"
        :selected="state.selected"
        :sort="state.sort"
        :descending="state.descending"
        :has-more="state.hasMore"
        :reading="state.reading"
        @open="openEntry"
        @toggle="store.toggle(server.id, $event)"
        @select-all="store.selectAll(server.id, $event)"
        @sort="store.sortBy(server.id, $event)"
        @more="store.more(server.id)"
      />
      <p class="foot" data-files="foot">
        <span v-if="state.entries.length < state.total">{{ t("files.list.shown", { shown: format.number(state.entries.length), total: format.number(state.total) }) }}</span>
        <span v-else>{{ t("files.list.total", { count: format.number(state.total) }, state.total) }}</span>
        <span v-if="!state.showHidden && state.hiddenCount > 0" data-files="hidden-count">{{ t("files.list.hidden", { count: format.number(state.hiddenCount) }) }}</span>
      </p>
    </template>

    <NameDialog v-if="dialog?.kind === 'name'" :server-id="server.id" :task="dialog.task" @close="dialog = null" />
    <AccessDialog v-if="dialog?.kind === 'access'" :server-id="server.id" :entries="dialog.entries" @close="dialog = null" />
  </div>
</template>

<style scoped>
@layer components {
  .files-screen {
    display: flex;
    flex-direction: column;
    gap: 12px;
    height: 100%;
    min-height: 0;
    padding: 20px;
  }

  .notice {
    display: flex;
    align-items: flex-start;
    gap: 12px;
    padding: 10px 12px;
    border: 1px solid var(--info);
    border-radius: 8px;
    background: var(--info-soft);
    overflow-wrap: anywhere;

    &.failed {
      border-color: var(--err);
      background: var(--err-soft);
    }
  }

  .lines {
    display: flex;
    flex: 1;
    flex-direction: column;
    gap: 4px;
    min-width: 0;
  }

  .status,
  .foot {
    color: var(--muted);
  }

  .foot {
    display: flex;
    flex-wrap: wrap;
    gap: 4px 16px;
    font-size: 13px;
  }

  .warning {
    padding: 8px 12px;
    border-radius: 6px;
    background: var(--warn-soft);
    color: var(--warn);
  }
}
</style>
