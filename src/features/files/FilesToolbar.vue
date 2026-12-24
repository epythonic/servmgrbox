<!--
  Верхняя строка экрана «Файлы»: подъём на уровень, путь по частям, показ
  скрытых, поиск по всей папке и кнопки «Создать» и «Загрузить». Сама ничего
  не читает и не меняет: только сообщает экрану, о чём попросил пользователь.
-->
<script setup lang="ts">
import { computed, onBeforeUnmount, ref, watch } from "vue";
import { useI18n } from "vue-i18n";
import { parentOf, partsOf } from "@/shared/lib/remote-path";
import AppButton from "@/shared/ui/AppButton.vue";
import AppIcon from "@/shared/ui/AppIcon.vue";
import PopupMenu, { type MenuItem } from "@/shared/ui/PopupMenu.vue";

/** Сколько ждать после набора, прежде чем искать: поиск читает папку на сервере. */
const searchDelayMs = 250;

const { path, showHidden, filter } = defineProps<{
  /** Открытая папка. */
  path: string;
  showHidden: boolean;
  /** Поиск, по которому построен показанный список. */
  filter: string;
}>();
const emit = defineEmits<{
  open: [path: string];
  hidden: [show: boolean];
  search: [filter: string];
  create: [kind: "folder" | "file"];
  upload: [kind: "files" | "folder"];
}>();
const { t } = useI18n();

const parts = computed(() => partsOf(path));
const createItems = computed<MenuItem<"folder" | "file">[]>(() => [
  { id: "folder", label: t("files.toolbar.createFolder"), icon: "folder" },
  { id: "file", label: t("files.toolbar.createFile"), icon: "file" },
]);
const uploadItems = computed<MenuItem<"files" | "folder">[]>(() => [
  { id: "files", label: t("files.toolbar.uploadFiles"), icon: "file" },
  { id: "folder", label: t("files.toolbar.uploadFolder"), icon: "folder" },
]);

/** Набранное в поле поиска; до списка доходит с задержкой. */
const typed = ref(filter);
let timer: ReturnType<typeof setTimeout> | undefined;

// Экран сбросил поиск (открыта другая папка): поле следует за ним.
watch(() => filter, (value) => {
  clearTimeout(timer);
  typed.value = value;
});

/** Откладывает поиск, пока пользователь набирает. */
function onInput(): void {
  clearTimeout(timer);
  timer = setTimeout(() => { emit("search", typed.value); }, searchDelayMs);
}

/** Ищет сразу: пользователь нажал Enter. */
function searchNow(): void {
  clearTimeout(timer);
  emit("search", typed.value);
}

onBeforeUnmount(() => { clearTimeout(timer); });
</script>

<template>
  <div class="toolbar">
    <AppButton icon="back" :label="t('files.toolbar.up')" :disabled="path === '/'" data-files="up" @click="emit('open', parentOf(path))" />
    <nav class="path" :aria-label="t('files.toolbar.path')" data-files="path">
      <template v-for="(part, index) in parts" :key="part.path">
        <span v-if="index > 1" class="separator" aria-hidden="true">/</span>
        <button type="button" :class="['part', { last: index === parts.length - 1 }]" :aria-current="index === parts.length - 1 ? 'location' : undefined" :data-files-part="part.path" @click="emit('open', part.path)">{{ part.name }}</button>
      </template>
    </nav>
    <label class="search">
      <AppIcon name="search" :size="16" />
      <input v-model="typed" type="search" :placeholder="t('files.toolbar.search')" :aria-label="t('files.toolbar.search')" data-files="search" @input="onInput" @keydown.enter="searchNow" />
    </label>
    <AppButton :pressed="showHidden" data-files="hidden" @click="emit('hidden', !showHidden)">{{ t("files.toolbar.hidden") }}</AppButton>
    <PopupMenu :items="createItems" :label="t('files.toolbar.create')" button-class="menu-trigger" data-files="create" @select="emit('create', $event)">
      <template #button><AppIcon name="plus" :size="16" /><span>{{ t("files.toolbar.create") }}</span></template>
    </PopupMenu>
    <PopupMenu :items="uploadItems" :label="t('files.toolbar.upload')" button-class="menu-trigger main" data-files="upload" @select="emit('upload', $event)">
      <template #button><AppIcon name="upload" :size="16" /><span>{{ t("files.toolbar.upload") }}</span></template>
    </PopupMenu>
  </div>
</template>

<style scoped>
@layer components {
  .toolbar {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 8px;
  }

  .path {
    display: flex;
    flex: 1 1 200px;
    flex-wrap: wrap;
    align-items: center;
    min-width: 0;
    font-family: var(--mono);
  }

  .part {
    min-height: 30px;
    padding: 0 6px;
    border-radius: 6px;
    color: var(--muted);
    overflow-wrap: anywhere;
    white-space: pre-wrap;

    &:hover {
      background: var(--hover);
    }

    &.last {
      color: var(--text);
      font-weight: 600;
    }
  }

  .separator {
    color: var(--muted);
  }

  .search {
    display: flex;
    flex: 0 1 260px;
    align-items: center;
    gap: 8px;
    min-height: 30px;
    padding: 0 10px;
    border: 1px solid var(--line);
    border-radius: 6px;
    background: var(--panel);
    color: var(--muted);

    &:focus-within {
      outline: 2px solid var(--acc);
      outline-offset: -2px;
    }

    & input {
      flex: 1;
      min-width: 0;
      border: 0;
      outline: 0;
      background: none;
      color: var(--text);
    }
  }

  .toolbar :deep(.menu-trigger) {
    display: inline-flex;
    align-items: center;
    gap: 8px;
    min-height: 30px;
    padding: 0 12px;
    border: 1px solid var(--line);
    border-radius: 6px;
    white-space: nowrap;

    &:hover {
      background: var(--hover);
    }

    &.main {
      border-color: var(--acc);
      background: var(--acc);
      color: var(--accfg);
      font-weight: 600;

      &:hover {
        background: color-mix(in srgb, var(--acc) 88%, var(--text));
      }

      &:focus-visible {
        outline-color: var(--text);
      }
    }
  }
}
</style>
