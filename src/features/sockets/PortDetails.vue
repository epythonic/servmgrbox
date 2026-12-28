<!-- Выбранный порт: адреса, программа, служба, контейнер и кто подключён. -->
<script setup lang="ts">
import { computed } from "vue";
import { useI18n } from "vue-i18n";
import { useFormatters } from "@/shared/i18n/format";
import type { SectionId, SectionTarget } from "@/shared/sections";
import AppButton from "@/shared/ui/AppButton.vue";
import PeerTable from "./PeerTable.vue";
import { allOf, isWide, portTitle, reachableAddress, scopeText, serviceOf, unlisted, type PortRow } from "./sockets";

const { row, sshPort, programsAt, canOpenServices, canOpenContainers } = defineProps<{
  row: PortRow;
  /** Порт, через который подключено приложение. */
  sshPort: number | null;
  /** Когда программы последний раз прочитаны от root. */
  programsAt: number | null;
  /** Есть ли на сервере эти разделы. */
  canOpenServices: boolean;
  canOpenContainers: boolean;
}>();
const emit = defineEmits<{ open: [section: SectionId, target?: SectionTarget]; clear: [] }>();
const { t } = useI18n();
const format = useFormatters();

const service = computed(() => serviceOf(row));
const address = computed(() => reachableAddress(row));
const own = computed(() => row.protocol === "tcp" && row.port === sshPort);
/** Программы с числом процессов или причина, почему их нет. */
const programs = computed(() => {
  if (row.gap) return t(`sockets.programGap.${row.gap}`);
  const names = row.programs.map(({ name, processes }) => (processes > 1 ? t("sockets.details.processes", { name, count: format.number(processes) }, processes) : name)).join(", ");
  return programsAt === null || !row.readAsRoot ? names : `${names} ${t("sockets.details.readAt", { time: format.time(programsAt) })}`;
});
/** Единицы systemd: сокет ждёт подключений вместо службы, служба пользователя живёт в его сеансе. */
const units = computed(() => row.units.map(({ name, user }) => {
  if (user) return t("sockets.details.userUnit", { unit: name });
  return name.endsWith(".socket") ? t("sockets.details.socketUnit", { unit: name }) : name;
}).join(", "));
/** Куда ведёт порт контейнера. */
const container = computed(() => {
  if (!row.container) return "";
  const engine = row.container.engine === "docker" ? "Docker" : "Podman";
  if (row.container.port !== null) return t("sockets.details.containerPort", { engine, port: String(row.container.port) });
  return row.container.id ? t("sockets.details.containerId", { engine, id: row.container.id }) : t("sockets.details.container", { engine });
});
const connections = computed(() => {
  const { active, opening, closing, addresses } = row.total;
  if (!allOf(row.total)) return t("sockets.details.noConnections");
  const parts = [t("sockets.details.active", { count: format.number(active) }, active)];
  if (opening) parts.push(t("sockets.details.opening", { count: format.number(opening) }));
  if (closing) parts.push(t("sockets.details.closing", { count: format.number(closing) }));
  return `${parts.join(", ")}; ${t(row.addressesAtMost ? "sockets.details.addressesAtMost" : "sockets.details.addresses", { count: format.number(addresses) }, addresses)}`;
});
const facts = computed(() => [
  { id: "scope", label: t("sockets.columns.scope"), value: isWide(row) ? scopeText(row) : t("sockets.details.loopback") },
  { id: "addresses", label: t("sockets.details.listens"), value: row.listeners.map(({ address }) => address).join(", ") },
  { id: "program", label: t("sockets.details.program"), value: programs.value },
  { id: "unit", label: t("sockets.details.unit"), value: units.value },
  { id: "container", label: t("sockets.details.containerLabel"), value: container.value },
  { id: "owner", label: t("sockets.columns.owner"), value: row.owners.join(", ") },
  { id: "connections", label: t("sockets.columns.connections"), value: connections.value },
].filter(({ value }) => value));
</script>

<template>
  <div class="selection" data-sockets="selection">
    <div class="line" role="toolbar" :aria-label="t('sockets.details.selected', { port: portTitle(row) })">
      <strong class="name" data-sockets="selected">{{ portTitle(row) }}</strong>
      <AppButton v-if="service && canOpenServices" icon="services" data-sockets="open-service" @click="emit('open', 'services', { kind: 'services', query: service })">{{ t("sockets.details.openService") }}</AppButton>
      <AppButton v-if="row.container && canOpenContainers" icon="container" data-sockets="open-container" @click="emit('open', 'containers', { kind: 'containers', query: row.container.id ?? `:${row.port}` })">{{ t("sockets.details.openContainer") }}</AppButton>
      <AppButton v-if="address" icon="tunnel" data-sockets="open-tunnel" @click="emit('open', 'tunnels', { kind: 'tunnel', host: address, port: row.port })">{{ t("sockets.details.openTunnel") }}</AppButton>
      <AppButton variant="quiet" icon="close" :label="t('sockets.details.clear')" data-sockets="clear" @click="emit('clear')" />
    </div>
    <p v-if="own" data-sockets="own-note">{{ t("sockets.details.own") }}</p>
    <dl class="facts" data-sockets="facts">
      <template v-for="fact in facts" :key="fact.id">
        <dt>{{ fact.label }}</dt>
        <dd :data-sockets-fact="fact.id">{{ fact.value }}</dd>
      </template>
    </dl>
    <PeerTable v-if="row.peers.length" class="peers" :peers="row.peers" :rest="unlisted(row.total, row.peers)" />
  </div>
</template>

<style scoped>
@layer components {
  .selection {
    display: flex;
    flex: 1;
    flex-direction: column;
    gap: 6px;
    align-self: stretch;
    min-width: 0;
    max-height: 44vh;
    padding: 8px 12px;
    overflow: auto;
    border: 1px solid var(--line);
    border-radius: 8px;
    background: var(--sel);
    overflow-wrap: anywhere;
  }

  .line {
    display: flex;
    flex: none;
    flex-wrap: wrap;
    align-items: center;
    gap: 8px;
    min-width: 0;
  }

  .name {
    flex: 1 1 80px;
    min-width: 0;
    font-weight: 600;
  }

  .facts {
    display: grid;
    flex: none;
    grid-template-columns: max-content minmax(0, 1fr);
    gap: 4px 12px;
    margin: 0;

    & dt {
      color: var(--muted);
    }

    & dd {
      margin: 0;
      user-select: text;
    }
  }

  .peers {
    flex: none;
  }
}
</style>
