<!-- Куски статьи подряд: абзацы, перечисления, шаги и предупреждения. -->
<script setup lang="ts">
import { useI18n } from "vue-i18n";
import AppIcon from "@/shared/ui/AppIcon.vue";
import type { ArticleId, Block } from "./article";
import HelpText from "./HelpText.vue";

defineProps<{ blocks: readonly Block[] }>();
const emit = defineEmits<{ go: [id: ArticleId] }>();
const { t } = useI18n();
</script>

<template>
  <template v-for="(block, index) in blocks" :key="index">
    <h3 v-if="block.kind === 'heading'"><HelpText :line="block.text" @go="emit('go', $event)" /></h3>
    <p v-else-if="block.kind === 'text'"><HelpText :line="block.text" @go="emit('go', $event)" /></p>
    <p v-else-if="block.kind === 'warning'" class="warning" role="note">
      <AppIcon name="warning" :size="16" />
      <span><strong>{{ t("help.warning") }}.</strong> <HelpText :line="block.text" @go="emit('go', $event)" /></span>
    </p>
    <component :is="block.kind === 'steps' ? 'ol' : 'ul'" v-else-if="'items' in block" role="list">
      <li v-for="(item, place) in block.items" :key="place"><HelpText :line="item" @go="emit('go', $event)" /></li>
    </component>
  </template>
</template>

<style scoped>
@layer components {
  h3 {
    margin-top: 8px;
    font-size: 15px;
    font-weight: 600;
  }

  p,
  li {
    line-height: 1.5;
    overflow-wrap: anywhere;
  }

  ul,
  ol {
    display: flex;
    flex-direction: column;
    gap: 6px;
    margin: 0;
    padding-left: 20px;
  }

  ul {
    list-style: disc;
  }

  .warning {
    display: flex;
    gap: 8px;
    padding: 8px 10px;
    border-radius: 6px;
    background: var(--warn-soft);

    strong {
      font-weight: 600;
    }
  }

  .warning :deep(.app-icon) {
    flex: none;
    margin-top: 2px;
    color: var(--warn);
  }
}
</style>
