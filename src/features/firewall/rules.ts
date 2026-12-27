/**
 * Чистые правила экрана «Файрвол»: поиск, части правила словами, что сказать о
 * порте SSH и о портах без правил, вопросы и итоги. Сервер здесь не
 * спрашивается.
 */
import type { Firewall, FirewallActionResult, FirewallEnablePlan, FirewallProvider, FirewallRule, FirewallRuleResult, FirewallState } from "@/shared/api/models";
import { i18n } from "@/shared/i18n";
import type { Notice } from "@/shared/lib/notice";
import type { ConfirmRequest } from "@/shared/ui/confirm";

/** Через сколько экран перечитывает состояние: каждое чтение — запуск sudo на сервере. */
export const refreshPeriodMs = 30_000;

/**
 * Состояние неизвестно, пока пользователь не исправит подключение. Повторять
 * чтение по расписанию нельзя: каждое снова отправило бы на сервер отвергнутый
 * пароль sudo, и учётную запись могли бы заблокировать.
 */
export function needsUser(found: FirewallState | null): boolean {
  return found?.status === "unknown" && found.reason !== "failed";
}

/** Значение, которого у правила нет. */
const nothing = "—";

/** Имя файрвола для человека. */
export function providerName(provider: FirewallProvider): string {
  return i18n.global.t(`firewall.provider.${provider}`);
}

/** Имена всех установленных файрволов одной строкой. */
export function installedNames(installed: readonly FirewallProvider[]): string {
  const [only] = installed;
  return installed.length === 1 && only ? providerName(only) : i18n.global.t("firewall.provider.both");
}

/** Порт или служба правила; неразобранное правило показано так, как его печатает файрвол. */
export function targetText({ id, parsed, ports, service }: FirewallRule): string {
  if (!parsed) return id;
  if (service) return service.ports.length ? `${service.name} (${service.ports.join(", ")})` : service.name;
  return ports ?? i18n.global.t("firewall.rule.anyPort");
}

/** Протокол правила. У службы он назван в её портах. */
export function protocolText({ parsed, protocol, service }: FirewallRule): string {
  if (!parsed) return nothing;
  if (service) {
    const named = service.ports.flatMap((port) => port.split("/").slice(1));
    return [...new Set(named)].join(", ").toUpperCase() || nothing;
  }
  return protocol === "any" ? i18n.global.t("firewall.rule.anyProtocol") : protocol.toUpperCase();
}

/** Откуда приходят соединения, к которым относится правило. */
export function sourceText({ parsed, source }: FirewallRule): string {
  return parsed ? source ?? i18n.global.t("firewall.rule.anySource") : nothing;
}

/** Что правило делает с соединением. */
export function actionText({ parsed, action }: FirewallRule): string {
  return parsed ? i18n.global.t(`firewall.rule.action.${action}`) : nothing;
}

/** Правила под поиск в порядке файрвола: в UFW от порядка зависит, какое из них действует. */
export function visibleRules(rules: readonly FirewallRule[], query: string): FirewallRule[] {
  const wanted = query.trim().toLowerCase();
  return rules.filter((rule) => [rule.id, targetText(rule), protocolText(rule), sourceText(rule), actionText(rule), rule.comment ?? "", rule.interface ?? ""]
    .some((text) => text.toLowerCase().includes(wanted)));
}

/** Правило в середине фразы: служба или профиль по имени, остальное — запись файрвола. */
function ruleWords(rule: FirewallRule, provider: FirewallProvider): string {
  const { t } = i18n.global;
  if (rule.parsed && rule.service && !rule.source) return t(provider === "ufw" ? "firewall.rule.profile" : "firewall.rule.service", { name: rule.service.name });
  return t("firewall.rule.text", { text: rule.id });
}

/** Замечание над списком; `warn` — то, что может быть неожиданным. */
export interface SummaryNote {
  id: "unlisted" | "ssh" | "off" | "other" | "zones" | "docker" | "limits";
  text: string;
  warn: boolean;
}

/** Порт SSH-соединения и чем он открыт. */
function sshNote({ enabled, provider, rules, ssh }: Firewall): SummaryNote {
  const { t } = i18n.global;
  const { access, port, source } = ssh;
  const opening = access.kind === "rules" ? rules.filter((rule) => access.ids.includes(rule.id)) : [];
  const answer = {
    rules: () => t(enabled ? "firewall.ssh.rules" : "firewall.ssh.rulesOff", { rules: opening.map((rule) => ruleWords(rule, provider)).join(", ") }),
    policy: () => t(enabled ? "firewall.ssh.policy" : "firewall.ssh.policyOff"),
    closed: () => t(enabled ? "firewall.ssh.closed" : "firewall.ssh.closedOff"),
    unknown: () => t("firewall.ssh.unknown"),
  }[access.kind]();
  return {
    id: "ssh",
    text: `${t(source === "connection" ? "firewall.ssh.port" : "firewall.ssh.assumed", { port })} ${answer}`,
    warn: access.kind === "unknown" || (access.kind === "closed" && enabled),
  };
}

