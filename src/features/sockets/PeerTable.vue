<!--
  Удалённые адреса с числом соединений и их состояниями: клиенты порта или узлы,
  к которым подключается сам сервер.
-->
<script setup lang="ts">
import { useI18n } from "vue-i18n";
import type { SocketPeer } from "@/shared/api/models";
import { useFormatters } from "@/shared/i18n/format";
import { endpoint } from "./sockets";

const { rest } = defineProps<{
  peers: readonly SocketPeer[];
  /** Сколько соединений есть с адресами, которых в списке нет. */
  rest: number;
}>();
const { t } = useI18n();
const format = useFormatters();

/** Состояния словами: «действует 5, закрывается 2». */
function statesText({ states }: SocketPeer): string {
  return states.map(({ state, count }) => `${t(`sockets.states.${state}`)} ${format.number(count)}`).join(", ");
}
</script>

<template>
  <div class="scroll">
    <table class="peers" data-sockets="peers">
      <thead>
        <tr>
          <th scope="col">{{ t("sockets.columns.address") }}</th>
          <th scope="col">{{ t("sockets.columns.connections") }}</th>
          <th scope="col">{{ t("sockets.columns.states") }}</th>
        </tr>
      </thead>
      <tbody>
        <tr v-for="peer in peers" :key="`${peer.protocol} ${endpoint(peer)}`" :data-sockets-peer="endpoint(peer)">
          <th scope="row"><code>{{ endpoint(peer) }}</code> <span v-if="peer.port !== null" class="muted">{{ peer.protocol.toUpperCase() }}</span></th>
          <td>{{ format.number(peer.count) }}</td>
          <td class="muted">{{ statesText(peer) }}</td>
        </tr>
      </tbody>
    </table>
    <p v-if="rest" class="rest muted" data-sockets="rest">{{ t("sockets.list.rest", { count: format.number(rest) }, rest) }}</p>
  </div>
</template>

<style scoped>
@layer components {
  .scroll {
    min-height: 0;
    overflow: auto;
    border: 1px solid var(--line);
    border-radius: 8px;
    background: var(--panel);
  }

  .peers {
    width: 100%;
    border-spacing: 0;
    border-collapse: separate;
  }

  th,
  td {
    height: 30px;
    padding: 2px 12px;
    border-bottom: 1px solid var(--line);
    font-weight: 400;
    text-align: start;
    overflow-wrap: anywhere;
    user-select: text;
  }

  thead th {
    position: sticky;
    top: 0;
    background: var(--panel);
    color: var(--muted);
    font-size: 13px;
    white-space: nowrap;
  }

  tbody tr:last-child :is(th, td) {
    border-bottom: 0;
  }

  .rest {
    padding: 8px 12px;
    border-top: 1px solid var(--line);
  }

  .muted {
    color: var(--muted);
  }
}
</style>
