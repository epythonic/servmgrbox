<!--
  Одна часть описи: что прочитано, когда и чего в ней нет. Тексты сервера
  показаны только текстом.
-->
<script setup lang="ts">
import { computed } from "vue";
import { useI18n } from "vue-i18n";
import type { InventoryPart, InventoryRecord } from "@/shared/api/models";
import { useFormatters } from "@/shared/i18n/format";

const { part, record = undefined, routed = [] } = defineProps<{
  part: InventoryPart;
  /** Нет, если эту часть ни разу не пробовали прочитать. */
  record?: InventoryRecord;
  /**
   * Для сайтов: имена из правил Traefik и контейнеры, которым они достались; `asOf` —
   * время, если оно не то же, что у раздела. `null` — контейнеры не прочитаны.
   */
  routed?: readonly { name: string; container: string; asOf: number | null }[] | null;
}>();
const { t } = useI18n();
const format = useFormatters();

/** Строка списка: главное и пояснение. */
interface Row {
  text: string;
  detail: string;
}

/** Соединяет известное, пропуская пустое. */
const joined = (...words: (string | null | undefined)[]): string => words.filter(Boolean).join(" · ");

const rows = computed<Row[]>(() => {
  const routes = (routed ?? []).map(({ name, container, asOf }) => ({ text: name, detail: joined("Traefik", container, asOf === null ? null : t("inventory.asOf", { time: format.dateTime(asOf) })) }));
  const content = record?.content;
  switch (content?.part) {
    case "system": return [{ text: content.distro ?? t("inventory.unknownSystem"), detail: content.architecture ?? "" }];
    case "containers": return (content.items ?? []).map(({ name, image, state, project }) => ({ text: name, detail: joined(image, t(`containers.state.${state}`), project && t("inventory.project", { name: project })) }));
    case "services": return (content.items ?? []).map(({ name, active }) => ({ text: name, detail: t(`services.active.${active}`) }));
    case "ports": return content.items.map(({ port, protocol, address, program, unit, engine, programReadAt }) => ({
      text: `${port}/${protocol}`,
      detail: joined(address, program, unit === program ? null : unit, engine && t("inventory.inContainer"), programReadAt !== null && t("inventory.programAsOf", { time: format.dateTime(programReadAt) }) || null, !program && !unit && !engine ? t("inventory.unknownOwner") : null),
    }));
    case "sites": return [
      ...content.items.map(({ name, server }) => ({ text: name, detail: server === "nginx" ? "nginx" : "Apache" })),
      ...routes,
    ];
    default: return routes;
  }
});

/** Что сказать вместо пустого списка: «нет» — только когда это прочитано. */
const empty = computed(() => {
  const content = record?.content;
  if (!content || rows.value.length) return "";
  if (content.part === "containers") return t(content.items ? "inventory.empty.containers" : "inventory.absent.containers");
  if (content.part === "services") return t(content.items ? "inventory.empty.services" : "inventory.absent.services");
  if (content.part === "ports") return t("inventory.empty.ports");
  return t(routed ? "inventory.empty.sites" : "inventory.empty.ownSites");
});

/** Чего в показанном не хватает. */
const gaps = computed(() => {
  const content = record?.content;
  if (!content) return [];
  const unread = content.part === "sites" ? content.unreadFiles : 0;
  return [
    ...(unread ? [t("inventory.unreadFiles", { count: unread }, unread)] : []),
    ...(content.part === "sites" && !routed ? [t("inventory.routesUnread")] : []),
    ...(!record.complete && !unread ? [t("inventory.cut")] : []),
  ];
});
</script>

<template>
  <section class="inventory-part" :data-inventory-part="part">
    <header>
      <h3>{{ t(`inventory.part.${part}`) }}</h3>
      <span v-if="record?.readAt" class="muted" data-inventory="read-at">{{ t(record.asRoot ? "inventory.readAsRoot" : "inventory.read", { time: format.dateTime(record.readAt) }) }}</span>
    </header>
    <p v-if="record?.failure" class="failure" data-inventory="failure">
      {{ t(`inventory.gap.${record.failure.gap}`) }}
      <span class="muted">{{ format.dateTime(record.failure.at) }}</span>
      <code v-if="record.failure.detail">{{ record.failure.detail }}</code>
    </p>
    <p v-if="!record" class="muted" data-inventory="never">{{ t("inventory.never") }}</p>
    <p v-if="empty" class="muted" data-inventory="empty">{{ empty }}</p>
    <ul v-if="rows.length">
      <li v-for="(row, index) in rows" :key="index"><span class="text">{{ row.text }}</span><span v-if="row.detail" class="muted">{{ row.detail }}</span></li>
    </ul>
    <p v-for="gap in gaps" :key="gap" class="muted" data-inventory="gap">{{ gap }}</p>
    <p v-if="part === 'sites'" class="muted" data-inventory="sources">{{ t("inventory.sources") }}</p>
  </section>
</template>

<style scoped>
@layer components {
  .inventory-part {
    display: flex;
    flex-direction: column;
    gap: 6px;
    min-width: 0;
    overflow-wrap: anywhere;
  }

  header {
    display: flex;
    flex-wrap: wrap;
    align-items: baseline;
    gap: 2px 10px;
  }

  h3 {
    font-size: 14px;
    font-weight: 600;
  }

  ul {
    max-height: 260px;
    border: 1px solid var(--line);
    border-radius: 6px;
    overflow-y: auto;
    scrollbar-color: var(--line-strong) transparent;
  }

  li {
    display: flex;
    flex-wrap: wrap;
    gap: 0 12px;
    padding: 5px 10px;

    & + li {
      border-top: 1px solid var(--line);
    }
  }

  .text {
    font-family: var(--mono);
    font-size: 13px;
    user-select: text;
  }

  .muted {
    color: var(--muted);
    font-size: 13px;
  }

  .failure {
    padding: 6px 10px;
    border-radius: 6px;
    background: var(--warn-soft);

    & code {
      display: block;
      font: 12px var(--mono);
      user-select: text;
    }
  }
}
</style>
