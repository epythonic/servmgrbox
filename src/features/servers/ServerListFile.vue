<!-- Список в файле: меню рядом с «Добавить сервер», а в пустом списке одна кнопка загрузки. Окна открывает само. -->
<script setup lang="ts">
import { computed, ref } from "vue";
import { useI18n } from "vue-i18n";
import AppButton from "@/shared/ui/AppButton.vue";
import AppIcon from "@/shared/ui/AppIcon.vue";
import type { MenuItem } from "@/shared/ui/MenuList.vue";
import PopupMenu from "@/shared/ui/PopupMenu.vue";
import ServerListExport from "./ServerListExport.vue";
import ServerListImport from "./ServerListImport.vue";

const { empty } = defineProps<{ empty: boolean }>();
const { t } = useI18n();
const opened = ref<"export" | "import" | null>(null);
const items = computed<MenuItem<"export" | "import">[]>(() => [
  { id: "export", label: t("servers.file.export"), icon: "download" },
  { id: "import", label: t("servers.file.import"), icon: "upload" },
]);
</script>

<template>
  <AppButton v-if="empty" icon="upload" data-list-file="open-import" @click="opened = 'import'">{{ t("servers.file.importEmpty") }}</AppButton>
  <PopupMenu v-else :items="items" :label="t('servers.file.menu')" button-class="list-file-button" data-list-file="menu" @select="opened = $event">
    <template #button><AppIcon name="more" :size="16" /></template>
  </PopupMenu>
  <ServerListExport v-if="opened === 'export'" @close="opened = null" />
  <ServerListImport v-if="opened === 'import'" @close="opened = null" />
</template>

<style scoped>
@layer components {
  .popup-menu :deep(.list-file-button) {
    display: inline-flex;
    align-items: center;
    justify-content: center;
    width: 30px;
    height: 30px;
    border: 1px solid var(--line);
    border-radius: 6px;

    &:hover,
    &[aria-expanded="true"] {
      background: var(--hover);
    }
  }
}
</style>
