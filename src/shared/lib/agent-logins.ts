/**
 * На какие серверы приложение входит через ssh-agent, хотя бы на одном участке
 * пути. Список наполняет раздел серверов, а читают его экраны, чьи изменения
 * проверяются новым входом: агент может попросить подтверждение.
 */
import { defineStore } from "pinia";
import { shallowRef } from "vue";
import { i18n } from "../i18n";

export const useAgentLogins = defineStore("agent-logins", () => {
  const servers = shallowRef<ReadonlySet<string>>(new Set());

  /** Нужен ли агент, чтобы войти на этот сервер. */
  function isUsedBy(serverId: string): boolean {
    return servers.value.has(serverId);
  }

  /** Строка для вопроса об изменении, которое проверят новые входы; без агента пусто. */
  function checkWarning(serverId: string): string[] {
    return isUsedBy(serverId) ? [i18n.global.t("connect.agent.check")] : [];
  }

  return { servers, isUsedBy, checkWarning };
});
