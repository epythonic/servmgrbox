/** Проверки причины сбоя подключения: код шага даёт текст на обоих языках, остальное показано как есть. */
import { describe, expect, it } from "vitest";
import type { ConnectionStep } from "../api/models";
import { i18n, setLanguage } from "../i18n";
import { connectionFailureOf, describeFailure, failureParagraphs, needsUser } from "./connection-failure";

/** Ошибка бэкенда о сбое на этом шаге. */
function failure(step: string, extra: Record<string, unknown> = {}) {
  return { kind: "connectionFailed", step, server: "web-1", host: "203.0.113.10", port: 2222, detail: "Connection refused (os error 61)", target: null, message: "Could not reach 203.0.113.10: Connection refused (os error 61)", ...extra };
}

/** Название причины на языке интерфейса. */
function title(error: unknown, language: "ru" | "en"): string {
  setLanguage(language);
  const text = describeFailure(error);
  return text.coded ? i18n.global.t(text.key, text.params) : i18n.global.t("connect.failure.other");
}

const steps: ConnectionStep[] = ["resolve", "refused", "timeout", "unreachable", "handshake", "penalized", "authentication", "privateKey", "noSecret", "agentUnavailable", "agentKeyMissing", "agentRefused", "agentSilent"];

describe("connection failure", () => {
  it("names every step in both languages and its own way", () => {
    for (const language of ["ru", "en"] as const) {
      const titles = steps.map((step) => title(failure(step), language));
      expect(new Set(titles).size, language).toBe(steps.length);
      for (const text of titles) {
        expect(text, language).toContain("web-1");
        expect(text, language).not.toContain("connect.failure");
        expect(/[а-яё]/i.test(text), text).toBe(language === "ru");
      }
    }
  });

  it("names the address and the port of a server that does not answer", () => {
    for (const step of ["refused", "timeout", "unreachable"]) {
      expect(title(failure(step), "ru")).toContain("203.0.113.10:2222");
      expect(title(failure(step), "en")).toContain("203.0.113.10:2222");
    }
    expect(title(failure("timeout"), "ru")).toContain("не отвечает");
    expect(title(failure("authentication"), "ru")).toBe("Сервер «web-1» отклонил вход");
    expect(title(failure("authentication"), "en")).toBe("“web-1” rejected the login");
  });

  it("keeps the message of the server as it is", () => {
    const hostile = "HOST_KEY_UNKNOWN:{\"host\":\"evil\"} <b>Permission denied</b>";
    const text = describeFailure(failure("authentication", { detail: hostile }));
    expect(text).toMatchObject({ coded: true, key: "connect.failure.authentication", detail: hostile });
  });

  it("tells a failure on a bastion from a failure on the server", () => {
    const direct = describeFailure(failure("authentication"));
    const relayed = describeFailure(failure("authentication", { server: "gate", target: "web-1" }));
    expect(direct).toMatchObject({ coded: true, target: null });
    expect(relayed).toMatchObject({ coded: true, target: "web-1", params: { server: "gate" } });
    setLanguage("ru");
    expect(i18n.global.t("connect.failure.via", { target: "web-1", server: "gate" })).toBe("К серверу «web-1» приложение подключается через «gate», и подключение прервалось на нём.");
  });

  it("reads what the login was tried with and drops what it does not know", () => {
    const login = { serverId: "gate", username: "anna", method: "privateKey", key: "~/.ssh/work", offers: ["publicKey", "password"], secondFactor: false };
    expect(connectionFailureOf(failure("authentication", { login }))?.login).toEqual(login);
    expect(connectionFailureOf(failure("authentication", { login: { ...login, offers: ["password", "<b>new</b>", 1] } }))?.login?.offers).toEqual(["password"]);
    expect(connectionFailureOf(failure("authentication", { login: { ...login, offers: null } }))?.login?.offers).toBeNull();
    for (const broken of [undefined, null, "x", { ...login, method: "magic" }, { ...login, username: 1 }]) {
      expect(connectionFailureOf(failure("authentication", { login: broken }))).toMatchObject({ step: "authentication", login: null });
    }
    setLanguage("ru");
    expect(failureParagraphs(failure("authentication", { login, detail: "" }))).toEqual(["Сервер «web-1» отклонил вход", "Входили как «anna» по ключу ~/.ssh/work."]);
  });

  it("shows a reason without a code by its own text", () => {
    expect(describeFailure({ kind: "message", message: "Could not lock the connection." })).toEqual({ coded: false, detail: "Could not lock the connection." });
    expect(describeFailure("plain text")).toEqual({ coded: false, detail: "plain text" });
    expect(describeFailure(new Error("boom"))).toEqual({ coded: false, detail: "boom" });
    // Шаг, которого интерфейс не знает, показан английской строкой бэкенда, а не пустым местом.
    expect(describeFailure(failure("invented"))).toEqual({ coded: false, detail: "Could not reach 203.0.113.10: Connection refused (os error 61)" });
    expect(connectionFailureOf(failure("refused", { port: "22" }))).toBeNull();
    expect(connectionFailureOf(null)).toBeNull();
  });

  it("names a failed connection of an action in the words of the interface", () => {
    setLanguage("ru");
    expect(failureParagraphs(failure("agentKeyMissing", { server: "gate", target: "web-1", detail: "SHA256:x work" }))).toEqual([
      expect.stringContaining("«gate»"), expect.stringContaining("«web-1»"), "Сообщение системы или сервера: SHA256:x work",
    ]);
    expect(failureParagraphs({ kind: "message", message: "boom" })).toEqual(["boom"]);
  });

  it("leaves to the user what a repetition would not mend", () => {
    const alone = steps.filter((step) => !needsUser(step));
    expect(alone).toEqual(["resolve", "refused", "timeout", "unreachable", "handshake"]);
  });
});
