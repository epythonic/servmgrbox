/** Проверки слов экрана «Файрвол»: части правила, сводка, вопросы и итоги на обоих языках. */
import { beforeEach, describe, expect, it } from "vitest";
import type { Firewall, FirewallGap, FirewallRule, FirewallRuleResult } from "@/shared/api/models";
import { setLanguage } from "@/shared/i18n";
import {
  actionText, dangerOf, denySshQuestion, disableQuestion, enableQuestion, explanations, needsUser, portNumber, powerNotice, protocolText,
  removalQuestion, ruleNotice, sourceText, summaryNotes, targetText, visibleRules,
} from "./rules";

/** Разрешение порта для всех; отличия — в `change`. */
function rule(id: string, change: Partial<FirewallRule> = {}): FirewallRule {
  return {
    id, comment: null, action: "allow", direction: "in", ports: "8080", protocol: "tcp", service: null, source: null, destination: null,
    interface: null, scope: "both", parsed: true, removable: true, opensSsh: false, ...change,
  };
}
const ssh = rule("allow 22/tcp", { ports: "22", opensSsh: true });
const profile = rule("allow OpenSSH", { ports: null, protocol: "any", service: { name: "OpenSSH", ports: ["22/tcp"] }, opensSsh: true });
const subnet = rule("allow from 10.0.0.0/8 to any port 5432 proto tcp", { ports: "5432", source: "10.0.0.0/8", comment: "база" });
const strange = rule("allow proto ah from any", { parsed: false, action: "other", ports: null, protocol: "any" });

/** Включённый UFW, в котором порт SSH открыт правилом `allow 22/tcp`. */
function firewall(change: Partial<Firewall> = {}): Firewall {
  return {
    provider: "ufw", other: false, enabled: true, unlisted: "deny", zone: null, rules: [ssh, subnet],
    ssh: { port: 22, source: "connection", access: { kind: "rules", ids: [ssh.id] } }, ...change,
  };
}
/** Порт SSH с этим ответом о доступе. */
const access = (value: Firewall["ssh"]["access"]): Firewall["ssh"] => ({ port: 22, source: "connection", access: value });
/** Текст замечания. */
const note = (about: Firewall, id: string, docker = false): string | undefined => summaryNotes(about, docker).find((item) => item.id === id)?.text;

beforeEach(() => { setLanguage("ru"); });

describe("a rule in words", () => {
  it("is shown by its parts", () => {
    expect([actionText(subnet), targetText(subnet), protocolText(subnet), sourceText(subnet)]).toEqual(["Разрешить", "5432", "TCP", "10.0.0.0/8"]);
    expect([targetText(profile), protocolText(profile), sourceText(profile)]).toEqual(["OpenSSH (22/tcp)", "TCP", "все адреса"]);
    expect([targetText(rule("x", { ports: null, protocol: "any" })), protocolText(rule("x", { protocol: "any" }))]).toEqual(["все порты", "любой"]);
  });

  it("is shown as the firewall prints it when the app does not understand it", () => {
    expect([actionText(strange), targetText(strange), protocolText(strange), sourceText(strange)]).toEqual(["—", strange.id, "—", "—"]);
    expect(explanations(strange).join(" ")).toContain("не разобрало");
  });

  it("is found by a port, an address, a name and a comment, in the order of the firewall", () => {
    const rules = [ssh, profile, subnet, strange];
    expect(visibleRules(rules, "22")).toEqual([ssh, profile]);
    expect(visibleRules(rules, " 10.0.0 ")).toEqual([subnet]);
    expect(visibleRules(rules, "OPENSSH")).toEqual([profile]);
    expect(visibleRules(rules, "база")).toEqual([subnet]);
    expect(visibleRules(rules, "")).toEqual(rules);
  });

  it("says when it works only until or after a restart, and what is only shown", () => {
    expect(explanations(rule("port 9/tcp", { scope: "runtime" })).join(" ")).toContain("только до перезапуска");
    expect(explanations(rule("port 9/tcp", { scope: "permanent" })).join(" ")).toContain("после перезапуска");
    expect(explanations(rule("deny out 25", { direction: "out", removable: false }))).toEqual(["Правила для исходящих и пересылаемых соединений приложение только показывает."]);
    expect(explanations(rule("allow x", { removable: false })).join(" ")).toContain("в терминале");
    expect(explanations(subnet)).toEqual([]);
  });

  it("takes only a number for a port", () => {
    expect([portNumber(" 8080 "), portNumber("80a"), portNumber("-1"), portNumber("1.5"), portNumber("99999999999")]).toEqual([8080, 0, 0, 0, 0]);
  });
});

