<!--
  Экран «Файлы» одного сервера: папка с порядком и поиском по всей папке,
  выбор записей и действия над ними, загрузка кнопкой и перетаскиванием,
  редактор поверх списка. Папка читается при показе экрана, при переходе и
  после каждого действия; расписания у экрана нет. Когда папку прочитать
  нельзя, названа причина, а путь остаётся на месте.
-->
<script setup lang="ts">
import { computed, onBeforeUnmount, onMounted, ref } from "vue";
import { useI18n } from "vue-i18n";
import { onFilesDropped } from "@/shared/api/local-files";
import type { FolderEntry, ServerProfile } from "@/shared/api/models";
import { useFormatters } from "@/shared/i18n/format";
import { navigationHeld } from "@/shared/lib/navigation-lock";
import { parentOf } from "@/shared/lib/remote-path";
import type { SectionId } from "@/shared/sections";
import AppButton from "@/shared/ui/AppButton.vue";
import ScreenHeader from "@/shared/ui/ScreenHeader.vue";
import AccessDialog from "./AccessDialog.vue";
import { deleteEntries } from "./actions";
import { useEditor } from "./editor";
import FileEditor from "./FileEditor.vue";
import FilesToolbar from "./FilesToolbar.vue";
import FileTable from "./FileTable.vue";
import FolderProblem from "./FolderProblem.vue";
import NameDialog, { type NameTask } from "./NameDialog.vue";
import PathPromptDialog from "./PathPromptDialog.vue";
import SelectionBar from "./SelectionBar.vue";
import { useFiles } from "./store";
import { chooseAndUpload, downloadEntries, pathPrompt, uploadPaths } from "./transfers";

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
const editor = useEditor();

const state = computed(() => store.stateOf(server.id));
const chosen = computed(() => state.value.entries.filter((entry) => state.value.selected.has(entry.path)));
/** Окно, открытое над экраном; `null`, если окна нет. */
const dialog = ref<{ kind: "name"; id: number; task: NameTask } | { kind: "access"; id: number; entries: readonly FolderEntry[] } | null>(null);
/** Номер открытия окна: у каждого открытия свой компонент, поля прежнего в него не попадают. */
let dialogs = 0;

/** Открывает окно имени: создание или переименование. */
function askName(task: NameTask): void {
  dialog.value = { kind: "name", id: (dialogs += 1), task };
}

/** Открывает окно прав и владельца для выбранных записей. */
function askAccess(): void {
  dialog.value = { kind: "access", id: (dialogs += 1), entries: chosen.value };
}

const edited = computed(() => editor.stateOf(server.id));
const opening = computed(() => editor.openingOf(server.id));

/** Прекращает слушать перетаскивание; появляется, когда подписка состоялась. */
let stopDrops: (() => void) | undefined;
let mounted = false;

onMounted(() => {
  mounted = true;
  void store.enter(server.id);
  void onFilesDropped((paths) => {
    // Под открытым окном или редактором папка не видна: загрузка ушла бы вслепую.
    if (!navigationHeld.value && !store.stateOf(server.id).error) uploadPaths(server.id, store.stateOf(server.id).path, paths);
  }).then((stop) => {
    // Экран могли убрать раньше, чем подписка состоялась.
    if (mounted) stopDrops = stop;
    else stop();
  }).catch(() => undefined);
});
onBeforeUnmount(() => {
  mounted = false;
  stopDrops?.();
  store.leave(server.id);
});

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
    <!-- Пока открыт редактор или идёт действие окна (оно на это время скрыто), список недоступен: второе действие не начать. -->
    <div class="list" :inert="edited !== null || dialog !== null">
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
        @create="askName({ kind: $event, folder: state.path })"
        @upload="chooseAndUpload(server.id, state.path, $event)"
      />

      <p v-if="opening" class="status" role="status" data-files="opening">{{ t("files.editor.opening", { name: opening }) }}</p>

      <div v-if="state.notice" :class="['notice', { failed: state.notice.failed }]" :role="state.notice.failed ? 'alert' : 'status'" data-files="notice">
        <div class="lines">
          <p v-for="line in state.notice.text" :key="line">{{ line }}</p>
        </div>
        <AppButton variant="quiet" icon="close" :label="t('app.dismiss')" data-files="dismiss-notice" @click="store.setNotice(server.id, null)" />
      </div>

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
        <p v-if="state.unnamed" class="warning" role="status" data-files="unnamed">{{ t("files.list.unnamed", { count: format.number(state.unnamed) }, state.unnamed) }}</p>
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
          @edit="editor.open(server.id, $event.path)"
          @toggle="store.toggle(server.id, $event)"
          @select-all="store.selectAll(server.id, $event)"
          @sort="store.sortBy(server.id, $event)"
          @more="store.more(server.id)"
        />
        <!--
          Действия над выбранным занимают место подписи под таблицей и той же высоты:
          появившись, они не сдвигают строки, и второй щелчок двойного попадает в ту же запись.
        -->
        <div class="under">
          <SelectionBar
            v-if="chosen.length"
            :entries="chosen"
            @edit="editor.open(server.id, $event.path)"
            @download="downloadEntries(server.id, chosen)"
            @rename="askName({ kind: 'rename', entry: $event })"
            @access="askAccess"
            @delete="deleteEntries(server.id, chosen)"
            @clear="store.selectAll(server.id, false)"
          />
          <p v-else class="foot" data-files="foot">
            <span v-if="state.entries.length < state.total">{{ t("files.list.shown", { shown: format.number(state.entries.length), total: format.number(state.total) }) }}</span>
            <span v-else>{{ t("files.list.total", { count: format.number(state.total) }, state.total) }}</span>
            <span v-if="!state.showHidden && state.hiddenCount > 0" data-files="hidden-count">{{ t("files.list.hidden", { count: format.number(state.hiddenCount) }) }}</span>
            <span>{{ t("files.list.dropHint", { path: state.path }) }}</span>
          </p>
        </div>
      </template>
    </div>

    <FileEditor v-if="edited" :server-id="server.id" :state="edited" />

    <NameDialog v-if="dialog?.kind === 'name'" :key="dialog.id" :server-id="server.id" :task="dialog.task" @close="dialog = null" />
    <AccessDialog v-if="dialog?.kind === 'access'" :key="dialog.id" :server-id="server.id" :entries="dialog.entries" @close="dialog = null" />
    <PathPromptDialog v-if="pathPrompt?.serverId === server.id" :prompt="pathPrompt" />
  </div>
</template>

<style scoped>
@layer components {
  .files-screen {
    position: relative;
    height: 100%;
    min-height: 0;
  }

  .list {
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

  .under {
    display: flex;
    flex: none;
    align-items: center;
    min-height: 48px;
    container: files-under / inline-size;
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
