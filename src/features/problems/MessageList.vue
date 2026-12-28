<!--
  Сообщения о серверах по дням, новые впереди: что случилось, пока на это никто не
  смотрел. Показанное отмечается прочитанным, а подсветка новых держится до
  закрытия списка: иначе их не успеть отличить.
-->
<script setup lang="ts">
import { computed, ref } from "vue";
import { useI18n } from "vue-i18n";
import { useFormatters } from "@/shared/i18n/format";
import { navigationHeld } from "@/shared/lib/navigation-lock";
import { questionOpen } from "@/shared/lib/questions";
import type { ScreenId, SectionTarget } from "@/shared/sections";
import AppButton from "@/shared/ui/AppButton.vue";
import { confirmAction } from "@/shared/ui/confirm";
import MessageRow from "./MessageRow.vue";
import { useMessages } from "./message-store";
import type { Message } from "./messages";
import { placeOf } from "./rules";

const { nameOf } = defineProps<{ /** Имя сервера. */ nameOf: (serverId: string) => string }>();
const emit = defineEmits<{ open: [serverId: string, section: ScreenId | null, inside?: SectionTarget] }>();
const { t } = useI18n();
const format = useFormatters();
const messages = useMessages();

/** Сервер, сообщения которого показаны; пусто — все. */
const wanted = ref("");
/** Новые для этого открытия списка. */
const fresh = ref<ReadonlySet<string>>(new Set());

/** Серверы, о которых есть сообщения. */
const servers = computed(() => {
  const ids = new Set(messages.list.flatMap(({ serverId }) => (serverId === null ? [] : [serverId])));
  return [...ids].map((id) => ({ id, name: nameOf(id) })).sort((one, other) => one.name.localeCompare(other.name));
});
/** Выбранный сервер, пока о нём есть сообщения: удалённый не оставит список пустым. */
const chosen = computed(() => (servers.value.some(({ id }) => id === wanted.value) ? wanted.value : ""));
/** Показанные сообщения по дням. */
const days = computed(() => {
  const groups: { day: string; items: Message[] }[] = [];
  for (const message of messages.list) {
    // Сообщение обо всех серверах относится и к выбранному.
    if (chosen.value !== "" && message.serverId !== null && message.serverId !== chosen.value) continue;
    const day = format.recentDay(message.raisedAt);
    const last = groups.at(-1);
    if (last?.day === day) last.items.push(message);
    else groups.push({ day, items: [message] });
  }
  return groups;
});

/** Строку увидели. */
function see(id: string): void {
  fresh.value = new Set([...fresh.value, id]);
  messages.markSeen([id]);
}

/** Переходит туда, где решают проблему; у потери связи раздела нет. */
function follow({ id, serverId, level, fact, topic, checkedAt }: Message): void {
  if (serverId === null) return;
  messages.markSeen([id]);
  if (fact.kind === "connection" || fact.kind === "network") {
    emit("open", serverId, null);
    return;
  }
  const { section, inside } = placeOf({ key: topic, level, fact, seenAt: checkedAt });
  emit("open", serverId, section, inside);
}

/** Удаляет все сообщения после согласия. */
async function clear(): Promise<void> {
  const agreed = await confirmAction({ title: t("messages.clear.title"), text: [t("messages.clear.text")], confirmLabel: t("messages.clear.confirm"), cancelLabel: t("messages.clear.cancel") });
  if (agreed) messages.clear();
}
</script>

<template>
  <div class="message-list" data-problems="messages">
    <p v-if="!messages.list.length" class="empty" data-messages="empty">{{ t("messages.empty") }}</p>
    <template v-else>
      <div class="tools">
        <select v-if="servers.length > 1" v-model="wanted" :aria-label="t('messages.filter')" data-messages="filter">
          <option value="">{{ t("messages.allServers") }}</option>
          <option v-for="server in servers" :key="server.id" :value="server.id">{{ server.name }}</option>
        </select>
        <span class="gap" />
        <AppButton variant="quiet" data-messages="clear" @click="clear">{{ t("messages.clear.button") }}</AppButton>
      </div>
      <section v-for="{ day, items } in days" :key="day">
        <h3>{{ day }}</h3>
        <ul>
          <MessageRow
            v-for="message in items" :key="message.id" :message="message" :server-name="message.serverId === null ? '' : nameOf(message.serverId)"
            :fresh="fresh.has(message.id) || !message.seen" :blocked="questionOpen || navigationHeld" @seen="see(message.id)" @open="follow(message)"
          />
        </ul>
      </section>
      <p class="muted">{{ t("messages.kept") }}</p>
    </template>
  </div>
</template>

<style scoped>
@layer components {
  .message-list {
    display: flex;
    flex-direction: column;
    gap: 10px;
  }

  .tools {
    display: flex;
    gap: 8px;
    align-items: center;

    select {
      min-width: 0;
      max-width: 60%;
      min-height: 30px;
      padding: 3px 8px;
      border: 1px solid var(--line-strong);
      border-radius: 6px;
      background: var(--bg);
    }
  }

  .gap {
    flex: 1;
  }

  h3 {
    margin-bottom: 4px;
    color: var(--muted);
    font-size: 12px;
    font-weight: 600;
  }

  ul {
    display: flex;
    flex-direction: column;
    gap: 2px;
  }

  .empty,
  .muted {
    color: var(--muted);
  }
}
</style>
