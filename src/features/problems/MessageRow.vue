<!--
  Одно сообщение: сервер, что случилось и чем закончилось. Сообщает, когда строку
  увидели: она на экране, а окно видно.
-->
<script setup lang="ts">
import { computed, onBeforeUnmount, onMounted, useTemplateRef, watch } from "vue";
import { useI18n } from "vue-i18n";
import AppIcon from "@/shared/ui/AppIcon.vue";
import type { Message } from "./messages";
import ProblemMark from "./ProblemMark.vue";
import { useProblemWords } from "./words";

const { message, fresh } = defineProps<{
  message: Message;
  /** Имя сервера; пусто у сообщения обо всех. */
  serverName: string;
  /** Новое для этого открытия списка: подсвечено, пока список не закроют. */
  fresh: boolean;
  /** Переходить сейчас нельзя: открыт вопрос или несохранённый текст. */
  blocked: boolean;
}>();
const emit = defineEmits<{ open: []; seen: [] }>();
const { t } = useI18n();
const { messageText, whenText } = useProblemWords();
const row = useTemplateRef("row");
/** Ведёт ли сообщение куда-нибудь: у общего своего сервера нет. */
const leads = computed(() => message.serverId !== null);

let onScreen = false;
const observer = new IntersectionObserver((entries) => {
  onScreen = entries.some(({ isIntersecting }) => isIntersecting);
  tell();
}, { threshold: 0.5 });

/** Говорит, что строку увидели, если это так. */
function tell(): void {
  if (onScreen && !message.seen && document.visibilityState === "visible") emit("seen");
}

// Сообщение на глазах повторилось или стало тяжелее: оно снова новое, и его видят.
watch(() => message.seen, tell);
onMounted(() => {
  if (row.value) observer.observe(row.value);
  document.addEventListener("visibilitychange", tell);
});
onBeforeUnmount(() => {
  observer.disconnect();
  document.removeEventListener("visibilitychange", tell);
});
</script>

<template>
  <li ref="row" :class="['message', { fresh }]" :data-message="message.topic" :data-outcome="message.outcome" :data-fresh="fresh">
    <component :is="leads ? 'button' : 'div'" :type="leads ? 'button' : undefined" class="body" :disabled="leads ? blocked : undefined" @click="leads && emit('open')">
      <ProblemMark :level="message.level" aria-hidden="true" />
      <span class="text">
        <span class="server">
          <b>{{ leads ? serverName : t("messages.everyServer") }}</b>
          <span v-if="fresh" class="new">{{ t("messages.new") }}</span>
        </span>
        <span class="fact"><b>{{ t(`problems.level.${message.level}`) }}.</b> {{ messageText(message) }}</span>
        <small data-message-when>{{ whenText(message) }}</small>
      </span>
      <AppIcon v-if="leads" name="chevron" :size="14" />
    </component>
  </li>
</template>

<style scoped>
@layer components {
  .message {
    border-radius: 6px;

    &.fresh {
      background: var(--sel);
    }
  }

  .body {
    display: flex;
    gap: 8px;
    align-items: flex-start;
    width: 100%;
    padding: 7px 8px;
    border-radius: 6px;
    text-align: start;

    &:is(button):hover:not(:disabled) {
      background: var(--hover);
    }
  }

  .text {
    display: flex;
    flex: 1;
    flex-direction: column;
    gap: 2px;
    min-width: 0;
    overflow-wrap: anywhere;
  }

  .server {
    display: flex;
    gap: 8px;
    align-items: baseline;
  }

  .new {
    flex: none;
    color: var(--acc);
    font-size: 12px;
    font-weight: 600;
  }

  /* Путь или имя службы бывает длиной в экран: строка остаётся строкой. */
  .fact {
    display: -webkit-box;
    overflow: hidden;
    -webkit-box-orient: vertical;
    -webkit-line-clamp: 4;
  }

  small {
    color: var(--muted);
    font-size: 12px;
  }
}
</style>
