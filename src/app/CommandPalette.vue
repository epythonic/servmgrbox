<!-- Палитра: поиск серверов и разделов с клавиатуры. Недоступный раздел показан с причиной, но не выбирается. -->
<script setup lang="ts">
import { computed, nextTick, ref, useId, useTemplateRef, watch } from "vue";
import { useI18n } from "vue-i18n";
import { useInventory } from "@/features/inventory/store";
import { useServers } from "@/features/servers/store";
import { capabilitiesOf } from "@/shared/api/sessions";
import { useFormatters } from "@/shared/i18n/format";
import { groupOf } from "@/shared/sections";
import AppIcon from "@/shared/ui/AppIcon.vue";
import ModalDialog from "@/shared/ui/ModalDialog.vue";
import type { InventoryHit } from "@/features/inventory/search";
import { missingText } from "./missing";
import { searchPalette, type PaletteEntry } from "./palette";
import { useWorkspace } from "./workspace";

const emit = defineEmits<{ close: []; settings: []; help: [] }>();
const { t } = useI18n();
const workspace = useWorkspace();
const servers = useServers();
const inventory = useInventory();
const format = useFormatters();
const query = ref("");
const listId = useId();
const list = useTemplateRef("list");

const groups = computed(() => {
  const current = workspace.activeServer;
  return searchPalette(query.value, { servers: servers.list, current, capabilities: current ? capabilitiesOf(current.id) : null, find: inventory.find });
});

/** У скольких серверов опись не полна: тогда «не нашлось» говорит не обо всех. */
const unknown = computed(() => inventory.unknownAmong(servers.list));

/** Можно ли выбрать строку. */
function selectable(entry: PaletteEntry): boolean {
  return entry.kind !== "section" || entry.missing === null;
}

const choices = computed(() => groups.value.flatMap((group) => group.entries).filter(selectable));
const selectedKey = ref<string>();
/** Выбранная строка; если она пропала из списка, выбирается первая. */
const selected = computed(() => choices.value.find((entry) => entry.key === selectedKey.value) ?? choices.value[0]);
watch(query, () => { selectedKey.value = undefined; });

/** Идентификатор строки в разметке: на него указывает поле поиска. */
function optionId(entry: PaletteEntry): string {
  return `${listId}-${entry.key.replace(":", "-")}`;
}

/** Название строки на языке интерфейса. */
function label(entry: PaletteEntry): string {
  if (entry.kind === "server") return entry.server.name;
  return entry.kind === "section" ? t(`sections.${entry.id}`) : t(`palette.${entry.id}`);
}

/** Что совпало у сервера, найденного не по имени: первое совпадение, время сведений и число остальных. */
function match([first, ...rest]: readonly InventoryHit[]): string {
  if (!first) return "";
  return [
    `${t(`inventory.kind.${first.kind}`)} ${first.text}`,
    first.detail,
    first.readAt === null ? "" : t("inventory.asOf", { time: format.dateTime(first.readAt) }),
    rest.length ? t("inventory.more", { count: rest.length }, rest.length) : "",
  ].filter(Boolean).join(" · ");
}

/** Пояснение справа: адрес или то, что совпало, группа раздела или причина, по которой он недоступен. */
function hint(entry: PaletteEntry): string {
  if (entry.kind === "server" && entry.hits.length) return match(entry.hits);
  if (entry.kind === "server") return entry.server.id === workspace.activeId ? t("palette.current") : `${entry.server.username}@${entry.server.host}`;
  if (entry.kind === "app") return "";
  if (entry.missing) return missingText(entry.missing, workspace.activeId ? capabilitiesOf(workspace.activeId) : null);
  const group = groupOf(entry.id);
  return group ? t(`groups.${group}`) : "";
}

/**
 * Закрывает палитру и переходит. Сначала закрытие: переход может открыть своё
 * окно. Окна самого приложения открывает каркас, и палитру тогда убирает он:
 * событие от уже снятого компонента до него бы не дошло.
 */
