<!--
  Итоги действий в списке операций: что закончилось, на каком сервере и чем.
  Неудачные и прерванные остаются, пока пользователь их не уберёт.
-->
<script setup lang="ts">
import { computed, watch } from "vue";
import { useI18n } from "vue-i18n";
import { dismissResult, dismissResults, markResultsSeen, operations } from "@/shared/api/operations";
import { isQuiet, type OperationResult } from "@/shared/lib/operation-queue";
import AppButton from "@/shared/ui/AppButton.vue";
import AppIcon from "@/shared/ui/AppIcon.vue";
import { isTransfer, useOperationTexts } from "./operations";

const { t } = useI18n();
const { titleOf, serverName } = useOperationTexts();
const results = computed(() => operations.value.results);

/** Время итога в виде `14:05`. */
function timeOf(finishedAt: number): string {
  return new Date(finishedAt).toLocaleTimeString([], { hour: "2-digit", minute: "2-digit" });
}

/** Чем закончилось. У сообщения и у итога, которые назвал экран, весь смысл в их тексте. */
function outcomeOf(result: OperationResult): string {
  if (result.command === undefined || result.judged) return "";
  if (result.outcome === "interrupted" && isTransfer(result.command)) return t("operations.outcomes.transferInterrupted");
  return t(`operations.outcomes.${result.outcome}`);
}

// Список открыт, значит, пользователь видит и те итоги, что появляются при нём.
watch(results, () => { markResultsSeen(); }, { immediate: true });
</script>

<template>
  <section v-if="results.length" class="results">
    <div class="head">
      <h3>{{ t("operations.list.results") }}</h3>
      <button type="button" class="link" data-shell="clear-results" @click="dismissResults()">{{ t("operations.list.clear") }}</button>
    </div>
    <ul>
      <li v-for="result in results" :key="result.id" :class="['result', { quiet: isQuiet(result.outcome) }]" :data-result="result.command ?? 'note'" :data-outcome="result.outcome">
        <AppIcon :name="isQuiet(result.outcome) ? 'check' : 'info'" :size="14" class="mark" />
        <div class="what">
          <span class="title">{{ titleOf(result) }}<template v-if="serverName(result.serverId)"> · {{ serverName(result.serverId) }}</template></span>
          <span v-if="outcomeOf(result)" class="outcome">{{ outcomeOf(result) }}</span>
          <span v-if="result.message" class="message">{{ result.message }}</span>
        </div>
        <span class="time">{{ timeOf(result.finishedAt) }}</span>
        <AppButton variant="quiet" icon="close" :label="t('operations.list.dismiss', { name: titleOf(result) })" data-shell="dismiss-result" @click="dismissResult(result.id)" />
      </li>
    </ul>
  </section>
</template>

<style scoped>
@layer components {
  .results {
    margin-top: 14px;
  }

  .head {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 10px;
    min-height: 26px;
    padding-right: 6px;
  }

  h3 {
    color: var(--muted);
    font-size: 12px;
    font-weight: 600;
    letter-spacing: 0.04em;
    text-transform: uppercase;
  }

  .link {
    padding: 2px 6px;
    border-radius: 4px;
    color: var(--acc);
    font-weight: 600;

    &:hover {
      background: var(--hover);
    }
  }

  ul {
    list-style: none;
  }

  .result {
    display: grid;
    grid-template-columns: 16px minmax(0, 1fr) auto 30px;
    align-items: start;
    column-gap: 8px;
    padding: 6px 0;
  }

  .mark {
    margin-top: 2px;
    color: var(--err);
  }

  .quiet .mark {
    color: var(--acc);
  }

  .what {
    display: flex;
    flex-direction: column;
    gap: 2px;
    min-width: 0;
  }

  .title {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  .outcome {
    color: var(--err);
  }

  .quiet .outcome {
    color: var(--muted);
  }

  .message {
    overflow-wrap: anywhere;
    white-space: pre-wrap;
  }

  .time {
    margin-top: 1px;
    color: var(--muted);
    font-variant-numeric: tabular-nums;
    white-space: nowrap;
  }
}
</style>
