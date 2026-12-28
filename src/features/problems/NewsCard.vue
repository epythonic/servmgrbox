<!-- Одно всплывающее сообщение. Уходит само, если на него не навели указатель и не перевели фокус. Пока окна не видно, отсчёт стоит: сообщение дождётся пользователя. -->
<script setup lang="ts">
import { computed, onBeforeUnmount, onMounted } from "vue";
import { useI18n } from "vue-i18n";
import AppButton from "@/shared/ui/AppButton.vue";
import { useMessages } from "./message-store";
import ProblemMark from "./ProblemMark.vue";
import { placeOf, type Problem } from "./rules";
import type { ScreenId, SectionTarget } from "@/shared/sections";
import { useProblems, type ProblemNews } from "./store";
import { useProblemWords } from "./words";

/** Сколько сообщение остаётся на экране. */
const lifetimeMs = 12_000;

const { item, serverName } = defineProps<{ item: ProblemNews; serverName: string }>();
const emit = defineEmits<{ open: [serverId: string, section: ScreenId, inside?: SectionTarget] }>();
const { t } = useI18n();
const problems = useProblems();
const messages = useMessages();
const { problemText } = useProblemWords();
let timer: number | undefined;

/** Единственная проблема сообщения; `null`, если их несколько. */
const single = computed<Problem | null>(() => (item.keys.length === 1 ? (problems.problemsOf(item.serverId).find(({ key }) => key === item.keys[0]) ?? null) : null));

/** Начинает или продолжает отсчёт. */
function wait(): void {
  window.clearTimeout(timer);
  if (document.visibilityState !== "visible") return;
  timer = window.setTimeout(() => { problems.dropNews(item.serverId); }, lifetimeMs);
}

/** Останавливает отсчёт: сообщение читают. */
function hold(): void {
  window.clearTimeout(timer);
}

/** Переходит к проблеме, а если их несколько — открывает список. */
function follow(): void {
  const problem = single.value;
  problems.dropNews(item.serverId);
  if (!problem) {
    problems.listOpen = true;
    return;
  }
  messages.markTopicSeen(item.serverId, problem.key);
  const { section, inside } = placeOf(problem);
  emit("open", item.serverId, section, inside);
}

onMounted(() => {
  wait();
  document.addEventListener("visibilitychange", wait);
});
onBeforeUnmount(() => {
  hold();
  document.removeEventListener("visibilitychange", wait);
});
</script>

<template>
  <div class="news-card" :data-problem-news="item.serverId" @pointerenter="hold" @pointerleave="wait" @focusin="hold" @focusout="wait">
    <ProblemMark level="critical" :size="18" aria-hidden="true" />
    <div class="text">
      <strong>{{ single ? t("problems.news.one", { server: serverName }) : t("problems.news.many", { server: serverName, count: item.keys.length }, item.keys.length) }}</strong>
      <span v-if="single">{{ problemText(single) }}</span>
    </div>
    <AppButton data-problem-news-open @click="follow">{{ single ? t("problems.news.open") : t("problems.news.list") }}</AppButton>
    <AppButton variant="quiet" icon="close" :label="t('problems.news.close')" data-problem-news-close @click="problems.dropNews(item.serverId)" />
  </div>
</template>

<style scoped>
@layer components {
  .news-card {
    display: flex;
    align-items: center;
    gap: 10px;
    padding: 10px 8px 10px 14px;
    border: 1px solid var(--err);
    border-radius: 10px;
    background: var(--panel);
    box-shadow: var(--shadow);
    font-size: 13px;
    pointer-events: auto;
  }

  .text {
    display: flex;
    flex: 1;
    flex-direction: column;
    min-width: 0;
    overflow-wrap: anywhere;
  }
}
</style>
