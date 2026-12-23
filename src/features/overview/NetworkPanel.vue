<!-- Сетевые интерфейсы с адресами. Имена и адреса показаны как есть, обычным текстом. -->
<script setup lang="ts">
import { useI18n } from "vue-i18n";
import type { OverviewInterface } from "@/shared/api/models";
import PanelBox from "@/shared/ui/PanelBox.vue";

defineProps<{
  interfaces: readonly OverviewInterface[];
  /** На сервере есть чем посмотреть порты: ссылка на раздел имеет смысл. */
  portsAvailable: boolean;
}>();
const emit = defineEmits<{
  /** Пользователь просит раздел «Порты»; его открывает каркас. */
  ports: [];
}>();
const { t } = useI18n();
</script>

<template>
  <PanelBox :title="t('overview.network.title')" data-overview="network">
    <template v-if="portsAvailable" #actions>
      <button type="button" class="link" data-overview="open-ports" @click="emit('ports')">{{ t("overview.network.ports") }}</button>
    </template>
    <ul v-if="interfaces.length" class="rows">
      <li v-for="(item, index) in interfaces" :key="item.name ?? index">
        <span :class="['name', { unnamed: item.name === null }]">{{ item.name ?? t("overview.network.unnamed") }}</span>
        <span class="addresses">
          <code v-for="address in item.addresses" :key="address">{{ address }}</code>
        </span>
      </li>
    </ul>
    <p v-else class="empty">{{ t("overview.network.empty") }}</p>
  </PanelBox>
</template>

<style scoped>
@layer components {
  .rows {
    display: grid;
    gap: 8px;

    li {
      display: grid;
      grid-template-columns: minmax(80px, 30%) 1fr;
      gap: 12px;
    }
  }

  .name {
    font-family: var(--mono);
    overflow-wrap: anywhere;

    &.unnamed {
      color: var(--muted);
      font-family: var(--font);
    }
  }

  .addresses {
    display: flex;
    flex-direction: column;
    gap: 2px;
    min-width: 0;

    code {
      font-family: var(--mono);
      font-size: 13px;
      overflow-wrap: anywhere;
    }
  }

  .empty {
    color: var(--muted);
  }

  .link {
    color: var(--acc);
    font-size: 13px;
    cursor: pointer;

    &:hover {
      text-decoration: underline;
    }
  }
}
</style>
