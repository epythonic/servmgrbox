<!--
  Всплывающие сообщения о новых критических проблемах, по одному на сервер. Пока
  открыт вопрос или окно экрана, их не видно: проблема посчитана на кнопке, а
  сообщение появится после.
-->
<script setup lang="ts">
import { computed } from "vue";
import { useI18n } from "vue-i18n";
import { navigationHeld } from "@/shared/lib/navigation-lock";
import { questionOpen } from "@/shared/lib/questions";
import type { ScreenId, SectionTarget } from "@/shared/sections";
import NewsCard from "./NewsCard.vue";
import { useProblems } from "./store";

const { nameOf } = defineProps<{ /** Имя сервера. */ nameOf: (serverId: string) => string }>();
const emit = defineEmits<{ open: [serverId: string, section: ScreenId, inside?: SectionTarget] }>();
const { t } = useI18n();
const problems = useProblems();
// В открытом списке всё это уже видно.
const shown = computed(() => (questionOpen.value || navigationHeld.value || problems.listOpen ? [] : problems.news));
</script>

<template>
  <div class="news-stack" role="status" :aria-label="t('problems.news.region')">
    <NewsCard v-for="item in shown" :key="item.id" :item="item" :server-name="nameOf(item.serverId)" @open="(serverId, section, inside) => emit('open', serverId, section, inside)" />
  </div>
</template>

<style scoped>
@layer components {
  .news-stack {
    position: fixed;
    z-index: 140;
    top: calc(var(--titlebar-height) + 8px);
    right: 8px;
    display: flex;
    flex-direction: column;
    gap: 8px;
    width: min(440px, calc(100vw - 16px));
    pointer-events: none;
  }
}
</style>
