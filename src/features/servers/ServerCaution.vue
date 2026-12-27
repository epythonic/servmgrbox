<!--
  Предостережение сервера: строка с его именем над разделом и нижней панелью.
  Длинный текст сокращён до строки и открывается целиком. Ничего не спрашивает и
  действиям не мешает.
-->
<script setup lang="ts">
import { onBeforeUnmount, onMounted, ref, useId, useTemplateRef } from "vue";
import { useI18n } from "vue-i18n";
import AppButton from "@/shared/ui/AppButton.vue";
import AppIcon from "@/shared/ui/AppIcon.vue";

const { text } = defineProps<{ name: string; text: string }>();
const { t } = useI18n();
const id = useId();
const line = useTemplateRef("line");
const open = ref(false);
/** Помещается ли текст в одну строку: если да, открывать нечего. */
const clipped = ref(false);

/** Сверяет текст с местом. Открытый целиком мерить нельзя: он уже перенесён. */
function measure(): void {
  if (line.value && !open.value) clipped.value = text.includes("\n") || line.value.scrollWidth > line.value.clientWidth;
}

const observer = new ResizeObserver(measure);
onMounted(() => { if (line.value) observer.observe(line.value); });
onBeforeUnmount(() => observer.disconnect());
</script>

<template>
  <aside :class="['server-caution', { open }]" :aria-label="t('servers.card.cautionOf', { name })" data-shell="caution">
    <AppIcon name="warning" :size="16" />
    <p :id="id" ref="line"><strong>{{ name }}:</strong> {{ text }}</p>
    <AppButton v-if="clipped" variant="quiet" :icon="open ? 'close' : 'down'" :label="t(open ? 'servers.card.cautionLess' : 'servers.card.cautionMore')" :aria-expanded="open" :aria-controls="id" data-shell="caution-toggle" @click="open = !open" />
  </aside>
</template>

<style scoped>
@layer components {
  .server-caution {
    display: flex;
    flex: none;
    align-items: center;
    gap: 8px;
    min-height: 32px;
    padding: 0 8px 0 14px;
    border-bottom: 1px solid var(--line);
    background: var(--warn-soft);

    & p {
      flex: 1;
      min-width: 0;
      overflow: hidden;
      text-overflow: ellipsis;
      white-space: nowrap;
      user-select: text;
    }

    & strong {
      font-weight: 600;
    }

    &.open {
      align-items: flex-start;
      padding-block: 6px;

      & p {
        max-height: 96px;
        overflow-y: auto;
        overflow-wrap: anywhere;
        white-space: pre-wrap;
      }
    }
  }

  .server-caution :deep(.app-icon) {
    flex: none;
  }

  .server-caution > :deep(.app-icon) {
    color: var(--warn);
  }
}
</style>
