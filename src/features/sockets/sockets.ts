/**
 * Открытые порты и соединения для показа: строки списка, слова об адресах и
 * программах, поиск и порядок. К серверу не обращается.
 */
import type { Listener, SocketContainer, SocketCount, SocketList, SocketPeer, SocketProgram, SocketProtocol, SystemdUnit } from "@/shared/api/models";
import { i18n } from "@/shared/i18n";

/** Через сколько экран перечитывает порты сам. */
export const refreshPeriodMs = 10_000;
/** Сколько строк списка показывать сразу. */
export const pageSize = 300;

/** Списки экрана: открытые порты и соединения самого сервера с другими. */
export const socketTabs = ["ports", "outgoing"] as const;
export type SocketTab = (typeof socketTabs)[number];

/** Что известно о программах портов. Ключ — номер сокета. */
export interface ProgramKnowledge {
  programs: ReadonlyMap<string, readonly SocketProgram[]>;
  /** Сокеты, о которых уже спросили root: чего нет в `programs`, того сервер не сообщил. */
  asked: ReadonlySet<string>;
  /** Сокеты, программы которых прочитал root: это было не в последнее чтение. */
  asRoot: ReadonlySet<string>;
  /** Root недоступен: чужих программ не узнать. */
  denied: boolean;
  /** Чтение от root не удалось: доступен ли он, неизвестно. */
  failed: boolean;
  /** Идёт чтение от root. */
  reading: boolean;
}

/** Почему программа не названа. */
export type ProgramGap = "rootOnly" | "failed" | "unseen" | "reading" | "notAsked";

/** Строка списка: порт со всеми адресами, на которых его ждёт одна программа. */
export interface PortRow {
  key: string;
  protocol: SocketProtocol;
  port: number;
  listeners: Listener[];
  /** Имена программ без повторов и число процессов. */
  programs: { name: string; processes: number }[];
  /** Почему программ нет; `null`, если хоть одна названа. */
  gap: ProgramGap | null;
  /** Программы названы по чтению от root, которое не повторяется каждый раз. */
  readAsRoot: boolean;
  units: SystemdUnit[];
  owners: string[];
  container: SocketContainer | null;
  total: SocketCount;
  /** Разных адресов может быть и меньше, чем в `total`. */
  addressesAtMost: boolean;
  peers: SocketPeer[];
}

/** Значения без повторов, по порядку появления. */
function unique<T>(values: readonly T[]): T[] {
  return [...new Set(values)];
}

/** Единицы systemd без повторов. */
function distinctUnits(holders: readonly { unit: SystemdUnit | null }[]): SystemdUnit[] {
  const met = new Map<string, SystemdUnit>();
  for (const { unit } of holders) if (unit) met.set(`${unit.name} ${String(unit.user)}`, unit);
  return [...met.values()];
}

/** Программы, прочитанные от имени пользователя соединения и от root, вместе. */
export function knowledgeOf(list: SocketList, asRoot: ReadonlyMap<string, readonly SocketProgram[]>, asked: ReadonlySet<string>, root: Pick<ProgramKnowledge, "denied" | "failed" | "reading">): ProgramKnowledge {
  const programs = new Map(asRoot);
  const own = new Map<string, SocketProgram[]>();
  for (const program of list.programs) own.set(program.socket, [...(own.get(program.socket) ?? []), program]);
  for (const [socket, found] of own) if (!programs.has(socket) || list.allPrograms) programs.set(socket, found);
  if (list.allPrograms) return { programs, asRoot: new Set(), asked: new Set(list.listeners.map(({ socket }) => socket)), denied: false, failed: false, reading: root.reading };
  return { programs, asRoot: new Set(asRoot.keys()), asked, ...root };
}

/**
 * Есть ли среди портов такие, о программе которых ещё не спрашивали root.
 * Временные порты UDP не в счёт: их открывает любой запрос имени, и sudo
 * запускался бы при каждом обновлении.
 */
export function needsOwners(list: SocketList, asked: ReadonlySet<string>): boolean {
  if (list.allPrograms) return false;
  const own = new Set(list.programs.map(({ socket }) => socket));
  return list.listeners.some(({ protocol, port, socket }) => !(protocol === "udp" && port >= 32_768) && !own.has(socket) && !asked.has(socket));
}

/** Почему о программе сокета нечего сказать; `null`, если она известна. */
function gapOf(socket: string, { programs, asked, denied, failed, reading }: ProgramKnowledge): ProgramGap | null {
  if (programs.has(socket)) return null;
  if (asked.has(socket)) return "unseen";
  if (reading) return "reading";
  if (denied) return "rootOnly";
  return failed ? "failed" : "notAsked";
}

