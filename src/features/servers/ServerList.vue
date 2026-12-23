<!-- Список сохранённых серверов. Показан, когда вкладок нет или нажат «+». Формы и вопросы пока открывает старый код. -->
<script setup lang="ts">
import { computed, ref } from "vue";
import { useI18n } from "vue-i18n";
import { legacy, useLegacy } from "@/legacy/bridge";
import { isConnected } from "@/shared/api/sessions";
import AppButton from "@/shared/ui/AppButton.vue";
import AppIcon from "@/shared/ui/AppIcon.vue";
import StatusDot from "@/shared/ui/StatusDot.vue";
import { groupServers } from "./grouping";

defineProps<{ openIds: readonly string[] }>();
const emit = defineEmits<{ open: [serverId: string] }>();
const { t } = useI18n();
const query = ref("");
const servers = computed(() => legacy.value.servers);
const groups = computed(() => groupServers(servers.value, query.value));
</script>

<template>
  <section class="server-list" aria-labelledby="server-list-title">
    <header>
      <h1 id="server-list-title">{{ t("servers.title") }}</h1>
      <span v-if="servers.length" class="count">{{ t("servers.count", { count: servers.length }, servers.length) }}</span>
      <AppButton variant="primary" icon="plus" class="add" data-shell="add-server" @click="useLegacy().addServer()">{{ t("servers.add") }}</AppButton>
    </header>

    <div v-if="!servers.length" class="empty">
      <h2>{{ t("servers.emptyTitle") }}</h2>
      <p>{{ t("servers.emptyText") }}</p>
    </div>
    <template v-else>
      <label class="search">
        <AppIcon name="search" :size="16" />
        <input v-model="query" type="search" data-shell="server-search" autocomplete="off" spellcheck="false" :aria-label="t('servers.search')" :placeholder="t('servers.search')" />
      </label>
      <p v-if="!groups.length" class="not-found" role="status">{{ t("servers.notFound", { query }) }}</p>
      <section v-for="group in groups" :key="group.name" class="group">
        <h2>{{ group.name || t("servers.ungrouped") }}</h2>
        <ul>
          <li v-for="server in group.servers" :key="server.id" :data-server="server.id">
            <button type="button" class="open" :data-server-open="server.id" @click="emit('open', server.id)">
              <StatusDot :connected="isConnected(server.id)" />
              <span class="name">
                <strong>{{ server.name }}</strong>
                <AppIcon v-if="server.favorite" name="star" :size="14" />
                <span v-if="server.favorite" class="visually-hidden">{{ t("servers.favorite") }}</span>
              </span>
              <span class="address">{{ server.username }}@{{ server.host }}<template v-if="server.port !== 22">:{{ server.port }}</template></span>
              <span class="tags">
                <span v-for="tag in server.tags" :key="tag" class="tag">{{ tag }}</span>
                <span v-if="openIds.includes(server.id)" class="tag open-tag">{{ t("servers.open") }}</span>
              </span>
            </button>
            <AppButton variant="quiet" icon="edit" data-server-action="edit" :label="t('servers.edit', { name: server.name })" @click="useLegacy().editServer(server.id)" />
            <AppButton variant="quiet" icon="copy" data-server-action="duplicate" :label="t('servers.duplicate', { name: server.name })" @click="useLegacy().duplicateServer(server.id)" />
            <AppButton variant="quiet" icon="trash" data-server-action="delete" :label="t('servers.delete', { name: server.name })" @click="useLegacy().deleteServer(server.id)" />
          </li>
        </ul>
      </section>
    </template>
  </section>
</template>

<style scoped>
@layer components {
  .server-list {
    display: flex;
    flex-direction: column;
    gap: 18px;
    width: min(980px, 100%);
    margin: 0 auto;
    padding: 28px;
  }

  header {
    display: flex;
    flex-wrap: wrap;
    align-items: baseline;
    gap: 6px 14px;
  }

  h1 {
    font-size: 24px;
    font-weight: 600;
  }

  h2 {
    font-size: 13px;
    font-weight: 600;
  }

  .count {
    color: var(--muted);
  }

  .add {
    margin-left: auto;
  }

  .search {
    display: flex;
    align-items: center;
    gap: 10px;
    height: 36px;
    padding: 0 12px;
    border: 1px solid var(--line);
    border-radius: 6px;
    background: var(--panel);
    color: var(--muted);

    &:focus-within {
      border-color: var(--acc);
      box-shadow: 0 0 0 1px var(--acc);
    }

    input {
      flex: 1;
      min-width: 0;
      border: 0;
      outline: none;
      background: none;
      color: var(--text);
    }
  }

  .group {
    display: flex;
    flex-direction: column;
    gap: 8px;

    h2 {
      color: var(--muted);
    }
  }

  ul {
    border: 1px solid var(--line);
    border-radius: 8px;
    background: var(--panel);
  }

  li {
    display: flex;
    align-items: center;
    gap: 2px;
    padding-right: 8px;

    & + li {
      border-top: 1px solid var(--line);
    }

    &:hover {
      background: var(--hover);
    }
  }

  .open {
    display: grid;
    flex: 1;
    grid-template-columns: 8px minmax(0, 3fr) minmax(0, 4fr) minmax(0, 4fr);
    align-items: center;
    gap: 14px;
    min-width: 0;
    min-height: 48px;
    padding: 6px 14px 6px 16px;
    border-radius: 8px;
  }

  .name {
    display: flex;
    align-items: center;
    gap: 6px;
    min-width: 0;

    strong {
      overflow: hidden;
      font-weight: 600;
      text-overflow: ellipsis;
      white-space: nowrap;
    }

    :deep(.app-icon) {
      color: var(--warn);
    }
  }

  .address {
    overflow: hidden;
    color: var(--muted);
    font: 13px var(--mono);
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  .tags {
    display: flex;
    flex-wrap: wrap;
    justify-content: flex-end;
    gap: 4px;
  }

  .tag {
    padding: 1px 8px;
    border-radius: 10px;
    background: var(--raise);
    font-size: 13px;
  }

  .open-tag {
    background: var(--sel);
  }

  .empty {
    display: flex;
    flex-direction: column;
    gap: 6px;
    padding: 28px;
    border: 1px dashed var(--line-strong);
    border-radius: 8px;

    h2 {
      font-size: 16px;
    }

    p {
      color: var(--muted);
    }
  }

  .not-found {
    color: var(--muted);
  }

  @media (max-width: 760px) {
    .server-list {
      padding: 18px 14px;
    }

    .open {
      grid-template-columns: 8px 1fr;
      gap: 2px 14px;
    }

    .address,
    .tags {
      grid-column: 2;
      justify-content: flex-start;
    }
  }
}
</style>
