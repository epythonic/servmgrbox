<!--
  Кнопка «Проблемы» в шапке: число проблем и список под ней. Список не
  модальный: вопросы операций лежат над ним, а при открытом окне экрана он
  закрывается вместе с остальной навигацией.
-->
<script setup lang="ts">
import { computed, nextTick, onBeforeUnmount, useTemplateRef, watch } from "vue";
import { useI18n } from "vue-i18n";
import { navigationHeld } from "@/shared/lib/navigation-lock";
import { questionOpen } from "@/shared/lib/questions";
import type { ScreenId, SectionTarget } from "@/shared/sections";
import AppButton from "@/shared/ui/AppButton.vue";
import AppIcon from "@/shared/ui/AppIcon.vue";
import { placeOf, worstOf, type Problem } from "./rules";
import ServerProblems from "./ServerProblems.vue";
import { useProblems } from "./store";

const { servers } = defineProps<{
  /** Подключённые серверы в порядке вкладок. */
  servers: readonly { id: string; name: string }[];
}>();
const emit = defineEmits<{ open: [serverId: string, section: ScreenId, inside?: SectionTarget]; check: [] }>();
const { t } = useI18n();
const problems = useProblems();
const root = useTemplateRef("root");
const button = useTemplateRef("button");
const panel = useTemplateRef("panel");

const pressing = computed(() => servers.flatMap(({ id }) => problems.pressingOf(id)));
const level = computed(() => worstOf(pressing.value.map((problem) => problem.level)));
const label = computed(() => (pressing.value.length ? t("problems.button", { count: pressing.value.length }) : t("problems.buttonCalm")));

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
  emit("open", serverId, section, inside);
}

/** Щелчок мимо закрывает список, не забирая фокус у того, по чему щёлкнули. */
function closeFromOutside(event: PointerEvent): void {
  if (event.target instanceof Node && !root.value?.contains(event.target)) close(false);
}

watch(() => problems.listOpen, async (shown) => {
  if (!shown) {
    document.removeEventListener("pointerdown", closeFromOutside, true);
    return;
  }
  document.addEventListener("pointerdown", closeFromOutside, true);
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
    </button>
    <section v-if="problems.listOpen" ref="panel" class="panel" tabindex="-1" role="region" :aria-label="t('problems.title')" data-problems="list">
      <header class="head">
        <h2>{{ t("problems.title") }}</h2>
        <AppButton v-if="servers.length" variant="quiet" icon="refresh" :label="t('problems.check')" data-problems="check" @click="emit('check')" />
        <AppButton variant="quiet" icon="close" :label="t('problems.close')" data-problems="close" @click="close(true)" />
      </header>
      <div class="scroll">
        <p v-if="!servers.length" class="muted" data-problems="no-servers">{{ t("problems.noServers") }}</p>
        <ServerProblems v-for="server in servers" :key="server.id" :server="server" @open="open(server.id, $event)" />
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
    padding: 8px 8px 8px 14px;
    border-bottom: 1px solid var(--line);

    h2 {
      flex: 1;
      font-size: 14px;
      font-weight: 600;
    }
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