/** Что сказано над списком, в порядке важности. `docker` — есть ли на сервере Docker. */
export function summaryNotes(firewall: Firewall, docker: boolean): SummaryNote[] {
  const { t } = i18n.global;
  const { enabled, other, provider, rules, unlisted, zone } = firewall;
  const name = providerName(provider);
  const notes: (SummaryNote | false)[] = [
    sshNote(firewall),
    !enabled && rules.length > 0 && { id: "off", text: t("firewall.status.offRules"), warn: false },
    { id: "unlisted", text: t(`firewall.${enabled ? "unlisted" : "unlistedOff"}.${unlisted}`), warn: unlisted !== "deny" },
    docker && { id: "docker", text: t("firewall.docker"), warn: true },
    other && { id: "other", text: t("firewall.status.other", { name, other: providerName(provider === "ufw" ? "firewalld" : "ufw") }), warn: true },
    zone !== null && {
      id: "zones",
      text: [t("firewall.status.zone", { zone: zone.name }), ...(zone.others.length ? [t("firewall.status.otherZones", { zones: zone.others.join(", ") })] : [])].join(" "),
      warn: false,
    },
    { id: "limits", text: t("firewall.limits", { name }), warn: false },
  ];
  return notes.filter((note) => note !== false);
}

/** Что стоит объяснить о выбранном правиле, абзацами. */
export function explanations(rule: FirewallRule): string[] {
  const { t } = i18n.global;
  return [
    ...(rule.parsed ? [] : [t("firewall.details.unparsed")]),
    ...(rule.opensSsh ? [t("firewall.details.opensSsh")] : []),
    ...(rule.action === "limit" ? [t("firewall.details.limit")] : []),
    ...(rule.scope === "both" ? [] : [t(`firewall.details.${rule.scope}`)]),
    ...(rule.direction !== "in" ? [t("firewall.details.otherDirection")] : rule.removable ? [] : [t("firewall.details.notRemovable")]),
  ];
}

/**
 * Порт из поля формы. Не число становится нулём: годится ли порт, решает
 * бэкенд, и ноль он отклонит.
 */
export function portNumber(text: string): number {
  return /^\d{1,9}$/u.test(text.trim()) ? Number(text) : 0;
}

/**
 * Чем грозит удаление: `ssh` — порт SSH закроется, `later` — закроется после
 * перезапуска firewalld, `unknown` — приложение не знает, что открывает правило.
 */
export type RemovalDanger = "none" | "ssh" | "later" | "unknown";

/**
 * Чем грозит удаление, насколько это видно по списку. Решает бэкенд: правила
 * на сервере могли измениться.
 */
export function dangerOf(rule: FirewallRule, { enabled, rules, ssh, unlisted }: Firewall): RemovalDanger {
  if (!rule.parsed) return "unknown";
  if (!rule.opensSsh) return "none";
  if (unlisted === "allow") return "none";
  const { access } = ssh;
  const staysNow = access.kind === "policy" || (access.kind === "rules" && access.ids.some((id) => id !== rule.id));
  // Правило из одних постоянных настроек сейчас ничего не открывает.
  if (!staysNow && !(enabled && rule.scope === "permanent")) return "ssh";
  if (rule.scope === "runtime") return "none";
  // Порт, открытый только до перезапуска, после него закроется.
  return rules.some((other) => other.id !== rule.id && other.opensSsh && other.scope !== "runtime") ? "none" : "later";
}

/** Запрещает ли правило соединения: его удаление доступ не сужает, и проверять нечего. */
function blocks({ action, parsed }: FirewallRule): boolean {
  return parsed && (action === "deny" || action === "reject");
}

/** Вопрос перед удалением правила. */
export function removalQuestion(rule: FirewallRule, firewall: Firewall, danger: RemovalDanger): ConfirmRequest {
  const { t } = i18n.global;
  const { enabled } = firewall;
  const { port } = firewall.ssh;
  const title = { none: "firewall.confirm.removeTitle", ssh: "firewall.confirm.removeSshTitle", later: "firewall.confirm.removeSshLaterTitle", unknown: "firewall.confirm.removeUnknownTitle" } as const;
  const effect = {
    none: () => t(blocks(rule) ? "firewall.confirm.removeDeny" : "firewall.confirm.removeAllow"),
    ssh: () => t(firewall.ssh.access.kind === "unknown" ? "firewall.confirm.removeSshMaybe" : "firewall.confirm.removeSsh", { port }),
    later: () => t("firewall.confirm.removeSshLater", { port }),
    unknown: () => t("firewall.confirm.removeUnknown", { port }),
  }[danger]();
  // Правило только из постоянных настроек сейчас не действует, и проверять соединением нечего.
  const later = !enabled ? [t(danger === "ssh" ? "firewall.confirm.removeSshOff" : "firewall.confirm.off")]
    : rule.scope === "permanent" ? [t("firewall.confirm.permanent")]
      : isRemovalChecked(rule, firewall) ? [t("firewall.confirm.removeCheck")] : [];
  return {
    title: t(title[danger]),
    text: [rule.id, effect, ...(danger === "none" && rule.opensSsh ? [t("firewall.confirm.sshStays", { port })] : []), ...later],
    confirmLabel: t("firewall.confirm.remove"),
    cancelLabel: t("firewall.confirm.keep"),
    danger: danger !== "none",
  };
}

