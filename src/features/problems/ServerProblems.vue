<!--
  Проблемы одного сервера в списке: строки с переходом, что не проверено и
  почему, что скрыто. «Проблем нет» говорится только вместе со временем проверки.
-->
<script setup lang="ts">
import { computed } from "vue";
import { useI18n } from "vue-i18n";
import { useFormatters } from "@/shared/i18n/format";
import AppButton from "@/shared/ui/AppButton.vue";
import AppIcon from "@/shared/ui/AppIcon.vue";
import ProblemMark from "./ProblemMark.vue";
import { partOf, type Problem } from "./rules";
import { parts, useProblems } from "./store";
import { useProblemWords } from "./words";

const { server } = defineProps<{ server: { id: string; name: string } }>();
const emit = defineEmits<{ open: [problem: Problem] }>();
const { t } = useI18n();
const format = useFormatters();
const problems = useProblems();
const { problemText, uncheckedText } = useProblemWords();

const state = computed(() => problems.stateOf(server.id));
const shown = computed(() => problems.problemsOf(server.id));
const hidden = computed(() => problems.hiddenOf(server.id));
/** Время частых проверок: самое старое из двух, чтобы не обещать лишнего. */
const checkedAt = computed(() => {
  const times = [state.value?.system.readAt, state.value?.containers.readAt].filter((time) => typeof time === "number");
  return times.length === 2 ? format.time(Math.min(...times)) : null;
});
/** Есть ли часть, о которой ещё нет ни ответа, ни ошибки. */
const checking = computed(() => !state.value || parts.some((part) => state.value?.[part].readAt === null && state.value[part].failure === null));
/** Всё, чего проверить не удалось: части целиком и отдельные проверки. */
const unchecked = computed(() => [
  ...parts.flatMap((part) => {
    const failure = state.value?.[part].failure;
    return failure ? [`${t(`problems.failure.${part}`)}. ${failure}`] : [];
  }),
  ...problems.uncheckedOf(server.id).map(uncheckedText),
]);

/** Когда проблему видели, если с тех пор её часть прочитать не удалось; иначе пусто. */
function staleText({ key, seenAt }: Problem): string {
  const part = state.value?.[partOf(key)];
  return part && (part.failure !== null || (part.readAt !== null && seenAt < part.readAt)) ? t("problems.seenAt", { time: format.time(seenAt) }) : "";
}
</script>

<template>
  <section class="server-problems" :data-problems-server="server.id">
    <div class="head">
      <strong>{{ server.name }}</strong>
      <span v-if="checkedAt" class="muted" data-problems="checked">{{ t("problems.checkedAt", { time: checkedAt }) }}</span>
    </div>
    <ul v-if="shown.length">
      <li v-for="problem in shown" :key="problem.key" class="row">
        <button type="button" class="problem" :data-problem="problem.key" :data-level="problem.level" @click="emit('open', problem)">
          <ProblemMark :level="problem.level" aria-hidden="true" />
          <span class="text">
            <span><b>{{ t(`problems.level.${problem.level}`) }}.</b> {{ problemText(problem) }}</span>
            <small v-if="staleText(problem)" data-problems="stale">{{ staleText(problem) }}</small>
          </span>
          <AppIcon name="chevron" :size="14" />
        </button>
        <AppButton variant="quiet" icon="hide" :label="t('problems.hide', { problem: problemText(problem) })" :data-problem-hide="problem.key" @click="problems.hide(server.id, problem)" />
      </li>
    </ul>
    <p v-else-if="!checking" class="calm" data-problems="none">{{ t("problems.none") }}</p>
    <p v-if="checking" class="muted" role="status" data-problems="checking">{{ t("problems.checking") }}</p>
    <div v-if="unchecked.length" class="unchecked" data-problems="unchecked">
      <h3>{{ t("problems.uncheckedTitle") }}</h3>
      <ul>
        <li v-for="text in unchecked" :key="text">{{ text }}</li>
      </ul>
    </div>
    <details v-if="hidden.length" class="hidden" data-problems="hidden">
      <summary>{{ t("problems.hidden", { count: hidden.length }) }}</summary>
      <p v-for="problem in hidden" :key="problem.key" class="row">
        <span class="text">{{ problemText(problem) }}</span>
        <button type="button" class="link" :data-problem-unhide="problem.key" @click="problems.unhide(server.id, problem.key)">{{ t("problems.unhide") }}</button>
      </p>
    </details>
  </section>
</template>

<style scoped>
@layer components {
  .server-problems + .server-problems {
    margin-top: 12px;
    padding-top: 12px;
    border-top: 1px solid var(--line);
  }

  .head {
    display: flex;
    flex-wrap: wrap;
    align-items: baseline;
    justify-content: space-between;
    gap: 0 10px;
    padding-right: 6px;
  }

  ul {
    list-style: none;
  }

  .row {
    display: flex;
    align-items: center;
    gap: 4px;
  }

  .problem {
    display: flex;
    flex: 1;
    align-items: center;
    gap: 8px;
    min-width: 0;
    min-height: 34px;
    padding: 5px 6px;
    border-radius: 6px;
    text-align: start;

    &:hover {
      background: var(--hover);
    }
  }

  .text {
    display: flex;
    flex: 1;
    flex-direction: column;
    min-width: 0;
    overflow-wrap: anywhere;
  }

  small,
  .muted,
  .unchecked,
  .hidden {
    color: var(--muted);
    font-size: 12px;
  }

  .calm {
    margin-top: 4px;
  }

  .unchecked,
  .hidden {
    margin-top: 6px;
    overflow-wrap: anywhere;
  }

  h3 {
    font-size: 12px;
    font-weight: 600;
  }

  .unchecked li {
    margin-top: 3px;
    padding-left: 10px;
    border-left: 2px solid var(--line);
  }

  .link {
    flex: none;
    padding: 2px 6px;
    border-radius: 4px;
    color: var(--acc);
    font-weight: 600;

    &:hover {
      background: var(--hover);
    }
  }
}
</style>
