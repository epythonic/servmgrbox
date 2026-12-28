/** Проверки связи с серверами: когда она потеряна, один сервер пропал или сеть, и что бывает после сна. */
import { describe, expect, it } from "vitest";
import { answered, contactOf, failed as failedAttempt, forgotten, lossesOf, noContacts, rejected, returned, type Contacts } from "./contact";

const minute = 60_000;

/** Неудача, которая стала ясна сразу. */
const failed = (contacts: Contacts, id: string, at: number, needsPerson: boolean): Contacts => failedAttempt(contacts, id, { from: at, at }, needsPerson);
/** Серверы, которые ответили в этот миг. */
const online = (at: number, ...ids: string[]): Contacts => ids.reduce((contacts, id) => answered(contacts, id, at), noContacts);
/** О чём сказано: сервер (`null` — ни один не отвечает) и с каких пор. */
const told = (contacts: Contacts): unknown[] => [...lossesOf(contacts)];

describe("the connection", () => {
  it("is not lost after one failure", () => {
    const once = failed(online(0, "a"), "a", minute, false);
    expect(told(once)).toEqual([]);
    // Вторая часть признаков читается сразу после первой: это та же неудача.
    expect(told(failed(once, "a", minute + 5000, false))).toEqual([]);
    expect(contactOf(answered(once, "a", 2 * minute), "a").since).toBeNull();
  });

  it("is lost after two failures in a row", () => {
    const twice = failed(failed(online(0, "a"), "a", minute, false), "a", 2 * minute, false);
    expect(told(twice)).toEqual([["a", minute]]);
    expect(told(answered(twice, "a", 20 * minute))).toEqual([]);
  });

  it("is lost when a silent server holds every attempt for minutes", () => {
    const once = failedAttempt(online(0, "a"), "a", { from: minute, at: 3 * minute }, false);
    // Вторая началась через минуту после конца первой, а кончилась намного позже.
    expect(told(failedAttempt(once, "a", { from: 4 * minute, at: 8 * minute }, false))).toEqual([["a", minute]]);
    // Другая часть читалась следом: она ничего не добавила, хоть и тянулась долго.
    expect(told(failedAttempt(once, "a", { from: 3 * minute, at: 5 * minute }, false))).toEqual([]);
  });

  it("is lost for one server while the others answer", () => {
    let contacts = failed(online(0, "a", "b"), "a", minute, false);
    contacts = answered(contacts, "b", minute + 2000);
    expect(told(failed(contacts, "a", 2 * minute, false))).toEqual([["a", minute]]);
  });

  it("waits for the others before it blames the network", () => {
    let contacts = failed(online(0, "a", "b"), "a", minute, false);
    contacts = failed(contacts, "a", 2 * minute, false);
    // Сервер `b` с тех пор не проверяли: пропал один или все, ещё не ясно.
    expect(told(contacts)).toEqual([]);
    expect(told(answered(contacts, "b", 2 * minute + 1000))).toEqual([["a", minute]]);
    contacts = failed(contacts, "b", 2 * minute + 1000, false);
    expect(told(failed(contacts, "b", 3 * minute + 1000, false))).toEqual([[null, minute]]);
  });

  it("is lost for everyone at once when the network is gone", () => {
    const ids = ["a", "b", "c", "d", "e"];
    let contacts = online(0, ...ids);
    for (const at of [minute, 2 * minute]) for (const id of ids) contacts = failed(contacts, id, at, false);
    expect(told(contacts)).toEqual([[null, minute]]);
    // Ответил один: сеть вернулась, а об остальных решает новая проверка.
    contacts = answered(contacts, "c", 10 * minute);
    expect(told(contacts)).toEqual([]);
    for (const at of [10 * minute + 1000, 11 * minute + 1000]) contacts = failed(contacts, "d", at, false);
    // `d` молчит с самого начала, а не со второй проверки.
    expect(told(contacts)).toEqual([["d", minute]]);
  });

  it("is not lost when the computer has slept between the failures", () => {
    const before = failed(online(0, "a"), "a", minute, false);
    const awake = failed(before, "a", 61 * minute, false);
    expect(told(awake)).toEqual([]);
    expect(told(answered(awake, "a", 62 * minute))).toEqual([]);
    expect(told(failed(awake, "a", 62 * minute, false))).toEqual([["a", 61 * minute]]);
  });

  it("is lost at once when only a person can restore it", () => {
    const lost = failed(online(0, "a"), "a", 5 * minute, true);
    expect(told(lost)).toEqual([["a", 5 * minute]]);
    expect(contactOf(lost, "a").waiting).toBe(true);
    expect(contactOf(returned(lost), "a").waiting).toBe(false);
    // После сна говорить не о чем: соединение закрылось, пока спал сам компьютер.
    const slept = failed(online(0, "a", "b"), "a", 480 * minute, true);
    expect(told(slept)).toEqual([]);
    expect(contactOf(slept, "a").waiting).toBe(true);
    // Он ничего не расскажет и об остальных решать не мешает.
    expect(told(failed(failed(slept, "b", 481 * minute, false), "b", 482 * minute, false))).toEqual([["b", 481 * minute]]);
  });

  it("is lost with one server when it rejects the login", () => {
    expect(told(rejected(online(0, "a", "b"), "a", minute))).toEqual([["a", minute]]);
  });

  it("is forgotten together with the session", () => {
    let contacts = online(0, "a", "b");
    for (const at of [minute, 2 * minute]) for (const id of ["a", "b"]) contacts = failed(contacts, id, at, false);
    expect(told(forgotten(contacts, (id) => id === "a"))).toEqual([[null, minute]]);
    expect(told(forgotten(contacts, () => false))).toEqual([]);
  });
});
