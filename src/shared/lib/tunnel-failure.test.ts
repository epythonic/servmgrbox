/** Проверки отказа по туннелям: код причины даёт текст на обоих языках, остальное показано как есть. */
import { describe, expect, it } from "vitest";
import type { LoginAttempt, TunnelFailure, TunnelReason } from "../api/models";
import { i18n, setLanguage } from "../i18n";
import { describeTunnelError, isTunnelFailure, tunnelFailureText } from "./tunnel-failure";

const reasons: TunnelReason[] = [
  "empty", "badPort", "badHost", "notLoopback", "portBusy", "portForbidden", "addressUnknown", "notListening",
  "remoteRefused", "widerThanAsked", "connection", "lost", "needsUser", "stillStopping", "other",
];

/** Отказ с этой причиной. */
function failure(reason: TunnelReason, change: Partial<TunnelFailure> = {}): TunnelFailure {
  return { reason, field: null, target: "127.0.0.1:8080", detail: "", connection: null, ...change };
}

describe("tunnel failure", () => {
  it("names every reason in both languages and its own way", () => {
    for (const language of ["ru", "en"] as const) {
      setLanguage(language);
      const titles = reasons.map((reason) => tunnelFailureText(failure(reason)).title);
      expect(new Set(titles).size, language).toBe(reasons.length);
      for (const text of titles) {
        expect(text, language).not.toMatch(/tunnels\.failure|[{}]/u);
        expect(/[а-яё]/iu.test(text), text).toBe(language === "ru");
      }
      for (const reason of ["portBusy", "portForbidden", "addressUnknown", "remoteRefused", "widerThanAsked", "stillStopping"] as const) {
        expect(tunnelFailureText(failure(reason)).title, reason).toContain("127.0.0.1:8080");
      }
    }
  });

  it("says at which step the connection to the server failed", () => {
    setLanguage("en");
    const connection = { step: "refused", serverId: "a", server: "Alpha", host: "10.0.0.1", port: 22, target: null, detail: "os error 61", message: "Could not connect", login: null } as const;
    const text = tunnelFailureText(failure("connection", { connection }));
    expect(text.title).toBe(i18n.global.t("connect.failure.refused", { server: "Alpha", host: "10.0.0.1", port: "22" }));
    expect(text.detail).toBe("os error 61");
    const login = { serverId: "a", username: "anna", method: "password", key: null, offers: null, secondFactor: false } as const;
    expect(tunnelFailureText(failure("connection", { connection: { ...connection, step: "authentication", login } })).title)
      .toBe("“Alpha” rejected the login. The app tried to log in as “anna” with a password.");
    const byKey: LoginAttempt = { ...login, method: "privateKey", key: "~/.ssh/work", offers: ["password"] };
    expect(tunnelFailureText(failure("connection", { connection: { ...connection, step: "authentication", login: byKey } })).title)
      .toContain("with the key ~/.ssh/work. This server");
  });

  it("keeps any other error as it is", () => {
    expect(describeTunnelError({ kind: "tunnelFailed", ...failure("other", { detail: "boom" }) }).detail).toBe("boom");
    expect(describeTunnelError({ kind: "message", message: "disk is full" })).toEqual({ title: "disk is full", detail: "" });
    expect(isTunnelFailure({ kind: "tunnelFailed", ...failure("other"), reason: "brandNew" })).toBe(false);
    expect(isTunnelFailure(null)).toBe(false);
  });
});
