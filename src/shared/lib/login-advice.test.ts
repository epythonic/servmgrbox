/** Проверки советов об отклонённом входе: только из известного, для каждого способа и ответа сервера. */
import { describe, expect, it } from "vitest";
import type { LoginAttempt } from "../api/models";
import { i18n, setLanguage } from "../i18n";
import { attemptLines, loginAdvice } from "./login-advice";

/** Отклонённый вход `anna` по ключу; сервер принимает и ключ, и пароль. */
function attempt(change: Partial<LoginAttempt> = {}): LoginAttempt {
  return { serverId: "s1", username: "anna", method: "privateKey", key: "~/.ssh/work", offers: ["publicKey", "password"], secondFactor: false, ...change };
}

/** Названия кнопок по порядку. */
function fixes(change: Partial<LoginAttempt>): string[] {
  return loginAdvice(attempt(change)).fixes.map(({ name }) => name);
}

const byPassword = { method: "password", key: null } as const;

describe("advice about a rejected login", () => {
  it("names what to check for every way to log in", () => {
    expect(loginAdvice(attempt())).toMatchObject({ barrier: null, accepts: "both", checks: ["username", "keyAdded"] });
    expect(loginAdvice(attempt({ method: "agent" })).checks).toEqual(["username", "keyAdded"]);
    expect(loginAdvice(attempt(byPassword)).checks).toEqual(["username", "password"]);
    expect(loginAdvice(attempt({ username: "root" })).checks).toEqual(["username", "root", "keyAdded"]);
  });

  it("opens the form where the correction is", () => {
    expect(loginAdvice(attempt()).fixes.map(({ correction }) => correction)).toEqual([{ field: "username" }, { field: "keyPath" }, { field: "password", method: "password" }]);
    expect(loginAdvice(attempt({ method: "agent" })).fixes[1]?.correction).toEqual({ field: "agentKey" });
    expect(loginAdvice(attempt(byPassword)).fixes.map(({ correction }) => correction)).toEqual([{ field: "username" }, { field: "password" }, { field: "keyPath", method: "privateKey" }]);
  });

  it("offers another way only when the server named it", () => {
    expect(fixes({ offers: null })).toEqual(["username", "key"]);
    expect(loginAdvice(attempt({ offers: null })).accepts).toBe("unknown");
    expect(fixes({ offers: ["publicKey"] })).toEqual(["username", "key"]);
    expect(fixes({ ...byPassword, offers: ["password"] })).toEqual(["username", "password"]);
    // Вопросы сервера для пользователя — тот же пароль: приложение отвечает на них им.
    expect(fixes({ offers: ["publicKey", "keyboardInteractive"] })).toEqual(["username", "key", "byPassword"]);
  });

  it("says first that the way does not suit and checks nothing else", () => {
    expect(loginAdvice(attempt({ ...byPassword, offers: ["publicKey"] }))).toMatchObject({ barrier: "passwordNotAccepted", accepts: "key", checks: [] });
    expect(fixes({ ...byPassword, offers: ["publicKey"] })).toEqual(["byKey"]);
    expect(loginAdvice(attempt({ offers: ["keyboardInteractive"] }))).toMatchObject({ barrier: "keyNotAccepted", accepts: "password", checks: [] });
    expect(fixes({ method: "agent", offers: ["password"] })).toEqual(["byPassword"]);
    expect(loginAdvice(attempt({ offers: [] }))).toEqual({ barrier: "keyNotAccepted", accepts: "none", checks: [], fixes: [] });
  });

  it("tells a second factor from a wrong password", () => {
    const asked = { ...byPassword, secondFactor: true } as const;
    // Так же выглядит и незнакомая просьба о пароле, поэтому проверки остаются.
    expect(loginAdvice(attempt(asked))).toMatchObject({ barrier: "secondFactor", checks: ["username", "password"] });
    expect(fixes(asked)).toEqual(["username", "password", "byKey"]);
    expect(loginAdvice(attempt({ ...asked, offers: ["keyboardInteractive"] })).checks).not.toContain("severalSteps");
  });

  it("reminds that a server may need two ways at once when it named one", () => {
    expect(loginAdvice(attempt({ offers: ["publicKey"] })).checks).toEqual(["username", "keyAdded", "severalSteps"]);
    expect(loginAdvice(attempt({ ...byPassword, offers: ["password"] })).checks).toEqual(["username", "password", "severalSteps"]);
  });

  it("says who logged in and with what in both languages", () => {
    setLanguage("en");
    expect(attemptLines(attempt())).toEqual(["The app tried to log in as “anna” with the key ~/.ssh/work."]);
    setLanguage("ru");
    expect(attemptLines(attempt())).toEqual(["Входили как «anna» по ключу ~/.ssh/work."]);
    expect(attemptLines(attempt({ ...byPassword, offers: ["publicKey"] }))).toEqual(["Входили как «anna» по паролю.", i18n.global.t("connect.login.barrier.passwordNotAccepted")]);
  });
});
