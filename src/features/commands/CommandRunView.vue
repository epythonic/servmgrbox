<!--
  Последний запуск команды: сколько идёт, что напечатано и чем закончилось.
  Вывод следует за новыми строками, пока пользователь сам не прокрутил вверх.
-->
<script setup lang="ts">
import { computed, nextTick, onBeforeUnmount, onMounted, ref, useTemplateRef, watch } from "vue";
import { useI18n } from "vue-i18n";
import type { SavedCommand } from "@/shared/api/models";
import { useFormatters } from "@/shared/i18n/format";
import { formatElapsed } from "@/shared/lib/format-duration";
import { shownText } from "@/shared/lib/text-output";
import { isGood, outcomeLines } from "./commands";
import type { Run } from "./store";

/** Сколько строк в одном куске вывода: куски вне экрана браузер не размечает. */
const blockLines = 200;

const { run, command } = defineProps<{
  run: Run;
  /** Команда, какой она сохранена сейчас. */
  command: SavedCommand;
  /** Запуск ждёт прежней долгой работы сервера. */
  waiting: boolean;
}>();
const { t } = useI18n();
const format = useFormatters();

const now = ref(Date.now());
const clock = window.setInterval(() => { now.value = Date.now(); }, 1000);
onBeforeUnmount(() => { window.clearInterval(clock); });

const elapsed = computed(() => formatElapsed(((run.finishedAt ?? now.value) - run.startedAt) / 1000));
const text = computed(() => run.output ?? shownText(run.live));
/** Вывод кусками по столько-то строк. */
const blocks = computed(() => {
  const lines = text.value.split("\n");
  const parts: string[] = [];
  for (let from = 0; from < lines.length; from += blockLines) parts.push(lines.slice(from, from + blockLines).join("\n"));
  return parts;
});
/** Что сказать о пропавшем начале вывода; пусто, если показано всё. */
const cut = computed(() => {
  if (run.dropped) return t("commands.output.dropped", { size: format.bytes(run.dropped) });
  return run.live.cut ? t("commands.output.shortened") : "";
});
/** Запускался другой текст: команду с тех пор изменили. */
const changed = computed(() => run.command !== command.command || run.asRoot !== command.asRoot);

const output = useTemplateRef("output");
/** Пользователь смотрит на конец вывода, и новые строки надо показывать. */
let atEnd = true;

/** Запоминает, на конце ли вывода пользователь. */
function scrolled(): void {
  const box = output.value;
  if (box) atEnd = box.scrollHeight - box.scrollTop - box.clientHeight < 24;
}

/** Показывает конец вывода, если пользователь был на нём. */
async function follow(): Promise<void> {
  await nextTick();
  if (atEnd && output.value) output.value.scrollTop = output.value.scrollHeight;
}

onMounted(follow);
watch(() => run.id, () => { atEnd = true; });
watch(text, follow);
</script>

<template>
  <section class="run" :aria-label="t('commands.output.title')" data-commands="last-run">
    <div class="state" role="status" data-commands="outcome">
      <p v-if="waiting" class="going">{{ t("commands.output.waiting") }}</p>
      <p v-else-if="run.finishedAt === null" class="going">{{ t("commands.output.running", { time: elapsed }) }}</p>
      <template v-else-if="run.refusal"><p v-for="line in run.refusal" :key="line" class="bad">{{ line }}</p></template>
      <template v-else-if="run.outcome">
        <p v-for="(line, index) in outcomeLines(run.outcome)" :key="line" :class="index ? 'muted' : isGood(run.outcome) ? 'good' : run.outcome.status === 'stopped' && !run.outcome.remains ? 'going' : 'bad'">{{ line }}</p>
        <p class="muted">{{ t("commands.output.took", { started: format.time(run.startedAt), time: elapsed }) }}</p>
      </template>
    </div>
    <details v-if="changed" class="was" data-commands="was">
      <summary>{{ t("commands.output.changed") }}</summary>
      <pre>{{ run.command }}</pre>
    </details>
    <p v-if="cut" class="muted" data-commands="cut">{{ cut }}</p>
    <div v-if="text" ref="output" class="output" tabindex="0" role="log" :aria-label="t('commands.output.title')" data-commands="output" @scroll.passive="scrolled">
      <pre v-for="(block, index) in blocks" :key="index" class="block">{{ block }}</pre>
    </div>
    <p v-else-if="run.outcome" class="muted" data-commands="no-output">{{ t("commands.output.none") }}</p>
  </section>
</template>

<style scoped>
@layer components {
  .run {
    display: flex;
    flex: 1;
    flex-direction: column;
    gap: 8px;
    min-width: 0;
    padding-top: 8px;
    border-top: 1px solid var(--line);
  }

  .state {
    display: flex;
    flex-wrap: wrap;
    gap: 4px 12px;
  }

  .output {
    flex: 1 1 240px;
    min-height: 120px;
    max-height: 60vh;
    padding: 10px 12px;
    overflow: auto;
    border: 1px solid var(--line);
    border-radius: 6px;
    background: var(--bg);
  }

  .block,
  .was pre {
    margin: 0;
    font-family: var(--mono);
    font-size: 12.5px;
    line-height: 1.5;
    white-space: pre-wrap;
    overflow-wrap: anywhere;
    user-select: text;
  }

  /* Мегабайт вывода размечается по частям: только то, что на экране. */
  .block {
    content-visibility: auto;
    contain-intrinsic-block-size: auto 3750px;

    &:last-child {
      content-visibility: visible;
    }
  }

  .muted {
    color: var(--muted);
  }

  .good {
    color: var(--acc);
  }

  .going {
    color: var(--warn);
  }

  .bad {
    color: var(--err);
  }
}
</style>