/** Складывает программы нескольких сокетов: процесс, который держит и IPv4, и IPv6, считается один раз. */
function mergePrograms(sockets: readonly (readonly SocketProgram[])[]): { name: string; processes: number }[] {
  const processes = new Map<string, Set<number>>();
  for (const { name, pids } of sockets.flat()) processes.set(name, new Set([...(processes.get(name) ?? []), ...pids]));
  return [...processes].map(([name, pids]) => ({ name, processes: pids.size }));
}

/** Складывает клиентов нескольких адресов порта: один и тот же мог прийти на каждый. */
function mergePeers(listeners: readonly Listener[]): SocketPeer[] {
  const merged = new Map<string, SocketPeer>();
  for (const peer of listeners.flatMap(({ peers }) => peers)) {
    const met = merged.get(peer.address);
    if (!met) { merged.set(peer.address, peer); continue; }
    const states = new Map(met.states.map(({ state, count }) => [state, count]));
    for (const { state, count } of peer.states) states.set(state, (states.get(state) ?? 0) + count);
    merged.set(peer.address, { ...met, count: met.count + peer.count, states: [...states].map(([state, count]) => ({ state, count })) });
  }
  return [...merged.values()].sort((one, other) => other.count - one.count);
}

/**
 * Складывает счёт соединений. Если перечислены не все клиенты, число адресов —
 * только верхняя граница: общие для двух адресов порта посчитаны дважды.
 */
function addCounts(listeners: readonly Listener[], peers: readonly SocketPeer[]): Pick<PortRow, "total" | "addressesAtMost"> {
  const sum = (part: keyof SocketCount): number => listeners.reduce((total, listener) => total + listener.total[part], 0);
  const total = { active: sum("active"), opening: sum("opening"), closing: sum("closing"), addresses: sum("addresses") };
  if (!unlisted(total, peers)) return { total: { ...total, addresses: peers.length }, addressesAtMost: false };
  return { total, addressesAtMost: listeners.filter((listener) => listener.total.addresses).length > 1 };
}

/** Ведут ли порты в разные контейнеры: у одного контейнера бывает по адресу IPv4 и IPv6. */
function apart(one: Listener, other: Listener): boolean {
  const [here, there] = [one.container?.address, other.container?.address];
  return Boolean(here && there && here !== there && here.includes(":") === there.includes(":"));
}

/**
 * Строки списка по номеру порта. Адреса одного порта — одна строка, если всё
 * известное о них совпадает: иначе программа одного адреса досталась бы другому.
 */
export function rowsOf(list: SocketList, knowledge: ProgramKnowledge): PortRow[] {
  const groups: Listener[][] = [];
  /** Строки с одинаковыми сведениями; больше одной бывает только у разных контейнеров. */
  const alike = new Map<string, Listener[][]>();
  for (const listener of list.listeners) {
    const names = (knowledge.programs.get(listener.socket) ?? []).map(({ name }) => name).sort();
    const same = JSON.stringify([listener.protocol, listener.port, listener.owner.id, listener.unit, listener.container?.id, listener.container?.port, names]);
    const known = alike.get(same) ?? [];
    const group = known.find((listeners) => !listeners.some((met) => apart(met, listener)));
    if (group) { group.push(listener); continue; }
    const fresh = [listener];
    groups.push(fresh);
    alike.set(same, [...known, fresh]);
  }
  const taken = new Set<string>();
  return groups.flatMap((listeners): PortRow[] => {
    const [first] = listeners;
    if (!first) return [];
    const known = listeners.map(({ socket }) => knowledge.programs.get(socket) ?? []);
    const programs = mergePrograms(known);
    const peers = mergePeers(listeners);
    // Один адрес могут делить разные программы, например порт 5353 UDP.
    const place = placeOf(first);
    let key = place;
    for (let next = 2; taken.has(key); next += 1) key = `${place}#${String(next)}`;
    taken.add(key);
    return [{
      key,
      protocol: first.protocol, port: first.port, listeners, programs,
      gap: programs.length ? null : gapOf(first.socket, knowledge),
      readAsRoot: listeners.some(({ socket }) => knowledge.asRoot.has(socket)),
      units: distinctUnits([...listeners, ...known.flat()]),
      owners: unique(listeners.map(({ owner }) => owner.name ?? String(owner.id))),
      container: first.container ?? known.flat().find(({ container }) => container)?.container ?? null,
      ...addCounts(listeners, peers),
      peers,
    }];
  });
}

/** Место порта: по нему строка находится и после перезапуска программы. */
function placeOf({ protocol, port, address }: Listener): string {
  return `${protocol}/${String(port)}/${address}`;
}