async function run(entry: PaletteEntry | undefined): Promise<void> {
  if (!entry || !selectable(entry)) return;
  if (entry.kind === "app" && entry.id === "settings") { emit("settings"); return; }
  if (entry.kind === "app" && entry.id === "help") { emit("help"); return; }
  emit("close");
  await nextTick();
  if (entry.kind === "server") workspace.connect(entry.server.id);
  else if (entry.kind === "section") workspace.openSection(entry.id);
  else workspace.activate(null);
}

/** Стрелки меняют выбор, не уводя фокус из поля. */
async function onKeydown(event: KeyboardEvent): Promise<void> {
  if (event.key === "Enter") {
    event.preventDefault();
    await run(selected.value);
    return;
  }
  const step = { ArrowDown: 1, ArrowUp: -1 }[event.key];
  if (step === undefined || !selected.value) return;
  event.preventDefault();
  const index = choices.value.indexOf(selected.value) + step;
  selectedKey.value = choices.value.at(index % choices.value.length)?.key;
  await nextTick();
  list.value?.querySelector("[aria-selected=true]")?.scrollIntoView({ block: "nearest" });
}
</script>

<template>
  <ModalDialog :label="t('palette.label')" class="command-palette" @close="emit('close')">
    <label class="field">
      <AppIcon name="search" />
      <input v-model="query" type="text" role="combobox" autofocus autocomplete="off" spellcheck="false" aria-expanded="true" :aria-controls="listId" :aria-activedescendant="selected ? optionId(selected) : undefined" :aria-label="t('palette.label')" :placeholder="t('palette.placeholder')" @keydown="onKeydown" />
    </label>
    <div :id="listId" ref="list" class="list" role="listbox" :aria-label="t('palette.label')">
      <div v-for="group in groups" :key="group.id" role="group" :aria-label="t(`palette.${group.id}`, { name: workspace.activeServer?.name ?? '' })">
        <div class="head" aria-hidden="true">{{ t(`palette.${group.id}`, { name: workspace.activeServer?.name ?? "" }) }}</div>
        <div v-for="entry in group.entries" :id="optionId(entry)" :key="entry.key" :class="['entry', { selected: entry === selected }]" role="option" :data-palette="entry.key" :aria-selected="entry === selected" :aria-disabled="!selectable(entry)" @click="run(entry)" @pointermove="selectedKey = entry.key">
          <AppIcon :name="entry.icon" />
          <span class="label">{{ label(entry) }}</span>
          <span class="hint">{{ hint(entry) }}</span>
        </div>
      </div>
      <p v-if="!groups.length" class="empty" role="status">{{ t("palette.empty") }} <template v-if="unknown">{{ t("inventory.unknown", { count: unknown }, unknown) }}</template></p>
    </div>
    <div class="keys">{{ t("palette.hint") }}</div>
  </ModalDialog>
</template>

<style scoped>
@layer components {
  .command-palette {
    margin-top: min(12vh, 90px);
  }

  .field {
    display: flex;
    flex: none;
    align-items: center;
    gap: 12px;
    padding: 0 16px;
    border-bottom: 1px solid var(--line);
    color: var(--muted);

    input {
      flex: 1;
      min-width: 0;
      height: 48px;
      border: 0;
      outline: none;
      background: none;
      color: var(--text);
      font-size: 15px;
    }
  }

  .list {
    flex: 1;
    min-height: 0;
    max-height: 420px;
    padding: 8px;
    overflow-y: auto;
    scrollbar-color: var(--line-strong) transparent;
  }

  .head {
    padding: 6px 12px 4px;
    color: var(--muted);
    font-size: 13px;
  }

  .entry {
    display: flex;
    align-items: center;
    gap: 12px;
    min-height: 36px;
    padding: 0 12px;
    border-radius: 6px;
    cursor: pointer;

    &.selected {
      background: var(--sel);
    }

    &[aria-disabled="true"] {
      color: var(--muted);
      cursor: not-allowed;
    }
  }

  .label {
    flex: 1;
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  .hint {
    overflow: hidden;
    color: var(--muted);
    font-size: 13px;
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  .empty {
    padding: 20px 12px;
    color: var(--muted);
  }

  .keys {
    flex: none;
    padding: 8px 20px;
    border-top: 1px solid var(--line);
    color: var(--muted);
    font-size: 13px;
  }
}
</style>
