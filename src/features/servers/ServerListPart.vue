<!-- Часть показа файла: заголовок с числом и серверы под ним. Имена и адреса пришли из файла и остаются текстом. -->
<script setup lang="ts" generic="T extends ListServer">
import type { ListServer } from "@/shared/api/models";

const { rows, note = () => "" } = defineProps<{
  title: string;
  rows: readonly T[];
  /** Что сказать о сервере кроме адреса; пусто, если нечего. */
  note?: (server: T) => string;
}>();
</script>

<template>
  <section class="part">
    <h3>{{ title }}</h3>
    <ul>
      <!-- Одинаковые имена и адреса в файле возможны, поэтому ключ — место. -->
      <li v-for="(server, place) in rows" :key="place">
        <strong>{{ server.name }}</strong>
        <span class="address">{{ server.username }}@{{ server.host }}<template v-if="server.port !== 22">:{{ server.port }}</template></span>
        <span v-if="note(server)" class="note">{{ note(server) }}</span>
      </li>
    </ul>
  </section>
</template>

<style scoped>
@layer components {
  .part {
    display: flex;
    flex-direction: column;
    gap: 6px;
  }

  h3 {
    font-size: 14px;
    font-weight: 600;
  }

  ul {
    border: 1px solid var(--line);
    border-radius: 6px;
  }

  li {
    display: flex;
    flex-wrap: wrap;
    gap: 2px 10px;
    padding: 6px 12px;
    overflow-wrap: anywhere;

    & + li {
      border-top: 1px solid var(--line);
    }

    & strong {
      font-weight: 600;
    }
  }

  .address {
    color: var(--muted);
    font: 13px var(--mono);
  }

  .note {
    flex-basis: 100%;
    font-size: 13px;
  }
}
</style>