/** Строка с этим ключом. Адреса порта могли с тех пор разойтись по строкам или сойтись в одну. */
export function rowNamed(rows: readonly PortRow[], key: string): PortRow | null {
  return rows.find((row) => row.key === key)
    ?? rows.find((row) => row.listeners.some((listener) => placeOf(listener) === key.split("#")[0]))
    ?? null;
}

/** Название порта: «443 TCP». */
export function portTitle({ port, protocol }: Pick<PortRow, "port" | "protocol">): string {
  return `${String(port)} ${protocol.toUpperCase()}`;
}

/** Название порта по ключу строки, которой уже нет. */
export function titleOfKey(key: string): string {
  const [protocol = "", port = ""] = key.split("/");
  return `${port} ${protocol.toUpperCase()}`;
}

/** Доступен ли порт не только самому серверу. */
export function isWide({ listeners }: PortRow): boolean {
  return listeners.some(({ scope }) => scope !== "loopback");
}

/** На каких адресах ждёт порт, словами. */
export function scopeText({ listeners }: PortRow): string {
  const { t } = i18n.global;
  const everywhere = listeners.filter(({ scope }) => scope === "all");
  if (everywhere.length) {
    const four = everywhere.some(({ address, alsoIpv4 }) => !address.includes(":") || alsoIpv4 === true);
    const six = everywhere.some(({ address }) => address.includes(":"));
    if (four) return t(six ? "sockets.scope.all" : "sockets.scope.allIpv4");
    return t(everywhere.some(({ alsoIpv4 }) => alsoIpv4 === null) ? "sockets.scope.allIpv6Perhaps4" : "sockets.scope.allIpv6");
  }
  const single = listeners.filter(({ scope }) => scope === "address").map(({ address }) => address);
  return single.length ? single.join(", ") : t("sockets.scope.loopback");
}

/** Кто держит порт, одной строкой; `null`, если назвать некого. */
export function holderText({ programs, units }: PortRow): string | null {
  const names = programs.map(({ name }) => name).join(", ");
  return names || units.map(({ name }) => name).join(", ") || null;
}

/** Служба systemd, которую можно открыть в «Службах»: там нет ни сокетов, ни служб пользователей. */
export function serviceOf({ units }: PortRow): string | null {
  return units.find(({ name, user }) => !user && name.endsWith(".service"))?.name ?? null;
}

/**
 * Адрес, к которому серверу подключаться, чтобы попасть на этот порт; `null` у
 * UDP: туннели SSH его не передают. Порт на всех адресах доступен и по
 * локальному, а тот, что ждёт только на `::`, — наверняка лишь по `::1`.
 */
export function reachableAddress({ protocol, listeners }: PortRow): string | null {
  if (protocol === "udp") return null;
  const addresses = listeners.map(({ address }) => address);
  if (addresses.includes("0.0.0.0")) return "127.0.0.1";
  if (addresses.includes("::")) return "::1";
  return addresses.find((address) => address.startsWith("127.")) ?? addresses[0] ?? null;
}

/** Адрес с портом: IPv6 берётся в скобки. */
export function endpoint({ address, port }: SocketPeer): string {
  if (port === null) return address;
  return address.includes(":") ? `[${address}]:${String(port)}` : `${address}:${String(port)}`;
}

/** Сколько соединений всего, в любом состоянии. */
export function allOf({ active, opening, closing }: SocketCount): number {
  return active + opening + closing;
}

/** Сколько соединений осталось за пределами перечисленных адресов. */
export function unlisted(total: SocketCount, peers: readonly SocketPeer[]): number {
  return Math.max(0, allOf(total) - peers.reduce((sum, { count }) => sum + count, 0));
}

/** Строки, подходящие под отбор и поиск. Точное совпадение номера порта — первым. */
export function visibleRows(rows: readonly PortRow[], query: string, wideOnly: boolean): PortRow[] {
  const needle = query.trim().toLowerCase();
  const fits = (row: PortRow): boolean => needle === "" || [
    portTitle(row), scopeText(row), ...row.programs.map(({ name }) => name), ...row.units.map(({ name }) => name), ...row.owners, ...row.listeners.map(({ address }) => address),
  ].some((text) => text.toLowerCase().includes(needle));
  const exact = (row: PortRow): number => Number(String(row.port) === needle);
  return rows.filter((row) => (!wideOnly || isWide(row)) && fits(row)).sort((one, other) => exact(other) - exact(one));
}

/** Исходящие соединения, подходящие под поиск. */
export function visiblePeers(peers: readonly SocketPeer[], query: string): SocketPeer[] {
  const needle = query.trim().toLowerCase();
  return peers.filter((peer) => needle === "" || `${endpoint(peer)} ${peer.protocol}`.toLowerCase().includes(needle));
}