describe("the summary", () => {
  it("names what opens the SSH port", () => {
    expect(note(firewall(), "ssh")).toBe("Ваше SSH-соединение идёт на порт 22. Порт открывает правило «allow 22/tcp».");
    const service = { ...profile, id: "service ssh", service: { name: "ssh", ports: ["22/tcp"] } };
    expect(note(firewall({ provider: "firewalld", rules: [service], ssh: access({ kind: "rules", ids: [service.id] }) }), "ssh")).toContain("Порт открывает служба ssh.");
    expect(note(firewall({ rules: [profile], ssh: access({ kind: "rules", ids: [profile.id] }) }), "ssh")).toContain("профиль OpenSSH");
  });

  it("warns when nothing opens it, and promises a rule while the firewall is off", () => {
    const closed = access({ kind: "closed" });
    expect(summaryNotes(firewall({ ssh: closed }), false).find((item) => item.id === "ssh")?.warn).toBe(true);
    const off = summaryNotes(firewall({ enabled: false, ssh: closed }), false).find((item) => item.id === "ssh");
    expect(off).toMatchObject({ warn: false });
    expect(off?.text).toContain("приложение добавит такое правило");
  });

  it("does not guess", () => {
    expect(note(firewall({ ssh: access({ kind: "unknown" }) }), "ssh")).toContain("сказать нельзя");
    expect(note(firewall({ unlisted: "unknown" }), "unlisted")).toContain("узнать не удалось");
    expect(note(firewall({ ssh: { port: 2222, source: "profile", access: { kind: "policy" } } }), "ssh")).toContain("Сервер не сообщил порт");
  });

  it("speaks of other ports, Docker, zones and the second firewall only when there is something to say", () => {
    expect(note(firewall(), "unlisted")).toBe("Порты, которых нет в правилах, закрыты.");
    expect(note(firewall({ unlisted: "allow" }), "unlisted")).toBe("Порты, которых нет в правилах, открыты.");
    expect(note(firewall({ enabled: false }), "unlisted")).toContain("После включения");
    expect(note(firewall({ enabled: false }), "off")).toContain("после включения");
    expect(note(firewall({ enabled: false, rules: [] }), "off")).toBeUndefined();
    expect([note(firewall(), "docker"), note(firewall(), "other"), note(firewall(), "zones")]).toEqual([undefined, undefined, undefined]);
    expect(note(firewall(), "docker", true)).toContain("опубликованные контейнерами");
    expect(note(firewall({ provider: "firewalld", other: true }), "other")).toBe("На сервере установлен и UFW. Показан firewalld.");
    expect(note(firewall({ provider: "firewalld", zone: { name: "public", others: [] } }), "zones")).not.toContain("другие");
    expect(note(firewall({ provider: "firewalld", zone: { name: "public", others: ["internal"] } }), "zones")).toContain("internal");
  });
});

describe("the question before a removal", () => {
  it("is a plain one for a rule that has nothing to do with SSH", () => {
    const about = firewall();
    expect(dangerOf(subnet, about)).toBe("none");
    const question = removalQuestion(subnet, about, "none");
    expect(question.danger).toBe(false);
    expect(question.text.join(" ")).toContain("новое SSH-соединение");
    expect(removalQuestion(rule("deny 9", { action: "deny" }), about, "none").text.join(" ")).not.toContain("новое SSH-соединение");
  });

  it("is dangerous for the only rule that lets SSH in", () => {
    const about = firewall();
    expect(dangerOf(ssh, about)).toBe("ssh");
    const question = removalQuestion(ssh, about, "ssh");
    expect(question).toMatchObject({ danger: true, cancelLabel: "Оставить" });
    expect(question.text.join(" ")).toMatch(/порт 22 .*новые подключения не пройдут/u);
    const off = removalQuestion(ssh, firewall({ enabled: false }), "ssh").text.join(" ");
    expect(off).toContain("Файрвол выключен");
    expect(off).not.toContain("вернётся");
  });

  it("does not call the rule the only one when that is not known", () => {
    const question = removalQuestion(ssh, firewall({ ssh: access({ kind: "unknown" }) }), "ssh");
    expect(question.text.join(" ")).toContain("приложение не знает");
    expect(question.text.join(" ")).not.toContain("Только это правило");
  });

  it("says that the port stays open when something else opens it", () => {
    const two = firewall({ rules: [ssh, profile], ssh: access({ kind: "rules", ids: [ssh.id, profile.id] }) });
    expect(dangerOf(ssh, two)).toBe("none");
    expect(removalQuestion(ssh, two, "none").text).toContain("Порт 22 вашего SSH-соединения останется открыт.");
    expect(dangerOf(ssh, firewall({ unlisted: "allow" }))).toBe("none");
  });

  it("warns when only a rule until the restart would keep SSH open", () => {
    const service = rule("service ssh", { service: { name: "ssh", ports: ["22/tcp"] }, opensSsh: true });
    const temporary = rule("port 22/tcp", { ports: "22", opensSsh: true, scope: "runtime" });
    const about = firewall({ provider: "firewalld", rules: [service, temporary], ssh: access({ kind: "rules", ids: [service.id, temporary.id] }) });
    expect(dangerOf(service, about)).toBe("later");
    expect(dangerOf(temporary, about)).toBe("none");
    const question = removalQuestion(service, about, "later");
    expect(question.danger).toBe(true);
    expect(question.text.join(" ")).toContain("После перезапуска firewalld новые подключения не пройдут");
    const waiting = { ...service, scope: "permanent" as const };
    const later = firewall({ provider: "firewalld", rules: [waiting, temporary], ssh: access({ kind: "rules", ids: [temporary.id] }) });
    expect(dangerOf(waiting, later)).toBe("later");
  });

  it("is dangerous for a rule the app does not understand", () => {
    expect(dangerOf(strange, firewall())).toBe("unknown");
    expect(removalQuestion(strange, firewall(), "unknown").danger).toBe(true);
  });

  it("does not promise a check for a rule that does not work yet", () => {
    const text = removalQuestion(rule("port 9/tcp", { scope: "permanent" }), firewall({ provider: "firewalld" }), "none").text.join(" ");
    expect(text).toContain("после перезапуска firewalld");
    expect(text).not.toContain("новое SSH-соединение");
  });
});

