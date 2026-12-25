/** Проверки чистых правил экрана пользователей: отбор, слова о входе, вопросы и итоги. */
import { beforeEach, describe, expect, it } from "vitest";
import type { AccountGroup, AccountLogin, AccountOutcome, AccountUser, LoginState } from "@/shared/api/models";
import { i18n, setLanguage } from "@/shared/i18n";
import {
  canLock, canUnlock, consentQuestion, groupChange, groupRemovalQuestion, lockQuestion, loginNote, loginOf, loginWord, membersOf, needsUser, obstacleWords,
  outcomeNotice, passwordEffect, powerOf, userLimit, visibleGroups, visibleUsers, type LoginWord,
} from "./accounts";

/** Обычный местный пользователь. */
function user(name: string, change: Partial<AccountUser> = {}): AccountUser {
  return {
    name, uid: 1000, gid: 1000, home: `/home/${name}`, shell: "/bin/sh", shellState: "login", primaryGroup: name, supplementaryGroups: [],
    lastLogin: { status: "absent" }, system: false, local: true, protection: null, ...change,
  };
}

/** Обычная местная группа. */
function group(name: string, change: Partial<AccountGroup> = {}): AccountGroup {
  return { name, gid: 1000, members: [], primaryOf: [], system: false, local: true, ...change };
}

/** Состояние входа `ann`. */
const login = (state: LoginState, expiresOn: string | null = null, change: Partial<AccountLogin> = {}): AccountLogin =>
  ({ name: "ann", state, passwordLocked: false, expired: false, expiresOn, ...change });

/** Абзацы одной строкой. */
const words = (text: readonly string[]): string => text.join(" ");

beforeEach(() => { setLanguage("ru"); });

describe("lists", () => {
  const users = [
    user("root", { uid: 0, system: true, protection: "root" }), user("ann", { supplementaryGroups: ["docker"] }), user("bob", { uid: 1001 }),
    user("www-data", { uid: 33, system: true, home: "/var/www" }),
  ];

  it("shows root among the regular users and services apart", () => {
    expect(visibleUsers(users, "", "regular").map(({ name }) => name)).toEqual(["root", "ann", "bob"]);
    expect(visibleUsers(users, "", "system").map(({ name }) => name)).toEqual(["www-data"]);
    expect(visibleUsers(users, "", "all")).toHaveLength(4);
  });

  it("finds a user by UID, group and folder, whatever the keyboard layout", () => {
    expect(visibleUsers(users, "1001", "all").map(({ name }) => name)).toEqual(["bob"]);
    expect(visibleUsers(users, "docker", "all").map(({ name }) => name)).toEqual(["ann"]);
    expect(visibleUsers(users, "/var", "all").map(({ name }) => name)).toEqual(["www-data"]);
    expect(visibleUsers(users, "фтт", "all").map(({ name }) => name)).toEqual(["ann"]);
  });

  it("counts those whose primary group it is as members", () => {
    const web = group("web", { members: ["ann"], primaryOf: ["bob", "ann"] });
    expect(membersOf(web)).toEqual(["bob", "ann"]);
    expect(visibleGroups([web, group("sudo", { gid: 27, system: true })], "bob", "all")).toEqual([web]);
    expect(visibleGroups([web, group("sudo", { gid: 27, system: true })], "", "regular")).toEqual([web]);
  });

  it("names the groups that give full control", () => {
    expect(powerOf(["web", "docker", "sudo", "wheel"])).toEqual(["docker", "sudo", "wheel"]);
  });
});

describe("sign-in", () => {
  it("lets the shell speak first and never calls the unknown allowed", () => {
    const cases: [AccountUser, AccountLogin | null, LoginWord][] = [
      [user("ann"), null, "unknown"], [user("ann"), login("open"), "open"], [user("ann"), login("keyOnly"), "keyOnly"],
      [user("ann", { shellState: "noLogin" }), null, "shell"], [user("ann", { shellState: "missing" }), login("open"), "shellMissing"],
    ];
    for (const [who, state, wanted] of cases) expect(loginWord(who, state)).toBe(wanted);
  });

  it("explains every state in both languages", () => {
    const states: LoginState[] = ["open", "keyOnly", "locked", "expired", "noPassword", "unknown"];
    for (const language of ["ru", "en"] as const) {
      setLanguage(language);
      const notes = [
        ...states.map((state) => loginNote(user("ann"), login(state, "2026-12-25"))), loginNote(user("ann"), null),
        loginNote(user("ann", { shellState: "noLogin" }), null), loginNote(user("ann", { shellState: "missing" }), null),
      ];
      expect(new Set(notes).size, language).toBe(notes.length);
      for (const note of notes) {
        expect(note).not.toMatch(/accounts\.\w|[{}]/u);
        expect(/[а-яё]/iu.test(note), note).toBe(language === "ru");
      }
    }
  });

  it("finds the state of a user and knows when asking again is up to the person", () => {
    const read = { status: "read", logins: [login("locked")] } as const;
    expect(loginOf(user("ann"), { status: "read", logins: [login("locked")] })?.state).toBe("locked");
    expect(loginOf(user("bob"), { ...read, logins: [...read.logins] })).toBeNull();
    expect(needsUser({ status: "unknown", reason: "passwordRejected", detail: "" })).toBe(true);
    expect(needsUser({ ...read, logins: [] })).toBe(false);
    expect(needsUser(null)).toBe(false);
  });

  it("offers to unlock what the account itself closes and to lock what is still open", () => {
    for (const state of ["locked", "expired", "noPassword"] as const) expect([canUnlock(login(state)), canLock(login(state))]).toEqual([true, false]);
    for (const state of ["open", "keyOnly", "unknown"] as const) expect([canUnlock(login(state)), canLock(login(state))]).toEqual([false, true]);
    expect([canUnlock(null), canLock(null)]).toEqual([false, true]);
    // `passwd -l` на сервере с PAM: пароль закрыт, а ключ пускает.
    const half = login("keyOnly", null, { passwordLocked: true });
    expect([canUnlock(half), canLock(half)]).toEqual([true, true]);
  });

  it("promises that a new password opens nothing only where that is so", () => {
    expect(passwordEffect(login("locked", null, { passwordLocked: true }))).toBe("staysClosed");
    expect(passwordEffect(login("keyOnly", null, { passwordLocked: true }))).toBe("staysClosed");
    expect(passwordEffect(login("expired", "2026-01-01", { expired: true }))).toBe("staysClosed");
    // Пароль не задавали, а sshd без PAM не пускает и по ключу.
    expect(passwordEffect(login("locked"))).toBe("opens");
    for (const state of ["open", "keyOnly", "noPassword"] as const) expect(passwordEffect(login(state))).toBeNull();
    expect(passwordEffect(null)).toBeNull();
  });
});

