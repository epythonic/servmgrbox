/** Проверки правил экрана «SSH-ключи»: поиск, слова о ключе и вопрос об удалении на обоих языках. */
import { beforeEach, describe, expect, it } from "vitest";
import type { AuthorizedKey, KeyList, KeyObstacle, KeyVerdict, SshdSettings } from "@/shared/api/models";
import { setLanguage } from "@/shared/i18n";
import { dangerOf, expiryText, explanations, keyName, kindText, limitLines, looksPrivate, placeOf, removalQuestion, risksOf, verdictWords, visibleKeys } from "./keys";

/** Рабочий ключ с этим комментарием; отпечаток — от комментария. */
function key(comment: string, change: Partial<AuthorizedKey> = {}): AuthorizedKey {
  return {
    id: `id-${comment}`, kind: "ssh-ed25519", bits: 256, fingerprint: `SHA256:${comment}`, comment, options: "",
    limits: { from: null, command: null, expires: null, authority: false, restricted: false },
    unknownOptions: [], verdict: { kind: "works" }, sure: (change.verdict?.kind ?? "works") === "works", own: "no", ...change,
  };
}

/** Список с этими ключами на обычном сервере. */
function listing(...keys: AuthorizedKey[]): KeyList {
  return { keys, program: "openssh", obstacle: null, otherLines: 0, hidden: 0, missing: false };
}

const settings: SshdSettings = {
  keyFiles: [".ssh/authorized_keys"], keyCommand: false, pubkey: true, keyAlone: true, password: true,
  strictModes: true, requiredRsaSize: 1024, algorithms: [],
};
const verdicts: KeyVerdict[] = [
  { kind: "works" }, { kind: "commandOnly" }, { kind: "authority" }, { kind: "expired" }, { kind: "badOptions" },
  { kind: "badExpiry" }, { kind: "tooShort", required: 2048 }, { kind: "algorithm" }, { kind: "unknown" },
];

beforeEach(() => { setLanguage("ru"); });

describe("keys in words", () => {
  it("finds a key by its comment, type, fingerprint and options", () => {
    const keys = [key("anna@laptop"), key("backup", { kind: "ssh-rsa", bits: 3072, options: "from=\"10.0.0.1\"" })];
    for (const [query, found] of [["ANNA", 1], ["rsa 3072", 1], ["SHA256:back", 1], ["10.0.0", 1], ["", 2], ["nobody", 0]] as const) {
      expect(visibleKeys(keys, query).length, query).toBe(found);
    }
  });

  it("names the key and its type", () => {
    expect(keyName(key(""))).toBe("SHA256:");
    expect([
      kindText({ kind: "ssh-ed25519", bits: 256 }), kindText({ kind: "ssh-rsa", bits: 4096 }),
      kindText({ kind: "ecdsa-sha2-nistp521", bits: 521 }), kindText({ kind: "sk-ssh-ed25519@openssh.com", bits: 256 }),
      kindText({ kind: "ssh-new", bits: null }),
    ]).toEqual(["Ed25519", "RSA 4096", "ECDSA 521", "Ed25519-SK", "ssh-new"]);
  });

  it("names every verdict in both languages and its own way", () => {
    for (const language of ["ru", "en"] as const) {
      setLanguage(language);
      const short = verdicts.map((verdict) => verdictWords(key("a", { verdict }), null, settings).text);
      const long = verdicts.slice(1).map((verdict) => explanations(key("a", { verdict })).join(" "));
      expect(new Set(short).size, language).toBe(verdicts.length);
      expect(new Set(long).size, language).toBe(verdicts.length - 1);
      for (const text of [...short, ...long]) {
        expect(text, language).not.toMatch(/keys\.|[{}]/u);
        expect(/[а-яё]/iu.test(text), text).toBe(language === "ru");
      }
    }
    expect(explanations(key("a"))).toEqual([]);
  });

  it("does not promise entry past an obstacle or a second method", () => {
    const obstacle: KeyObstacle = { kind: "pubkeyOff" };
    expect(verdictWords(key("a"), obstacle, settings)).toEqual({ text: "помеха для всех ключей", tone: "bad" });
    // Собственная ошибка ключа за помехой не прячется.
    expect(verdictWords(key("a", { verdict: { kind: "expired" } }), obstacle, settings).text).toBe("срок прошёл");
    expect(verdictWords(key("a"), null, { ...settings, keyAlone: false })).toEqual({ text: "одного ключа мало", tone: "muted" });
    // Настройки неизвестны: обещать вход нельзя.
    expect(verdictWords(key("a"), null, null)).toEqual({ text: "должен пустить", tone: "good" });
    expect(verdictWords(key("a", { verdict: { kind: "unknown" } }), null, null).tone).toBe("muted");
  });

  it("tells an unknown option from an unknown type and missing facts", () => {
    const unknown = { verdict: { kind: "unknown" } } as const;
    expect(explanations(key("a", { ...unknown, unknownOptions: ["brand-new"] }))[0]).toContain("brand-new");
    expect(explanations(key("a", { ...unknown, bits: null }))[0]).toContain("вида ключа");
    expect(explanations(key("a", unknown))[0]).toContain("не хватает");
  });

  it("shows the limits as they are, with the time as it was written", () => {
    const limits = { from: "10.0.0.0/8", command: "backup --all", expires: { at: "2030-01-02T03:04:00", utc: true }, authority: false, restricted: false };
    const lines = limitLines(key("a", { limits }));
    expect(lines.map(({ id }) => id)).toEqual(["command", "from", "expires"]);
    expect(lines[2]?.value).toMatch(/2030.*0?3:04.*UTC/u);
    expect(expiryText({ at: "2030-01-02T03:04:00", utc: false })).toContain("по часам сервера");
  });

  it("knows the folder of a path and a private key", () => {
    expect([placeOf("/home/u/.ssh"), placeOf("/home")]).toEqual([{ path: "/home/u", entry: ".ssh" }, { path: "/", entry: "home" }]);
    for (const text of ["-----BEGIN OPENSSH PRIVATE KEY-----", "-----BEGIN RSA PRIVATE KEY-----", "PuTTY-User-Key-File-3: ssh-ed25519"]) expect(looksPrivate(text), text).toBe(true);
    // Слова в комментарии открытого ключа закрытым его не делают.
    expect(looksPrivate("ssh-ed25519 AAAA my private key laptop")).toBe(false);
    // Тело закрытого ключа узнаётся и без заголовка.
    expect(looksPrivate("b3BlbnNzaC1rZXktdjEAAAAABG5vbmU")).toBe(true);
  });
});