describe("other questions", () => {
  it("name the port before it is denied and before the firewall is enabled", () => {
    expect(denySshQuestion(2222, true)).toMatchObject({ danger: true, confirmLabel: "Запретить порт 2222" });
    expect(denySshQuestion(2222, false).text.join(" ")).toContain("проверить доступ сейчас нельзя");
    const plan = { provider: "ufw", sshPort: 2222, sshPortSource: "connection", ruleExists: false, ruleToAdd: "ufw allow 2222/tcp", rollbackSeconds: 90 } as const;
    const text = enableQuestion(plan).text.join(" ");
    for (const part of ["порт 2222", "ufw allow 2222/tcp", "90"]) expect(text).toContain(part);
    expect(enableQuestion({ ...plan, ruleExists: true, ruleToAdd: null }).text.join(" ")).toContain("уже есть");
    expect(disableQuestion("firewalld").title).toBe("Выключить firewalld?");
  });
});

describe("reading by schedule", () => {
  it("stops when only the user can help", () => {
    const unknown = (reason: FirewallGap) => needsUser({ status: "unknown", installed: ["ufw"], reason, detail: "" });
    expect([unknown("passwordRejected"), unknown("passwordMissing"), unknown("needsRoot"), unknown("failed")]).toEqual([true, true, true, false]);
    expect([needsUser(null), needsUser({ status: "absent" })]).toEqual([false, false]);
  });
});

describe("outcomes", () => {
  const results: FirewallRuleResult[] = [
    { status: "done", id: "allow 1/tcp", shadowed: false },
    { status: "done", id: "allow 1/tcp", shadowed: true },
    { status: "alreadyPresent", id: "allow 1/tcp" },
    { status: "needsConsent", sshPort: 22 },
    { status: "rolledBack", reason: "timed out" },
    { status: "unverified", reason: "timed out", rollbackSeconds: 90 },
    { status: "runtimeOnly", detail: "" },
    { status: "unread", detail: "" },
  ];

  it("have words of their own in both languages", () => {
    for (const language of ["ru", "en"] as const) {
      setLanguage(language);
      const words = [
        ...results.map((result) => ruleNotice(result, "add", true).text[0] ?? ""),
        ruleNotice({ status: "done", id: null, shadowed: false }, "remove", true).text[0] ?? "",
        ruleNotice({ status: "runtimeOnly", detail: "" }, "remove", true).text[0] ?? "",
        powerNotice({ status: "done" }, "enable").text[0] ?? "",
        powerNotice({ status: "done" }, "disable").text[0] ?? "",
        powerNotice({ status: "alreadyEnabled" }, "enable").text[0] ?? "",
        powerNotice({ status: "rolledBack", reason: "timed out" }, "enable").text[0] ?? "",
        powerNotice({ status: "unverified", reason: "timed out", rollbackSeconds: 90 }, "enable").text[0] ?? "",
      ];
      expect(new Set(words).size, language).toBe(words.length);
      for (const text of words) {
        expect(text).not.toMatch(/firewall\.outcome|[{}]/u);
        expect(/[а-яё]/iu.test(text), text).toBe(language === "ru");
      }
    }
  });

  it("call only a change that is there a success", () => {
    expect(results.map((result) => ruleNotice(result, "add", true).failed)).toEqual([false, true, false, true, true, true, true, true]);
    expect(ruleNotice({ status: "rolledBack", reason: "timed out" }, "remove", true).text).toContain("Причина: timed out");
    expect(ruleNotice({ status: "done", id: "x", shadowed: false }, "add", false).text.join(" ")).toContain("после включения");
  });
});
