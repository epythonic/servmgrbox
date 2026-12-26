<!--
  Журнал одной вкладки нижней панели: управление, что на самом деле показано и все ли
  записи видны, строки и конец слежения.
-->
<script setup lang="ts">
import { computed, ref } from "vue";
import { useI18n } from "vue-i18n";
import type { LogSource, ServerProfile } from "@/shared/api/models";
import { useFormatters } from "@/shared/i18n/format";
import { connectionFailureOf } from "@/shared/lib/connection-failure";
import { describeLogFailure } from "@/shared/lib/log-failure";
import AppButton from "@/shared/ui/AppButton.vue";
import FailureReason from "@/shared/ui/FailureReason.vue";
import { matching, textOf } from "./lines";
import LogText from "./LogText.vue";
import LogToolbar from "./LogToolbar.vue";
import SourceDialog from "./SourceDialog.vue";
import { useLogs } from "./store";

const { tabId, server, foreign, visible } = defineProps<{
  tabId: string;
  /** Сервер журнала; `null`, если его только что удалили. */
  server: ServerProfile | null;
  /** Над панелью раздел другого сервера. */
  foreign: boolean;
  /** Видна ли вкладка сейчас. */
  visible: boolean;
}>();
const { t } = useI18n();
const format = useFormatters();
const store = useLogs();

/** Открыт ли выбор журнала. */
const choosing = ref(false);
const copied = ref(false);
const view = computed(() => store.viewOf(tabId));
const searching = computed(() => Boolean(view.value?.query.trim()));
const rows = computed(() => (view.value && visible ? matching(view.value.rows, view.value.query) : []));
const lineCount = computed(() => view.value?.rows.filter(({ kind }) => kind === "line").length ?? 0);
const refusal = computed(() => (view.value?.state === "refused" && view.value.failure !== null ? describeLogFailure(view.value.failure) : null));

/** Что показано: словами, потому что имя вкладки этого не говорит. */
const origin = computed(() => {
  const shown = view.value?.started?.origin;
  if (!shown) return "";
  if (shown.kind === "file") return view.value?.source.kind === "system" ? t("logs.origin.file", { path: shown.path }) : "";
  return shown.kind === "program" ? "" : t(`logs.origin.${shown.kind}`);
});

/** Чем закончилось слежение; пусто, пока оно идёт. */
const ending = computed(() => {
  const end = view.value?.end;
  if (!end) return "";
  if (end.kind === "lost") return end.detail ? `${t("logs.end.lost")} ${end.detail}` : t("logs.end.lost");
  if (end.kind === "closed") return t("logs.end.closed");
  return end.status === 0 || end.status === null ? t("logs.end.finished") : t("logs.end.failed", { code: end.status });
});

/** Копирует всё полученное, а во время поиска — найденное. */
async function copy(): Promise<void> {
  if (!view.value) return;
  await navigator.clipboard.writeText(textOf(matching(view.value.rows, view.value.query)));
  copied.value = true;
  setTimeout(() => { copied.value = false; }, 2000);
}

/** Показывает выбранный журнал. */
function choose(source: LogSource): void {
  choosing.value = false;
  store.choose(tabId, { source });
}
</script>

<template>
  <div class="log-pane" data-logs="pane" :data-logs-state="view?.state">
    <template v-if="view">
      <LogToolbar :view="view" :found="searching ? rows.length : null" :copied="copied" @choose="choosing = true" @change="store.choose(tabId, $event)" @search="store.search(tabId, $event)" @pause="store.setPaused(tabId, $event)" @copy="copy" @clear="store.clear(tabId)" />
      <div class="facts">
        <strong v-if="server" :class="{ foreign }">{{ server.name }}</strong>
        <span v-if="view.state === 'opening'" role="status">{{ t("logs.opening") }}</span>
        <span v-if="origin" data-logs="origin">{{ origin }}</span>
        <span v-if="view.rows.length" data-logs="received">{{ t("logs.received", { count: format.number(lineCount) }, lineCount) }}</span>
      </div>
      <p v-if="view.started?.partial" class="note" role="status" data-logs="partial">{{ t("logs.partial") }}</p>
      <div v-if="ending || view.state === 'refused'" class="note" role="status" data-logs="end">
        <FailureReason v-if="refusal && connectionFailureOf(view.failure)" class="words" :error="view.failure" />
        <div v-else class="words">
          <p>{{ ending || (refusal?.coded ? t(refusal.key) : t("logs.notOpened")) }}</p>
          <code v-if="refusal?.detail">{{ refusal.detail }}</code>
        </div>
        <AppButton icon="play" data-logs="resume" @click="store.resume(tabId)">{{ view.state === "refused" ? t("list.retry") : t("logs.resume") }}</AppButton>
      </div>
      <p v-if="!rows.length && view.state !== 'refused'" class="empty" role="status" data-logs="empty">
        {{ searching ? t("logs.noMatches") : view.state === "opening" ? "" : view.started?.partial ? t("logs.emptyPartial") : t("logs.empty") }}
      </p>
      <LogText v-show="rows.length" :rows="rows" :visible="visible && rows.length > 0" />
      <SourceDialog v-if="choosing && server" :server="server" :current="view.source" @close="choosing = false" @choose="choose" />
    </template>
  </div>
</template>

<style scoped>
@layer components {
  .log-pane {
    display: flex;
    flex: 1;
    flex-direction: column;
    min-height: 0;
  }

  .facts {
    display: flex;
    flex: none;
    flex-wrap: wrap;
    gap: 2px 14px;
    padding: 0 12px 6px;
    color: var(--muted);
    font-size: 13px;

    strong {
      color: var(--text);
    }

    .foreign {
      padding: 0 6px;
      border-radius: 4px;
      background: var(--warn-soft);
    }
  }

  .note {
    display: flex;
    flex: none;
    align-items: center;
    gap: 12px;
    max-height: 40%;
    padding: 6px 12px;
    overflow: auto;
    background: var(--warn-soft);
    overflow-wrap: anywhere;
  }

  .words {
    flex: 1;
    min-width: 0;
  }

  code {
    font: 12px var(--mono);
    white-space: pre-wrap;
  }

  .empty {
    padding: 16px 12px;
    color: var(--muted);
  }
}
</style>
