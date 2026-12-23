<!--
  Сведения о машине и о том, что на ней есть из нужного разделам. Имя хоста,
  система и модель процессора показаны как есть, обычным текстом. Чего сервер
  не сообщил, о том сказано «нет данных».
-->
<script setup lang="ts">
import { computed } from "vue";
import { useI18n } from "vue-i18n";
import type { ServerCapabilities, ServerOverview } from "@/shared/api/models";
import AppIcon from "@/shared/ui/AppIcon.vue";
import PanelBox from "@/shared/ui/PanelBox.vue";

const { overview, capabilities } = defineProps<{
  overview: ServerOverview;
  /** Что есть на сервере; известно с момента подключения. */
  capabilities: ServerCapabilities | null;
}>();
const { t } = useI18n();

const details = computed(() => [
  { key: "hostname", label: t("overview.machine.hostname"), value: overview.hostname },
  { key: "os", label: t("overview.machine.os"), value: overview.os },
  { key: "kernel", label: t("overview.machine.kernel"), value: overview.kernel },
  { key: "architecture", label: t("overview.machine.architecture"), value: overview.architecture },
  { key: "cpuModel", label: t("overview.machine.cpuModel"), value: overview.cpu.model },
]);

/** Что есть на сервере: название и чем оно представлено; `null` — этого нет. */
const facts = computed(() => {
  if (!capabilities) return [];
  const present = t("overview.machine.present");
  const containers = [capabilities.docker ? "Docker" : "", capabilities.podman ? "Podman" : ""].filter(Boolean).join(", ");
  return [
    { key: "systemd", label: t("overview.machine.systemd"), value: capabilities.systemd ? present : null },
    { key: "cron", label: t("overview.machine.cron"), value: capabilities.cron ? present : null },
    { key: "packages", label: t("overview.machine.packages"), value: capabilities.packageManager },
    { key: "containers", label: t("overview.machine.containers"), value: containers || null },
    { key: "ports", label: t("overview.machine.ports"), value: capabilities.networkTool },
    { key: "journal", label: t("overview.machine.journal"), value: capabilities.journalctl ? "journalctl" : capabilities.logread ? "logread" : null },
    { key: "rights", label: t("overview.machine.rights"), value: capabilities.root ? t("overview.machine.root") : capabilities.sudo ? t("overview.machine.sudo") : null },
  ];
});
</script>

<template>
  <PanelBox :title="t('overview.machine.title')" data-overview="machine">
    <dl class="details">
      <div v-for="row in details" :key="row.key">
        <dt>{{ row.label }}</dt>
        <dd :class="{ empty: row.value === null }" :data-overview="row.key">{{ row.value ?? t("overview.noData") }}</dd>
      </div>
    </dl>
    <template v-if="facts.length">
      <h3>{{ t("overview.machine.has") }}</h3>
      <ul class="facts">
        <li v-for="fact in facts" :key="fact.key" :class="{ absent: fact.value === null }" :data-overview-fact="fact.key">
          <AppIcon :name="fact.value === null ? 'minus' : 'check'" :size="14" />
          <span>{{ fact.label }}</span>
          <strong>{{ fact.value ?? t("overview.machine.absent") }}</strong>
        </li>
      </ul>
    </template>
  </PanelBox>
</template>

<style scoped>
@layer components {
  .details {
    display: grid;
    gap: 6px;
    margin: 0;

    div {
      display: grid;
      grid-template-columns: minmax(110px, 34%) 1fr;
      gap: 12px;
    }

    dt {
      color: var(--muted);
    }

    dd {
      margin: 0;
      overflow-wrap: anywhere;

      &.empty {
        color: var(--muted);
      }
    }
  }

  h3 {
    margin-top: 4px;
    color: var(--muted);
    font-size: 13px;
    font-weight: 500;
  }

  .facts {
    display: grid;
    grid-template-columns: repeat(auto-fill, minmax(200px, 1fr));
    gap: 6px 16px;

    li {
      display: flex;
      align-items: center;
      gap: 6px;
      min-width: 0;
      color: var(--acc);

      span {
        color: var(--text);
      }

      strong {
        margin-left: auto;
        color: var(--muted);
        font-weight: 400;
        overflow-wrap: anywhere;
        text-align: right;
      }

      &.absent {
        color: var(--muted);

        span {
          color: var(--muted);
        }
      }
    }
  }
}
</style>
