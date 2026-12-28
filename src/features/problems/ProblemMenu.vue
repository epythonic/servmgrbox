<!--
  Кнопка с колокольчиком в шапке: число нынешних проблем и отметка о непрочитанных
  сообщениях. Под ней панель с двумя вкладками: что плохо сейчас и что случалось.
  Панель не модальная: вопросы операций лежат над ней, а при открытом окне экрана
  она закрывается вместе с остальной навигацией.
-->
<script setup lang="ts">
import { computed, nextTick, onBeforeUnmount, ref, useId, useTemplateRef, watch } from "vue";
import { useI18n } from "vue-i18n";
import { navigationHeld } from "@/shared/lib/navigation-lock";
import { questionOpen } from "@/shared/lib/questions";
import type { ScreenId, SectionTarget } from "@/shared/sections";
import AppButton from "@/shared/ui/AppButton.vue";
import AppIcon from "@/shared/ui/AppIcon.vue";
import { openConfirm } from "@/shared/ui/confirm";
import MessageList from "./MessageList.vue";
import { useMessages } from "./message-store";
import { placeOf, worstOf, type Problem } from "./rules";
import ServerProblems from "./ServerProblems.vue";
import { useProblems } from "./store";

const { servers } = defineProps<{
  /** Подключённые серверы в порядке вкладок. */
  servers: readonly { id: string; name: string }[];
  /** Имя любого сервера: сообщения бывают и о неподключённых. */
  nameOf: (serverId: string) => string;
}>();
const emit = defineEmits<{ open: [serverId: string, section: ScreenId | null, inside?: SectionTarget]; check: [] }>();
const { t } = useI18n();
const problems = useProblems();
const messages = useMessages();
/** Вкладки панели. */
const tabs = ["now", "messages"] as const;
const tab = ref<(typeof tabs)[number]>("now");
const id = useId();
const root = useTemplateRef("root");
const button = useTemplateRef("button");
const panel = useTemplateRef("panel");

const pressing = computed(() => servers.flatMap(({ id }) => problems.pressingOf(id)));
const level = computed(() => worstOf(pressing.value.map((problem) => problem.level)));
const label = computed(() => [
  pressing.value.length ? t("problems.button", { count: pressing.value.length }) : t("problems.buttonCalm"),
  ...(messages.unseen.length ? [t("messages.unseen", { count: messages.unseen.length })] : []),
].join(". "));

/** Закрывает список; `refocus` возвращает фокус на кнопку. */
function close(refocus: boolean): void {
  problems.listOpen = false;
  if (refocus) button.value?.focus();
}

/** Переходит к проблеме. */
function open(serverId: string, problem: Problem): void {
  const { section, inside } = placeOf(problem);
  close(false);
  problems.dropNews(serverId);
  messages.markTopicSeen(serverId, problem.key);
  emit("open", serverId, section, inside);
}

/** Переходит по сообщению. */
function openMessage(serverId: string, section: ScreenId | null, inside?: SectionTarget): void {
  close(false);
  emit("open", serverId, section, inside);
}

/** Переходит на соседнюю вкладку стрелками. */
async function turn(): Promise<void> {
  tab.value = tab.value === "now" ? "messages" : "now";
  await nextTick();
  panel.value?.querySelector<HTMLElement>('[role="tab"][aria-selected="true"]')?.focus();
}

/** Щелчок мимо закрывает список, не забирая фокус у того, по чему щёлкнули. Ответ на вопрос списка — не мимо. */
function closeFromOutside(event: PointerEvent): void {
  if (openConfirm.value) return;
  if (event.target instanceof Node && !root.value?.contains(event.target)) close(false);
}

watch(() => problems.listOpen, async (shown) => {
  if (!shown) {
    document.removeEventListener("pointerdown", closeFromOutside, true);
    return;
  }
  document.addEventListener("pointerdown", closeFromOutside, true);
  // Сейчас всё спокойно, а новое есть: за ним и пришли.
  tab.value = !pressing.value.length && messages.unseen.length ? "messages" : "now";
  // Список показывает всё, о чём говорили сообщения.
  for (const { id } of servers) problems.dropNews(id);
  await nextTick();
  panel.value?.focus();
});
// Вопрос или окно экрана важнее списка: заслонять их он не должен.
watch(() => questionOpen.value || navigationHeld.value, (blocked) => { if (blocked) close(false); });
onBeforeUnmount(() => {
  problems.listOpen = false;
  document.removeEventListener("pointerdown", closeFromOutside, true);
});
</script>

