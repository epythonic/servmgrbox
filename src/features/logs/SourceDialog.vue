<!--
  Выбор журнала: вид источника, затем сам журнал из списка. Путь к файлу можно
  набрать самому, в том числе внутри контейнера. Чего на сервере нет, то видно, но
  не выбирается, и причина названа.
-->
<script setup lang="ts">
import { computed, onBeforeUnmount, ref, shallowRef, watch } from "vue";
import { useI18n } from "vue-i18n";
import type { LogSource, ServerProfile } from "@/shared/api/models";
import { cancelRead } from "@/shared/api/operations";
import { capabilitiesOf } from "@/shared/api/sessions";
import { useFormatters } from "@/shared/i18n/format";
import { errorText } from "@/shared/lib/error-text";
import { holdNavigation } from "@/shared/lib/navigation-lock";
import { OperationCancelledError } from "@/shared/lib/operation-queue";
import AppButton from "@/shared/ui/AppButton.vue";
import ModalDialog from "@/shared/ui/ModalDialog.vue";
import { type Choices, choiceSlot, filterChoices, meantChoice, readChoices } from "./choices";
import { missingFor, sameSource, sourceKinds, sourceName } from "./sources";

/** Сколько строк списка показывать: остальное находит поиск. */
const shownLimit = 200;

const { server, current } = defineProps<{ server: ServerProfile; current: LogSource }>();
const emit = defineEmits<{ close: []; choose: [source: LogSource] }>();
const { t } = useI18n();
const format = useFormatters();

const kind = ref<LogSource["kind"]>(current.kind);
/** Набранное: искомое, а для файла — и путь. */
const typed = ref(current.kind === "file" ? current.path : "");
/** Контейнер, в котором лежит файл; пусто — файл самого сервера. */
const container = ref(current.kind === "file" ? current.container ?? "" : "");
const choices = shallowRef<Choices | null>(null);
const failure = shallowRef<unknown>(null);

const capabilities = computed(() => capabilitiesOf(server.id));
const kinds = computed(() => sourceKinds.map((id) => ({ id, missing: missingFor(id, capabilities.value) })));
const hasContainers = computed(() => missingFor("container", capabilities.value) === null);
/** Список уже подходящего: файлы внутри контейнера перечислить нечем. */
const found = computed(() => {
  if (!choices.value || (kind.value === "file" && container.value.trim())) return [];
  // Полный путь набран, чтобы открыть его, а не чтобы искать.
  const asPath = kind.value === "file" && choices.value.items.some(({ source }) => sourceName(source) === typed.value);
  return filterChoices(choices.value.items, asPath ? "" : typed.value);
});

const release = holdNavigation();
onBeforeUnmount(() => {
  release();
  cancelRead(choiceSlot(server.id));
});

watch(kind, async (wanted, before) => {
  // Набранное для одного вида к другому не относится; при открытии окна стоит нынешний путь.
  if (before !== undefined) typed.value = wanted === "file" ? "/var/log/" : "";
  choices.value = null;
  failure.value = null;
  if (wanted === "system") return;
  try {
    const list = await readChoices(server.id, wanted, format);
    if (kind.value === wanted) choices.value = list;
  } catch (error) {
    if (kind.value === wanted && !(error instanceof OperationCancelledError)) failure.value = error;
  }
}, { immediate: true });

/** Журнал, который назван набранным; `null` — подходящих несколько или ни одного. */
const meant = computed(() => meantChoice(found.value, typed.value));

/** Открывает набранный путь или названный журнал. */
function submit(): void {
  if (kind.value === "system") emit("choose", { kind: "system" });
  else if (kind.value === "file") emit("choose", { kind: "file", path: typed.value.trim(), container: container.value.trim() || null });
  else if (meant.value) emit("choose", meant.value.source);
}
/** Есть ли что открыть кнопкой. */
const ready = computed(() => {
  if (kind.value === "system") return true;
  return kind.value === "file" ? /^\/.*[^/]$/u.test(typed.value.trim()) : meant.value !== null;
});
</script>

