<!--
  Главное о портах над списком: сколько их, сколько доступны не одному серверу и
  сколько соединений. Дойдёт ли до порта запрос из сети, решает ещё и файрвол:
  об этом сказано, и туда ведёт ссылка.
-->
<script setup lang="ts">
import { computed } from "vue";
import { useI18n } from "vue-i18n";
import type { SocketList } from "@/shared/api/models";
import { useFormatters } from "@/shared/i18n/format";
import AppButton from "@/shared/ui/AppButton.vue";
import { isWide, type PortRow } from "./sockets";

const { rows, list } = defineProps<{ rows: readonly PortRow[]; list: SocketList }>();
const emit = defineEmits<{ firewall: [] }>();
const { t } = useI18n();
const format = useFormatters();

const wide = computed(() => rows.filter(isWide).length);
const incoming = computed(() => rows.reduce((sum, { total }) => sum + total.active, 0));
const headline = computed(() => t("sockets.summary.ports", { count: format.number(rows.length) }, rows.length));
const connections = computed(() => t("sockets.summary.connections", { incoming: format.number(incoming.value), outgoing: format.number(list.outgoingTotal.active) }));
</script>

<template>
  <section class="summary" data-sockets="summary">
    <div class="words">
      <p role="status" data-sockets="headline"><strong>{{ headline }}</strong><span v-if="rows.length" class="muted">, {{ wide ? t("sockets.summary.wide", { count: format.number(wide) }, wide) : t("sockets.summary.noneWide") }}</span></p>
      <p class="muted" data-sockets="totals">{{ connections }}</p>
      <p v-if="wide" class="muted" data-sockets="firewall-note">{{ t("sockets.summary.firewall") }}</p>
    </div>
    <AppButton icon="shield" data-sockets="open-firewall" @click="emit('firewall')">{{ t("sections.firewall") }}</AppButton>
  </section>
</template>

<style scoped>
@layer components {
  .summary {
    display: flex;
    flex: none;
    flex-wrap: wrap;
    align-items: center;
    gap: 8px 16px;
    padding: 10px 12px;
    border: 1px solid var(--line);
    border-radius: 8px;
    background: var(--panel);
  }

  .words {
    display: flex;
    flex: 1 1 260px;
    flex-direction: column;
    gap: 4px;
    min-width: 0;
    overflow-wrap: anywhere;
  }

  strong {
    font-weight: 600;
  }

  .muted {
    color: var(--muted);
  }
}
</style>