<template>
  <div ref="root" class="problem-menu" @keydown.esc.stop="close(true)">
    <button ref="button" type="button" :class="['bell', level]" data-shell="problems" :aria-label="label" :title="label" :aria-expanded="problems.listOpen" @click="problems.listOpen = !problems.listOpen">
      <AppIcon name="bell" :size="16" />
      <span v-if="pressing.length" class="count" data-problems="count">{{ pressing.length }}</span>
      <span v-if="messages.unseen.length" class="unseen" data-problems="unseen" />
    </button>
    <section v-if="problems.listOpen" ref="panel" class="panel" tabindex="-1" role="region" :aria-label="t('problems.title')" data-problems="list">
      <header class="head">
        <div class="tabs" role="tablist" :aria-label="t('problems.title')" @keydown.left.prevent="turn" @keydown.right.prevent="turn">
          <button
            v-for="name in tabs" :id="`${id}-${name}`" :key="name" type="button" role="tab" :aria-selected="tab === name" :aria-controls="`${id}-panel`" :tabindex="tab === name ? 0 : -1"
            :data-problems-tab="name" @click="tab = name"
          >
            {{ t(`messages.tab.${name}`) }}
            <span v-if="name === 'messages' && messages.unseen.length" class="tab-count">{{ messages.unseen.length }}</span>
          </button>
        </div>
        <AppButton v-if="servers.length && tab === 'now'" variant="quiet" icon="refresh" :label="t('problems.check')" data-problems="check" @click="emit('check')" />
        <AppButton variant="quiet" icon="close" :label="t('problems.close')" data-problems="close" @click="close(true)" />
      </header>
      <div :id="`${id}-panel`" class="scroll" role="tabpanel" :aria-labelledby="`${id}-${tab}`">
        <MessageList v-if="tab === 'messages'" :name-of="nameOf" @open="openMessage" />
        <template v-else>
          <p v-if="!servers.length" class="muted" data-problems="no-servers">{{ t("problems.noServers") }}</p>
          <ServerProblems v-for="server in servers" :key="server.id" :server="server" @open="open(server.id, $event)" />
        </template>
      </div>
    </section>
  </div>
</template>

<style scoped>
@layer components {
  .problem-menu {
    position: relative;
  }

  .bell {
    position: relative;
    display: inline-flex;
    align-items: center;
    justify-content: center;
    gap: 5px;
    min-width: 30px;
    height: 30px;
    padding: 0 7px;
    border-radius: 6px;

    &:hover {
      background: var(--hover);
    }

    &.attention {
      background: var(--warn-soft);
      color: var(--warn);
    }

    &.critical {
      background: var(--err-soft);
      color: var(--err);
    }
  }

  .count {
    font-size: 13px;
    font-variant-numeric: tabular-nums;
    font-weight: 600;
  }

  .unseen {
    position: absolute;
    top: 3px;
    right: 3px;
    width: 8px;
    height: 8px;
    border: 1px solid var(--panel);
    border-radius: 50%;
    background: var(--acc);
  }

  .panel {
    position: fixed;
    z-index: 150;
    top: calc(var(--titlebar-height) + 6px);
    right: 8px;
    display: flex;
    flex-direction: column;
    width: min(460px, calc(100vw - 16px));
    max-height: calc(100vh - var(--titlebar-height) - var(--operation-bar-height) - 14px);
    border: 1px solid var(--line);
    border-radius: 10px;
    background: var(--panel);
    box-shadow: var(--shadow);
    font-size: 13px;

    &:focus-visible {
      outline: none;
    }
  }

  .head {
    display: flex;
    flex: none;
    align-items: center;
    gap: 4px;
    padding: 6px 8px;
    border-bottom: 1px solid var(--line);
  }

  .tabs {
    display: flex;
    flex: 1;
    gap: 2px;
    min-width: 0;

    button {
      display: inline-flex;
      gap: 6px;
      align-items: center;
      height: 30px;
      padding: 0 10px;
      border-radius: 6px;
      color: var(--muted);
      font-size: 14px;
      font-weight: 600;

      &:hover {
        background: var(--hover);
      }

      &[aria-selected="true"] {
        background: var(--sel);
        color: inherit;
      }
    }
  }

  .tab-count {
    color: var(--acc);
    font-size: 12px;
    font-variant-numeric: tabular-nums;
  }

  .scroll {
    min-height: 0;
    padding: 10px 8px 12px 14px;
    overflow-y: auto;
    scrollbar-color: var(--line-strong) transparent;
  }

  .muted {
    color: var(--muted);
  }
}
</style>