/** Проверяется ли удаление новыми входами: так делают, только если оно сужает доступ прямо сейчас. */
export function isRemovalChecked(rule: FirewallRule, { enabled }: Firewall): boolean {
  return enabled && rule.scope !== "permanent" && !blocks(rule);
}

/** Вопрос перед запретом порта, через который пользователь подключён. */
export function denySshQuestion(port: number, enabled: boolean): ConfirmRequest {
  const { t } = i18n.global;
  return {
    title: t("firewall.confirm.denySshTitle"),
    text: [t("firewall.confirm.denySsh", { port }), t(enabled ? "firewall.confirm.denySshCheck" : "firewall.confirm.denySshOff")],
    confirmLabel: t("firewall.confirm.deny", { port }),
    cancelLabel: t("firewall.confirm.keepOpen"),
    danger: true,
  };
}

/** Вопрос перед включением: порт SSH, правило для него и проверка доступа. */
export function enableQuestion({ provider, rollbackSeconds, ruleExists, ruleToAdd, sshPort, sshPortSource }: FirewallEnablePlan): ConfirmRequest {
  const { t } = i18n.global;
  return {
    title: t("firewall.confirm.enableTitle", { name: providerName(provider) }),
    text: [
      t(sshPortSource === "connection" ? "firewall.ssh.port" : "firewall.ssh.assumed", { port: sshPort }),
      ruleExists || !ruleToAdd ? t("firewall.confirm.ruleExists") : t("firewall.confirm.ruleAdded", { rule: ruleToAdd }),
      t("firewall.confirm.enableCheck", { seconds: rollbackSeconds }),
    ],
    confirmLabel: t("firewall.enable"),
    cancelLabel: t("firewall.confirm.back"),
  };
}

/** Вопрос перед выключением. */
export function disableQuestion(provider: FirewallProvider): ConfirmRequest {
  const { t } = i18n.global;
  return {
    title: t("firewall.confirm.disableTitle", { name: providerName(provider) }),
    text: [t("firewall.confirm.disable")],
    confirmLabel: t("firewall.disable"),
    cancelLabel: t("firewall.confirm.back"),
  };
}

/** Итог добавления или удаления правила словами. `enabled` — был ли файрвол включён. */
export function ruleNotice(result: FirewallRuleResult, change: "add" | "remove", enabled: boolean): Notice {
  const { t } = i18n.global;
  switch (result.status) {
    case "done":
      return {
        text: [
          t(change === "remove" ? "firewall.outcome.removed" : result.shadowed ? "firewall.outcome.shadowed" : "firewall.outcome.added"),
          ...(enabled ? [] : [t("firewall.outcome.off")]),
        ],
        failed: change === "add" && result.shadowed,
      };
    case "alreadyPresent":
      return { text: [t("firewall.outcome.alreadyPresent")], failed: false };
    case "needsConsent":
      return { text: [t("firewall.outcome.needsConsent")], failed: true };
    case "rolledBack":
      return { text: [t("firewall.outcome.rolledBack"), t("firewall.outcome.reason", { reason: result.reason })], failed: true };
    case "unverified":
      return { text: [t("firewall.outcome.unverified", { seconds: result.rollbackSeconds }), t("firewall.outcome.reason", { reason: result.reason })], failed: true };
    case "runtimeOnly":
      return {
        text: [t(change === "add" ? "firewall.outcome.addedRuntimeOnly" : "firewall.outcome.removedRuntimeOnly"), ...(result.detail ? [`${t("operations.serverMessage")}: ${result.detail}`] : [])],
        failed: true,
      };
    case "unread":
      return { text: [t("firewall.outcome.unread"), ...(result.detail ? [t("firewall.outcome.reason", { reason: result.detail })] : [])], failed: true };
  }
}

/** Итог включения или выключения словами. */
export function powerNotice(result: FirewallActionResult, change: "enable" | "disable"): Notice {
  const { t } = i18n.global;
  switch (result.status) {
    case "done":
      return { text: [t(change === "enable" ? "firewall.outcome.enabled" : "firewall.outcome.disabled")], failed: false };
    case "alreadyEnabled":
      return { text: [t("firewall.outcome.alreadyEnabled")], failed: false };
    case "rolledBack":
      return { text: [t("firewall.outcome.enableRolledBack"), t("firewall.outcome.reason", { reason: result.reason })], failed: true };
    case "unverified":
      return { text: [t("firewall.outcome.enableUnverified", { seconds: result.rollbackSeconds }), t("firewall.outcome.reason", { reason: result.reason })], failed: true };
  }
}
