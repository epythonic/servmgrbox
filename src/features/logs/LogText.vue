<!--
  Строки журнала. На странице только видимые: журнал бывает на десятки тысяч строк,
  и рисовать их все при каждой новой нельзя. Высота строки одна на всех, поэтому
  длинные строки не переносятся, а уходят вправо.

  У конца журнала показ следует за новыми строками. Прокрученный назад стоит на
  месте, даже когда начало отбрасывается.
-->
<script setup lang="ts">
import { computed, nextTick, onBeforeUnmount, onMounted, ref, useTemplateRef, watch } from "vue";
import { useI18n } from "vue-i18n";
import { useFormatters } from "@/shared/i18n/format";
import AppButton from "@/shared/ui/AppButton.vue";
import type { LogRow } from "./lines";

const { rows, visible } = defineProps<{
  rows: readonly LogRow[];
  /** Видна ли вкладка: у скрытой нет размеров. */
  visible: boolean;
}>();
const { t } = useI18n();
const format = useFormatters();

/** Высота строки, точек; то же число в стилях. */
const lineHeight = 19;
/** Сколько строк рисовать за краями видимого. */
const margin = 20;

const box = useTemplateRef("box");
const top = ref(0);
const room = ref(0);
/** Показ стоит у конца журнала и следует за новыми строками. */
const atEnd = ref(true);

const first = computed(() => Math.max(0, Math.floor(top.value / lineHeight) - margin));
const shown = computed(() => rows.slice(first.value, Math.ceil((top.value + room.value) / lineHeight) + margin));
/** Самая длинная строка: от неё зависит ширина, иначе она менялась бы при прокрутке. */
const width = computed(() => rows.reduce((longest, row) => (row.kind === "line" ? Math.max(longest, row.text.length) : longest), 0));

/** Запоминает, что видно. */
function measure(): void {
  const element = box.value;
  if (!element || !visible) return;
  top.value = element.scrollTop;
  room.value = element.clientHeight;
}

/** Кадр, в котором прокрутка к концу повторится; ноль — повторять нечего. */
let settling = 0;

/** Журнал прокрутили. Пока показ сам идёт к концу, это не пользователь. */
function onScroll(): void {
  const element = box.value;
  if (!element || !visible || settling) return;
  atEnd.value = element.scrollHeight - element.scrollTop - element.clientHeight < lineHeight;
  measure();
}

/**
 * Ставит показ на последние строки и повторяет это в следующих кадрах. Одного
 * раза в WebKit мало: прокрутку, заданную вместе с ростом содержимого, он принимает,
 * а в следующем кадре возвращает прежнюю, и показ отставал бы на порцию строк.
 */
function settle(frames: number): void {
  if (box.value) box.value.scrollTop = box.value.scrollHeight;
  measure();
  settling = frames > 0 ? requestAnimationFrame(() => { settle(frames - 1); }) : 0;
}

/** Переходит к последним строкам и снова следует за ними. */
function toEnd(): void {
  atEnd.value = true;
  cancelAnimationFrame(settling);
  settle(2);
}

// Строки сменились: либо остаёмся у конца, либо возвращаем на место ту, что была наверху.
watch(() => rows, async (next, before) => {
  if (!visible) return;
  if (atEnd.value) {
    await nextTick();
    toEnd();
    return;
  }
  const index = Math.floor(top.value / lineHeight);
  const anchor = before[index]?.id;
  if (anchor === undefined) return;
  const found = next.findIndex((row) => row.id >= anchor);
  if (found === index || found < 0) return;
  await nextTick();
  if (box.value) box.value.scrollTop += (found - index) * lineHeight;
  measure();
});
// У вкладки, которая была скрыта, положение прокрутки пропало.
watch(() => visible, async (value) => {
  if (!value) return;
  await nextTick();
  if (atEnd.value) toEnd();
  else if (box.value) box.value.scrollTop = top.value;
  measure();
});

const observer = new ResizeObserver(() => { if (atEnd.value) toEnd(); else measure(); });
onMounted(() => {
  if (box.value) observer.observe(box.value);
  toEnd();
});
onBeforeUnmount(() => {
  observer.disconnect();
  cancelAnimationFrame(settling);
});
</script>

<template>
  <div class="log-text">
    <div ref="box" class="box" tabindex="0" role="log" :aria-label="t('logs.lines')" aria-live="off" data-logs="text" @scroll.passive="onScroll">
      <div class="all" :style="{ height: `${rows.length * lineHeight}px`, minWidth: `calc(${width}ch + 24px)` }">
        <div class="part" :style="{ transform: `translateY(${first * lineHeight}px)` }">
          <template v-for="row in shown" :key="row.id">
            <div v-if="row.kind === 'line'" class="row" data-logs="line">{{ row.text }}</div>
            <div v-else class="row mark" role="note" :data-logs-mark="row.kind">{{ row.kind === "dropped" ? t("logs.mark.dropped", { count: format.number(row.count) }, row.count) : t("logs.mark.resumed") }}</div>
          </template>
        </div>
      </div>
    </div>
    <AppButton v-if="!atEnd" class="to-end" icon="down" data-logs="to-end" @click="toEnd">{{ t("logs.toEnd") }}</AppButton>
  </div>
</template>

<style scoped>
@layer components {
  .log-text {
    position: relative;
    display: flex;
    flex: 1;
    min-height: 0;
  }

  .box {
    flex: 1;
    min-width: 0;
    overflow: auto;
    background: var(--bg);
    font: 13px/19px var(--mono);
    scrollbar-color: var(--line-strong) transparent;
  }

  .row {
    height: 19px;
    padding: 0 12px;
    white-space: pre;
    tab-size: 8;
  }

  .mark {
    background: var(--warn-soft);
    font-family: var(--font);
  }

  .to-end {
    position: absolute;
    right: 24px;
    bottom: 16px;
    background: var(--panel);
    box-shadow: var(--shadow);
  }
}
</style>