describe("limits and questions", () => {
  it("says why a user cannot be deleted", () => {
    expect(userLimit(user("root", { protection: "root", system: true }))).toBe("isRoot");
    expect(userLimit(user("ann", { protection: "active" }))).toBe("isActive");
    expect(userLimit(user("net", { local: false }))).toBe("isNetwork");
    expect(userLimit(user("www-data", { system: true }))).toBe("isSystem");
    expect(userLimit(user("bob"))).toBeNull();
  });

  it("tells what is added and what is removed", () => {
    expect(groupChange(["sudo", "docker"], ["docker", "audio"])).toEqual({ added: ["audio"], removed: ["sudo"] });
  });

  it("warns about sessions, cron and the expiry that locking replaces", () => {
    const question = lockQuestion(user("ann"), login("open", "2027-01-01"));
    expect(words(question.text)).toMatch(/SSH-ключу.*сеансы.*cron.*2027-01-01/u);
    expect(words(lockQuestion(user("ann"), login("open")).text)).not.toContain("Срок");
  });

  it("names the members of a group and says that a package made it", () => {
    const question = groupRemovalQuestion(group("docker", { gid: 998, members: ["ann"], system: true }));
    expect(words(question.text)).toMatch(/ann.*998.*пакет/u);
    expect(words(groupRemovalQuestion(group("web")).text)).toContain("Участников у группы нет");
  });

  it("asks for consent as a dangerous question only when the server wants it", () => {
    const admin = consentQuestion({ status: "adminAccessAtRisk", groups: ["ops"] }, "ann");
    expect(admin?.danger).toBe(true);
    expect(words(admin?.text ?? [])).toMatch(/ann.*ops/u);
    expect(consentQuestion({ status: "ownPassword" }, "ann")?.danger).toBe(true);
    expect(consentQuestion({ status: "done" }, "ann")).toBeNull();
  });
});

describe("outcomes", () => {
  it("words every outcome in both languages and marks what went wrong", () => {
    const outcomes: [AccountOutcome, boolean][] = [
      [{ status: "done" }, false], [{ status: "passwordOnly" }, true], [{ status: "keyOnly" }, false], [{ status: "stillClosed" }, false],
      [{ status: "ownPassword" }, true], [{ status: "rolledBack", detail: "x" }, true],
      [{ status: "homeKept", path: "/home/ann", reason: "mounted", detail: "" }, true],
      [{ status: "partlyChanged", groups: [], detail: "" }, true], [{ status: "createdPartly", missing: ["password", "groups"], detail: "x" }, true],
      [{ status: "unverified", detail: "" }, true],
    ];
    for (const language of ["ru", "en"] as const) {
      setLanguage(language);
      const texts = outcomes.map(([outcome, failed]) => {
        const notice = outcomeNotice(outcome, "locked", "ann");
        expect(notice.failed, outcome.status).toBe(failed);
        return words(notice.text);
      });
      expect(new Set(texts).size, language).toBe(texts.length);
      for (const text of texts) {
        expect(text).toContain("ann");
        expect(text).not.toMatch(/accounts\.\w|[{}]/u);
        expect(/[а-яё]/iu.test(text), text).toBe(language === "ru");
      }
    }
  });

  it("names what a created user lacks and why the folder stayed", () => {
    const partly = words(outcomeNotice({ status: "createdPartly", missing: ["password"], detail: "BAD PASSWORD" }, "created", "ann").text);
    expect(partly).toMatch(/создан, но.*Пароль не поставлен.*BAD PASSWORD/u);
    expect(obstacleWords("shared", "twin")).toContain("twin");
    for (const reason of ["shallow", "link", "missing", "notFolder", "pathLink", "system", "notOwned", "mountsUnknown", "mounted", "failed"] as const) {
      expect(i18n.global.te(`accounts.obstacle.${reason}`)).toBe(true);
    }
  });
});
