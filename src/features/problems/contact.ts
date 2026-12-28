/**
 * Есть ли связь с подключёнными серверами. Чистые функции от прежнего
 * состояния и ответа очередной проверки.
 *
 * Одна неудача ещё ничего не значит: соединение могло оборваться, а сеть после
 * сна появляется не сразу. Связь потеряна, когда не удались две проверки подряд.
 * Если не ответил никто, дело, похоже, в сети этого компьютера, и сообщение об
 * этом одно.
 */

/** Связь с одним сервером. */
export interface Contact {
  /** Когда он последний раз ответил; `null` — в этом сеансе ещё ни разу. */
  okAt: number | null;
  /** С каких пор он молчит. */
  since: number | null;
  /** Конец первой из неудач, которые считаются подряд. */
  chainAt: number | null;
  /** Две проверки подряд не удались. */
  lost: boolean;
  /** О потере связи именно с ним уже сказано. */
  own: boolean;
  /** Без человека к нему не подключиться: до возвращения пользователя его не проверяют. */
  waiting: boolean;
}

/** Связь со всеми подключёнными серверами. */
export interface Contacts {
  servers: ReadonlyMap<string, Contact>;
  /** С каких пор не отвечает никто; `null` — кто-то отвечает или это ещё не ясно. */
  networkSince: number | null;
}

export const noContacts: Contacts = { servers: new Map(), networkSince: null };
const unknown: Contact = { okAt: null, since: null, chainAt: null, lost: false, own: false, waiting: false };

/** Через сколько после первой неудачи проверить ещё раз. */
export const recheckMs = 60_000;
/** Сколько должно пройти до начала второй проверки: части признаков читаются одна за другой. */
const minGapMs = recheckMs - 5000;
/** Проверка, начатая позже, — не вторая подряд: между ними компьютер спал. */
const maxGapMs = 3 * 60_000;
/** Дольше этого без ответа сервер не остаётся, если компьютер не спал. */
const awakeMs = 10 * 60_000;

/** Связь с этим сервером. */
export function contactOf(contacts: Contacts, serverId: string): Contact {
  return contacts.servers.get(serverId) ?? unknown;
}

/** Неудачная проверка. Сервер, который молчит, держит её долго, поэтому начало и конец — разное время. */
export interface Attempt {
  from: number;
  at: number;
}

/** Меняет запись об одном сервере. */
function put(contacts: Contacts, serverId: string, change: Partial<Contact>): Contacts {
  return { ...contacts, servers: new Map(contacts.servers).set(serverId, { ...contactOf(contacts, serverId), ...change }) };
}

/** Сервер ответил: молчание других — их собственное. Если до этого не отвечал никто, остальных надо проверить заново. */
export function answered(contacts: Contacts, serverId: string, at: number): Contacts {
  const next = put(contacts, serverId, { ...unknown, okAt: at });
  if (next.networkSince === null) return judged(next);
  const servers = new Map([...next.servers].map(([id, contact]) => [id, contact.lost && !contact.own ? { ...contact, lost: false, chainAt: null } : contact] as const));
  return { servers, networkSince: null };
}

/**
 * Проверка не удалась. `needsPerson` — вторую без человека не провести: связь
 * сама не вернётся. Но если сервер давно не отвечал, соединение закрылось, пока
 * компьютер спал, и говорить не о чем: вопрос подождёт пользователя.
 */
export function failed(contacts: Contacts, serverId: string, { from, at }: Attempt, needsPerson: boolean): Contacts {
  const { okAt, since, chainAt, lost } = contactOf(contacts, serverId);
  if (needsPerson) {
    const isAwake = okAt !== null && at - okAt < awakeMs;
    return judged(put(contacts, serverId, isAwake || lost ? { waiting: true, lost: true, since: since ?? from } : { waiting: true, since: null, chainAt: null }));
  }
  if (lost) return contacts;
  const gap = chainAt === null ? null : from - chainAt;
  if (gap !== null && gap < minGapMs) return contacts;
  if (gap === null || gap > maxGapMs) return put(contacts, serverId, { since: gap === null ? (since ?? from) : from, chainAt: at });
  return judged(put(contacts, serverId, { lost: true }));
}

/** Сервер отклонил вход: он на месте, но связи с ним больше нет, и сеть ни при чём. */
export function rejected(contacts: Contacts, serverId: string, at: number): Contacts {
  return put(contacts, serverId, { lost: true, own: true, since: contactOf(contacts, serverId).since ?? at });
}

/** Решает, о чём сказать: о молчащих серверах по отдельности или обо всех сразу. */
function judged(contacts: Contacts): Contacts {
  const { servers, networkSince } = contacts;
  const silent = [...servers.values()].filter(({ lost, own }) => lost && !own);
  if (networkSince !== null || !silent.length) return contacts;
  const earliest = Math.min(...silent.map(({ since }) => since ?? Infinity));
  // Те, кого до возвращения пользователя не проверяют, ничего не расскажут.
  const others = [...servers.values()].filter(({ lost, waiting }) => !lost && !waiting);
  const isHealthy = others.some(({ since, okAt }) => since === null && okAt !== null && okAt >= earliest);
  const known = [...servers.values()].filter(({ lost, waiting }) => lost || !waiting);
  if (!isHealthy && known.length > 1) {
    // Остальные ещё не проверены: ответ придёт вместе с их проверкой.
    if (others.some(({ since }) => since === null)) return contacts;
    return { servers, networkSince: Math.min(...known.map(({ since }) => since ?? Infinity)) };
  }
  return { networkSince, servers: new Map([...servers].map(([id, contact]) => [id, contact.lost ? { ...contact, own: true } : contact] as const)) };
}

/** Пользователь вернулся: теперь на вопросы есть кому ответить. */
export function returned(contacts: Contacts): Contacts {
  if (![...contacts.servers.values()].some(({ waiting }) => waiting)) return contacts;
  return { ...contacts, servers: new Map([...contacts.servers].map(([id, contact]) => [id, { ...contact, waiting: false }] as const)) };
}

/** Забывает серверы, от которых отключились. */
export function forgotten(contacts: Contacts, isConnected: (serverId: string) => boolean): Contacts {
  const servers = new Map([...contacts.servers].filter(([id]) => isConnected(id)));
  if (servers.size === contacts.servers.size) return contacts;
  return { servers, networkSince: servers.size ? contacts.networkSince : null };
}

/** О чём сказать: с каких пор нет связи с каждым из серверов; `null` вместо сервера — ни с одним. */
export function lossesOf({ servers, networkSince }: Contacts): ReadonlyMap<string | null, number> {
  const own = [...servers].flatMap(([id, { own: told, since }]) => (told && since !== null ? [[id, since] as const] : []));
  return new Map<string | null, number>([...(networkSince === null ? [] : [[null, networkSince] as const]), ...own]);
}
