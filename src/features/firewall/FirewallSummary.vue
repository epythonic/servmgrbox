<!--
  Главное о файрволе над списком правил: включён ли он, открыт ли порт
  SSH-соединения, что с портами без правил и чего этот экран не показывает.
-->
<script setup lang="ts">
import { computed } from "vue";
import { useI18n } from "vue-i18n";
import type { Firewall } from "@/shared/api/models";
import { providerName, summaryNotes } from "./rules";

const { firewall, docker } = defineProps<{
  firewall: Firewall;
  /** На сервере есть Docker: порты контейнеров правилами не закрываются. */
  docker: boolean;
}>();
const { t } = useI18n();
const notes = computed(() => summaryNotes(firewall, docker));
</script>

<template>
  <section class="summary" data-firewall="summary">
    <p :class="['status', { off: !firewall.enabled }]" role="status" data-firewall="status">
      <strong>{{ t(firewall.enabled ? "firewall.status.on" : "firewall.status.off", { name: providerName(firewall.provider) }) }}</strong>
    </p>
    <ul>
      <li v-for="note in notes" :key="note.id" :class="{ warn: note.warn }" :data-firewall-note="note.id">{{ note.text }}</li>
    </ul>
  </section>
</template>

<style scoped>
@layer components {
  .summary {
    display: flex;
    flex: 0 1 auto;
    flex-direction: column;
    gap: 6px;
    /* В низком окне видны хотя бы состояние и порт SSH; остальное прокручивается. */
    min-height: 90px;
    padding: 10px 12px;
    overflow: auto;
    border: 1px solid var(--line);
    border-radius: 8px;
    background: var(--panel);
    overflow-wrap: anywhere;
  }

  .status {
    color: var(--acc);

    &.off {
      color: var(--warn);
    }

    & strong {
      font-weight: 600;
    }
  }

  ul {
    display: flex;
    flex-direction: column;
    gap: 4px;
    margin: 0;
    padding: 0;
    list-style: none;
  }

  li {
    color: var(--muted);

    &.warn {
      color: var(--warn);
    }
  }
}
</style>
