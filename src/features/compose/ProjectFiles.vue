<!-- Файлы проекта по порядку слияния. Их папка открывается в разделе «Файлы». -->
<script setup lang="ts">
import { useI18n } from "vue-i18n";
import AppButton from "@/shared/ui/AppButton.vue";
import PanelBox from "@/shared/ui/PanelBox.vue";
import { parentOf, type ProjectRow } from "./projects";

defineProps<{ row: ProjectRow }>();
const emit = defineEmits<{ folder: [path: string] }>();
const { t } = useI18n();
</script>

<template>
  <PanelBox :title="t('compose.files.title')" data-compose="files">
    <ul v-if="row.files.length">
      <li v-for="path in row.files" :key="path">
        <code :data-compose-file="path">{{ path }}</code>
        <AppButton icon="folder" :aria-label="`${t('compose.actions.openFolder')}: ${path}`" data-compose="open-folder" @click="emit('folder', parentOf(path))">{{ t("compose.actions.openFolder") }}</AppButton>
      </li>
    </ul>
    <p v-else class="muted">{{ t("compose.files.none") }}</p>
    <p v-if="row.running?.mixedFiles" class="mixed" data-compose="mixed">{{ t("compose.files.mixed") }}</p>
    <p v-if="row.others.length" class="muted" data-compose="other-files">{{ t("compose.files.others", { names: row.others.join(", ") }) }}</p>
  </PanelBox>
</template>

<style scoped>
@layer components {
  ul {
    display: flex;
    flex-direction: column;
    gap: 8px;
    margin: 0;
    padding: 0;
    list-style: none;
  }

  li {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    justify-content: space-between;
    gap: 4px 12px;
  }

  code {
    min-width: 0;
    font-family: var(--mono);
    font-size: 13px;
    overflow-wrap: anywhere;
  }

  .muted {
    color: var(--muted);
    overflow-wrap: anywhere;
  }

  .mixed {
    color: var(--warn);
  }
}
</style>
