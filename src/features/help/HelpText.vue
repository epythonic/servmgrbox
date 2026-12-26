<!-- Строка статьи: ссылки на другие статьи, надписи интерфейса и имена файлов и команд. -->
<script setup lang="ts">
import { computed } from "vue";
import { useI18n } from "vue-i18n";
import { isGeneralId, piecesOf, type ArticleId } from "./article";

const { line } = defineProps<{ line: string }>();
const emit = defineEmits<{ go: [id: ArticleId] }>();
const { t } = useI18n();
const pieces = computed(() => piecesOf(line));
</script>

<template>
  <template v-for="(piece, index) in pieces" :key="index">
    <button v-if="piece.kind === 'article'" type="button" class="link" :data-help-link="piece.id" @click="emit('go', piece.id)">{{ isGeneralId(piece.id) ? t(`help.titles.${piece.id}`) : t(`sections.${piece.id}`) }}</button>
    <code v-else-if="piece.kind === 'code'">{{ piece.text }}</code>
    <strong v-else-if="piece.kind === 'label'">{{ t(piece.key) }}</strong>
    <template v-else>{{ piece.text }}</template>
  </template>
</template>

<style scoped>
@layer components {
  .link {
    display: inline;
    color: var(--acc);
    text-decoration: underline;
    text-underline-offset: 2px;
  }

  strong {
    font-weight: 600;
  }

  code {
    padding: 1px 4px;
    border-radius: 4px;
    background: var(--raise);
    font: 13px var(--mono);
    overflow-wrap: anywhere;
  }
}
</style>
