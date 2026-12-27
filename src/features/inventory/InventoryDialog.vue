<!--
  Опись одного сервера вместе с его карточкой. Открывается без подключения:
  показано последнее известное. От root читает только по кнопке и только у
  подключённого сервера.
-->
<script setup lang="ts">
import { computed, onBeforeUnmount, ref, shallowRef } from "vue";
import { useI18n } from "vue-i18n";
import type { ServerCard, ServerProfile } from "@/shared/api/models";
import { isConnected } from "@/shared/api/sessions";
import { useFormatters } from "@/shared/i18n/format";
import { failureParagraphs } from "@/shared/lib/connection-failure";
import { holdNavigation } from "@/shared/lib/navigation-lock";
import { OperationCancelledError } from "@/shared/lib/operation-queue";
import AppButton from "@/shared/ui/AppButton.vue";
import ModalDialog from "@/shared/ui/ModalDialog.vue";
import InventoryPartView from "./InventoryPartView.vue";
import { missLines, type NameOf } from "./miss-text";
import { inventoryParts, partsForRoot } from "./search";
import { useInventory } from "./store";
import { missOf } from "./sweep";

const { server, nameOf } = defineProps<{ server: ServerProfile; nameOf: NameOf }>();
const emit = defineEmits<{ close: []; edit: [] }>();
const { t } = useI18n();
const format = useFormatters();
const inventory = useInventory();
const records = computed(() => inventory.recordsOf(server.id));
const connected = computed(() => isConnected(server.id));
const forRoot = computed(() => partsForRoot(records.value));
/** Последний обход не обновил этот сервер: когда и почему. */
const missed = computed(() => {
  const visit = inventory.visitOf(server.id);
  const miss = visit && missOf(visit.outcome);
  return miss ? { at: visit.at, lines: missLines(miss, server.id, nameOf) } : null;
});
onBeforeUnmount(holdNavigation());
const reading = ref(false);
/** Почему чтение от root не началось. */
const problem = shallowRef<string[]>([]);

/** Поля карточки: заполненные и место копий, о котором важно знать, что оно не указано. */
const card = computed(() => {
  const { responsible, hosting, backupPlace, backupCheckedOn, caution } = server.card;
  const missing = t("inventory.notSet");
  const rows: { key: keyof ServerCard; value: string }[] = [
    { key: "responsible", value: responsible },
    { key: "hosting", value: hosting },
    { key: "backupPlace", value: backupPlace || missing },
    { key: "backupCheckedOn", value: backupCheckedOn ? format.day(backupCheckedOn) : missing },
    { key: "caution", value: caution },
  ];
  return rows.filter(({ value }) => value !== "");
});

/**
 * Имена сайтов, которые Traefik отдаёт контейнерам; `null` — контейнеры ни разу не
 * прочитаны. Если в последний раз их прочитать не удалось, у имён своё время.
 */
const routed = computed(() => {
  const record = records.value.find(({ part }) => part === "containers");
  if (record?.content?.part !== "containers") return null;
  const asOf = record.failure ? record.readAt : null;
  return (record.content.items ?? []).flatMap(({ name: container, sites }) => sites.map((name) => ({ name, container, asOf })));
});

/** Дочитывает от root то, чего без него не видно. */
async function readAsRoot(): Promise<void> {
  reading.value = true;
  problem.value = [];
  try {
    for (const part of forRoot.value) await inventory.read(server.id, part, true);
  } catch (error) {
    if (!(error instanceof OperationCancelledError)) problem.value = failureParagraphs(error);
  } finally {
    reading.value = false;
  }
}
</script>

<template>
  <ModalDialog class="inventory-dialog" :label="t('inventory.title', { name: server.name })" data-inventory="dialog" @close="emit('close')">
    <header>
      <h2>{{ t("inventory.title", { name: server.name }) }}</h2>
      <AppButton variant="quiet" icon="close" :label="t('inventory.close')" data-inventory="close" @click="emit('close')" />
    </header>
    <div class="content">
      <section class="card" data-inventory="card">
        <div class="head">
          <h3>{{ t("servers.card.title") }}</h3>
          <AppButton variant="quiet" icon="edit" data-inventory="edit" @click="emit('edit')">{{ t("inventory.edit") }}</AppButton>
        </div>
        <dl>
          <template v-for="{ key, value } in card" :key="key">
            <dt>{{ t(`servers.card.${key}`) }}</dt>
            <dd :data-inventory-card="key">{{ value }}</dd>
          </template>
        </dl>
      </section>
      <p v-if="!connected" class="note" data-inventory="past">{{ t("inventory.past") }}</p>
      <div v-else-if="forRoot.length" class="root">
        <p class="note">{{ t("inventory.rootHint") }}</p>
        <AppButton icon="shield" :disabled="reading" data-inventory="as-root" @click="readAsRoot">{{ t("inventory.asRoot") }}</AppButton>
      </div>
      <div v-if="missed" class="missed" data-inventory="missed">
        <p>{{ t("inventory.sweep.missedAt", { time: format.dateTime(missed.at) }) }}</p>
        <p v-for="(line, index) in missed.lines" :key="index">{{ line }}</p>
      </div>
      <p v-for="line in problem" :key="line" class="problem" role="alert">{{ line }}</p>
      <InventoryPartView v-for="part in inventoryParts" :key="part" :part="part" :record="records.find((record) => record.part === part)" :routed="part === 'sites' ? routed : []" />
    </div>
  </ModalDialog>
</template>

<style scoped>
@layer components {
  .missed {
    padding: 8px 12px;
    border-radius: 6px;
    background: var(--warn-soft);
    overflow-wrap: anywhere;
  }

  .inventory-dialog {
    width: min(720px, calc(100vw - 32px));
  }

  header {
    display: flex;
    flex: none;
    align-items: center;
    justify-content: space-between;
    gap: 12px;
    padding: 12px 12px 12px 20px;
    border-bottom: 1px solid var(--line);
  }

  h2 {
    min-width: 0;
    overflow-wrap: anywhere;
    font-size: 17px;
    font-weight: 600;
  }

  h3 {
    font-size: 14px;
    font-weight: 600;
  }

  .content {
    display: flex;
    flex-direction: column;
    gap: 20px;
    min-height: 0;
    padding: 20px;
    overflow-y: auto;
    scrollbar-color: var(--line-strong) transparent;

    /* Прокручивается окно, а не сжимаются части. */
    & > * {
      flex: none;
    }
  }

  .head {
    display: flex;
    align-items: center;
    justify-content: space-between;
  }

  dl {
    display: grid;
    grid-template-columns: minmax(0, 200px) minmax(0, 1fr);
    gap: 4px 16px;
  }

  dt {
    color: var(--muted);
  }

  dd {
    margin: 0;
    overflow-wrap: anywhere;
    white-space: pre-wrap;
    user-select: text;
  }

  .root {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 8px 16px;

    & p {
      flex: 1 1 280px;
    }
  }

  .note {
    color: var(--muted);
  }

  .problem {
    color: var(--err);
    overflow-wrap: anywhere;
  }
}
</style>
