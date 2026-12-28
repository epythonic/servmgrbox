<!--
  Окно перехода на SSH-ключ в каркасе: вопрос о работе, которую оборвёт переход, и
  подключение заново, уже по ключу. Итог говорит раздел ключей.
-->
<script setup lang="ts">
import { computed, nextTick } from "vue";
import { useI18n } from "vue-i18n";
import { useServers } from "@/features/servers/store";
import KeySwitchDialog from "@/features/ssh-keys/KeySwitchDialog.vue";
import { useKeys } from "@/features/ssh-keys/store";
import { useKeySwitch } from "@/features/ssh-keys/switch-store";
import type { ServerSaveResult } from "@/shared/api/models";
import { openSession } from "@/shared/api/sessions";
import { mayChange } from "./leaving";
import { useWorkspace } from "./workspace";

const { t } = useI18n();
const keySwitch = useKeySwitch();
const keys = useKeys();
const servers = useServers();
const workspace = useWorkspace();
/** Сервер, который переводят; удалённый с тех пор переводить некуда. */
const server = computed(() => servers.find(keySwitch.serverId));

/** Спрашивает, можно ли закрыть соединения этих серверов ради перехода. */
function leave(serverIds: readonly string[]): Promise<boolean> {
  return mayChange(serverIds, "confirmSwitch");
}

/** Вносит сервер, который входит уже по ключу `name`, и подключается к нему заново. */
async function onSwitched(result: ServerSaveResult, name: string): Promise<void> {
  // Окно держит навигацию: подключиться можно, только когда его уже нет.
  keySwitch.close();
  await nextTick();
  workspace.serverSaved(result, false, true);
  const { id } = result.server;
  // Не вышло — причину показывает карточка сервера.
  await openSession(id).then(() => { keys.setNotice(id, { text: [t("keys.switch.done", { name })], failed: false }); }, () => undefined);
}
</script>

<template>
  <KeySwitchDialog v-if="server" :key="server.id" :server="server" :leave="leave" @close="keySwitch.close()" @switched="onSwitched" />
</template>