<template>
  <ModalDialog :label="t('logs.dialog.title')" data-logs="dialog" @close="emit('close')">
    <form class="form" @submit.prevent="submit">
      <h2>{{ t("logs.dialog.title") }}</h2>
      <div class="kinds" role="group" :aria-label="t('logs.dialog.kind')">
        <AppButton v-for="item in kinds" :key="item.id" :pressed="kind === item.id" :disabled="item.missing !== null" :title="item.missing ? t(`logs.missing.${item.missing}`) : undefined" :data-logs-kind="item.id" @click="kind = item.id">{{ t(`logs.kind.${item.id}`) }}</AppButton>
      </div>
      <template v-for="item in kinds" :key="item.id">
        <p v-if="item.missing" class="muted">{{ t(`logs.kind.${item.id}`) }}: {{ t(`logs.missing.${item.missing}`) }}</p>
      </template>

      <p v-if="kind === 'system'" class="muted">{{ t("logs.dialog.system") }}</p>
      <template v-else>
        <label v-if="kind === 'file' && hasContainers" class="field">
          <span>{{ t("logs.dialog.container") }}</span>
          <input v-model="container" :placeholder="t('logs.dialog.onServer')" autocomplete="off" autocapitalize="off" spellcheck="false" data-logs="container" />
        </label>
        <label class="field">
          <span>{{ kind === "file" ? t("logs.dialog.path") : t("logs.dialog.search") }}</span>
          <input v-model="typed" autofocus :class="{ mono: kind === 'file' }" autocomplete="off" autocapitalize="off" spellcheck="false" data-logs="typed" />
        </label>
        <p v-if="failure !== null" class="problem" role="alert">{{ t("logs.dialog.failed") }} {{ errorText(failure) }}</p>
        <p v-else-if="!choices" class="muted" role="status">{{ t("logs.dialog.reading") }}</p>
        <p v-else-if="!found.length && kind !== 'file'" class="muted" role="status" data-logs="none">{{ choices.items.length ? t("logs.dialog.noMatches") : t("logs.dialog.none") }}</p>
        <ul v-if="found.length" class="list" data-logs="choices">
          <li v-for="item in found.slice(0, shownLimit)" :key="sourceName(item.source)">
            <button type="button" :class="['choice', { selected: sameSource(item.source, current) }]" :data-logs-choice="sourceName(item.source)" @click="emit('choose', item.source)">
              <span class="name">{{ sourceName(item.source) }}</span>
              <small v-if="item.detail || item.closed">{{ item.detail }}<template v-if="item.closed"> · {{ t("logs.dialog.closed") }}</template></small>
            </button>
          </li>
        </ul>
        <p v-if="found.length > shownLimit" class="muted">{{ t("logs.dialog.more", { count: format.number(found.length - shownLimit) }, found.length - shownLimit) }}</p>
        <p v-if="choices?.incomplete" class="muted" data-logs="incomplete">{{ kind === "file" ? t("logs.dialog.filesIncomplete") : t("logs.dialog.incomplete") }}</p>
      </template>

      <div class="actions">
        <AppButton data-logs="cancel" @click="emit('close')">{{ t("logs.dialog.cancel") }}</AppButton>
        <AppButton variant="primary" type="submit" :disabled="!ready" data-logs="submit">{{ t("logs.dialog.open") }}</AppButton>
      </div>
    </form>
  </ModalDialog>
</template>

<style scoped>
@layer components {
  .form {
    display: flex;
    flex-direction: column;
    gap: 12px;
    min-height: 0;
    padding: 20px;
    overflow: auto;
  }

  h2 {
    font-size: 16px;
    font-weight: 600;
  }

  .kinds,
  .actions {
    display: flex;
    flex-wrap: wrap;
    gap: 8px;
  }

  .actions {
    justify-content: flex-end;
  }

  .field {
    display: flex;
    flex-direction: column;
    gap: 4px;

    & input {
      min-height: 32px;
      padding: 0 10px;
      border: 1px solid var(--line);
      border-radius: 6px;
      background: var(--bg);
    }

    & .mono {
      font-family: var(--mono);
    }
  }

  .list {
    flex: 0 1 320px;
    min-height: 120px;
    overflow: auto;
    border: 1px solid var(--line);
    border-radius: 6px;
  }

  .choice {
    display: flex;
    flex-direction: column;
    width: 100%;
    padding: 6px 10px;
    overflow-wrap: anywhere;

    &:hover {
      background: var(--hover);
    }

    &.selected {
      background: var(--sel);
    }
  }

  small,
  .muted {
    color: var(--muted);
    font-size: 13px;
  }

  .problem {
    color: var(--err);
    overflow-wrap: anywhere;
  }
}
</style>