describe("the question before a removal", () => {
  /** Вопрос об удалении первого ключа списка. */
  function ask(known: SshdSettings | null, ...keys: AuthorizedKey[]) {
    const [first] = keys;
    if (!first) throw new Error("no key");
    const list = listing(...keys);
    const danger = dangerOf(first, list, known);
    const question = removalQuestion(first, list, danger);
    return { danger, risks: risksOf(danger), title: question.title, text: question.text.join(" "), red: question.danger };
  }

  it("is ordinary for an ordinary key", () => {
    const question = ask(settings, key("a"), key("b"));
    expect(question).toMatchObject({ risks: [], title: "Удалить ключ?", red: false });
    expect(question.text).toContain("больше не получится");
    expect(question.text).toContain("SHA256:a");
  });

  it("warns about the key of the connection", () => {
    expect(ask(settings, key("a", { own: "yes" }), key("b"))).toMatchObject({ risks: ["own"], title: "Удалить ключ этого подключения?", red: true });
    const unknown = ask(settings, key("a", { own: "unknown" }), key("b"));
    expect(unknown).toMatchObject({ risks: ["own"], red: true });
    expect(unknown.text).toContain("Возможно");
  });

  it("warns about the last key and says what is known about the password", () => {
    const useless = [key("b", { verdict: { kind: "expired" } }), key("c", { verdict: { kind: "commandOnly" } }), key("d", { verdict: { kind: "authority" } })];
    for (const [known, words] of [
      [settings, "по паролю этому пользователю разрешён"],
      [{ ...settings, password: false }, "по паролю этому пользователю закрыт"],
      [null, "неизвестно"],
    ] as const) {
      const question = ask(known, key("a"), ...useless);
      expect(question).toMatchObject({ risks: ["last"], red: true });
      expect(question.title).toContain("последний");
      expect(question.text).toContain(words);
    }
    // Ключ, который пустит не отсюда или неизвестно пустит ли, доступа не обещает.
    for (const doubtful of [key("b", { verdict: { kind: "unknown" } }), key("b", { sure: false })]) {
      const question = ask(settings, key("a"), doubtful);
      expect(question).toMatchObject({ risks: ["last"], red: true });
      expect(question.text).toContain("нельзя сказать");
    }
  });

  it("asks once about both dangers", () => {
    const question = ask(null, key("a", { own: "yes" }));
    expect(question.risks).toEqual(["own", "last"]);
    expect(question.text).toContain("вошло само приложение");
    expect(question.text).toContain("не останется");
  });

  it("knows that a twin keeps the access", () => {
    const twin = key("again", { fingerprint: "SHA256:a", own: "yes" });
    const question = ask(settings, key("a", { own: "yes" }), twin);
    expect(question).toMatchObject({ risks: [], red: false });
    expect(question.text).toContain("в другой строке");
    // Близнец для другого адреса и просроченный доступа не сохраняют.
    const elsewhere = ask(settings, key("a", { own: "yes" }), { ...twin, sure: false }, key("c"));
    expect(elsewhere.risks).toEqual(["own"]);
    expect(elsewhere.text).not.toContain("в другой строке");
    expect(ask(settings, key("a", { own: "yes" }), { ...twin, verdict: { kind: "expired" }, sure: false }, key("c")).risks).toEqual(["own"]);
  });

  it("does not call a key the last one when some keys are not shown", () => {
    const list = { ...listing(key("a")), hidden: 3 };
    expect(dangerOf(key("a"), list, null).last).toBe(false);
  });
});
