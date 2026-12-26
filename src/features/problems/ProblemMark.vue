<!-- Отметка о проблеме на вкладке и в дереве. Уровни отличаются формой, а не только цветом, и названы в подписи. -->
<script setup lang="ts">
import { useI18n } from "vue-i18n";
import type { ProblemLevel } from "@/shared/api/models";
import AppIcon from "@/shared/ui/AppIcon.vue";

const { size = 15 } = defineProps<{ level: ProblemLevel; size?: number }>();
const { t } = useI18n();
const icons = { notice: "info", attention: "warning", critical: "alert" } as const;
</script>

<template>
  <span :class="['problem-mark', level]" role="img" :aria-label="t(`problems.mark.${level}`)" :title="t(`problems.mark.${level}`)" :data-problem-mark="level">
    <AppIcon :name="icons[level]" :size="size" />
  </span>
</template>

<style scoped>
@layer components {
  .problem-mark {
    display: inline-grid;
    flex: none;
    place-items: center;
    color: var(--info);

    &.attention {
      color: var(--warn);
    }

    &.critical {
      color: var(--err);
    }
  }
}
</style>
