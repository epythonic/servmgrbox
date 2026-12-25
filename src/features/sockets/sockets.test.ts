/**
 * Проверки слов и строк экрана портов: адреса, программы и причины их
 * отсутствия, соединения без двойного счёта, поиск и порядок.
 */
import { beforeEach, describe, expect, it } from "vitest";
import type { Listener, SocketList, SocketPeer, SocketProgram } from "@/shared/api/models";
import { setLanguage } from "@/shared/i18n";
import { endpoint, holderText, isWide, knowledgeOf, needsOwners, portTitle, reachableAddress, rowNamed, rowsOf, scopeText, serviceOf, titleOfKey, unlisted, visiblePeers, visibleRows, type PortRow, type ProgramKnowledge } from "./sockets";

/** Открытый порт; номер сокета складывается из адреса и порта. */
function listener(address: string, port: number, change: Partial<Listener> = {}): Listener {
  return {
    protocol: "tcp", address, port, scope: ["0.0.0.0", "::"].includes(address) ? "all" : address.startsWith("127.") || address === "::1" ? "loopback" : "address",
    alsoIpv4: false, socket: `${address} ${String(port)}`, owner: { id: 0, name: "root" }, unit: null, container: null,
    total: { active: 0, opening: 0, closing: 0, addresses: 0 }, peers: [], ...change,
  };
}

/** Программа на сокете. */
function program(socket: string, name: string, pids: number[] = [1], change: Partial<SocketProgram> = {}): SocketProgram {
  return { socket, name, pids, unit: null, container: null, ...change };
}

/** Клиент с действующими соединениями. */
function peer(address: string, count: number, change: Partial<SocketPeer> = {}): SocketPeer {
  return { protocol: "tcp", address, port: null, count, states: [{ state: "established", count }], ...change };
}

/** Ответ сервера с этими портами. */
function found(listeners: Listener[], change: Partial<SocketList> = {}): SocketList {
  return { listeners, outgoing: [], outgoingTotal: { active: 0, opening: 0, closing: 0, addresses: 0 }, programs: [], allPrograms: false, sshPort: 22, ...change };
}

/** Строки списка, если известны только программы из самого ответа. */
function rows(list: SocketList, change: Partial<ProgramKnowledge> = {}): PortRow[] {
  return rowsOf(list, { ...knowledgeOf(list, new Map(), new Set(), { denied: false, failed: false, reading: false }), ...change });
}

/** Единственная строка списка. */
function only(list: SocketList, change: Partial<ProgramKnowledge> = {}): PortRow {
  const [row, ...others] = rows(list, change);
  if (!row || others.length) throw new Error(`expected one row, got ${String(others.length + (row ? 1 : 0))}`);
  return row;
}

beforeEach(() => { setLanguage("ru"); });

describe("addresses in words", () => {
  it.each<[string, Listener[], string, boolean]>([
    ["loopback", [listener("127.0.0.1", 5432), listener("::1", 5432)], "Только сам сервер", false],
    ["IPv4 only", [listener("0.0.0.0", 80)], "Все адреса IPv4", true],
    ["IPv6 only", [listener("::", 80)], "Все адреса IPv6", true],
    ["IPv6 that takes IPv4", [listener("::", 80, { alsoIpv4: true })], "Все адреса", true],
    ["IPv6 that may take IPv4", [listener("::", 80, { alsoIpv4: null })], "Все адреса IPv6, возможно, и IPv4", true],
    ["both apart", [listener("0.0.0.0", 80), listener("::", 80)], "Все адреса", true],
    ["single addresses", [listener("10.0.0.5", 80), listener("fd12:3456:789a:bcde:f012:3456:789a:bcde", 80), listener("127.0.0.1", 80)], "10.0.0.5, fd12:3456:789a:bcde:f012:3456:789a:bcde", true],
  ])("%s", (_, listeners, words, wide) => {
    const row = only(found(listeners));
    expect(scopeText(row)).toBe(words);
    expect(isWide(row)).toBe(wide);
  });

  it("puts an IPv6 address with a port in brackets", () => {
    expect(endpoint(peer("fd00::1", 1, { port: 443 }))).toBe("[fd00::1]:443");
    expect(endpoint(peer("10.0.0.1", 1, { port: 443 }))).toBe("10.0.0.1:443");
    expect(endpoint(peer("fd00::1", 1))).toBe("fd00::1");
  });
});

describe("target of a tunnel", () => {
  it("is an address the server itself can reach", () => {
    const address = (...addresses: string[]): string | null => reachableAddress(only(found(addresses.map((host) => listener(host, 80)))));
    expect(address("0.0.0.0", "::")).toBe("127.0.0.1");
    expect(address("::")).toBe("::1");
    expect(address("192.168.1.5", "127.0.0.53")).toBe("127.0.0.53");
    expect(address("192.168.1.5")).toBe("192.168.1.5");
    expect(reachableAddress(only(found([listener("0.0.0.0", 53, { protocol: "udp" })])))).toBeNull();
  });
});

describe("rows", () => {
  it("shows a port of several addresses once and splits it between programs", () => {
    const both = [listener("0.0.0.0", 80), listener("::", 80)];
    expect(rows(found(both, { programs: [program("0.0.0.0 80", "nginx"), program(":: 80", "nginx")] }))).toHaveLength(1);
    const apart = rows(found(both, { programs: [program("0.0.0.0 80", "nginx"), program(":: 80", "node")] }));
    expect(apart.map(holderText)).toEqual(["nginx", "node"]);
  });

  it("keeps two containers apart and both addresses of one container together", () => {
    const published = (address: string, inside: string): Listener => listener(address, 8080, { container: { engine: "docker", id: null, address: inside, port: 80 } });
    expect(rows(found([published("127.0.0.1", "172.18.0.2"), published("10.0.0.5", "172.18.0.3")]))).toHaveLength(2);
    expect(rows(found([published("0.0.0.0", "172.18.0.2"), published("::", "172.18.0.2")]))).toHaveLength(1);
    expect(rows(found([published("0.0.0.0", "172.18.0.2"), published("::", "fd00::2")]))).toHaveLength(1);
  });

  it("counts a process once, however many sockets it holds", () => {
    const list = found([listener("0.0.0.0", 80), listener("::", 80)], { programs: [program("0.0.0.0 80", "nginx", [1, 2, 3]), program(":: 80", "nginx", [1, 2, 3, 4])] });
    expect(only(list).programs).toEqual([{ name: "nginx", processes: 4 }]);
  });

  it("gives its own key to every program on one shared address", () => {
    const shared = [listener("0.0.0.0", 5353, { protocol: "udp", socket: "1", owner: { id: 7, name: "avahi" } }), listener("0.0.0.0", 5353, { protocol: "udp", socket: "2" })];
    const keys = rows(found(shared)).map(({ key }) => key);
    expect(keys).toEqual(["udp/5353/0.0.0.0", "udp/5353/0.0.0.0#2"]);
    expect(titleOfKey(keys[1] ?? "")).toBe("5353 UDP");
    // Вторая программа ушла: выбор остаётся на том же порту.
    expect(rowNamed(rows(found(shared.slice(0, 1))), keys[1] ?? "")?.port).toBe(5353);
  });

  it("adds up the connections without counting a client twice", () => {
    const list = found([
      listener("10.0.0.1", 80, { total: { active: 3, opening: 0, closing: 0, addresses: 2 }, peers: [peer("10.0.0.7", 2), peer("10.0.0.8", 1)] }),
      listener("10.0.0.2", 80, { total: { active: 4, opening: 0, closing: 1, addresses: 1 }, peers: [peer("10.0.0.8", 5, { states: [{ state: "established", count: 4 }, { state: "timeWait", count: 1 }] })] }),
    ]);
    const row = only(list);
    expect(row.peers).toEqual([peer("10.0.0.8", 6, { states: [{ state: "established", count: 5 }, { state: "timeWait", count: 1 }] }), peer("10.0.0.7", 2)]);
    expect(row).toMatchObject({ total: { active: 7, closing: 1, addresses: 2 }, addressesAtMost: false });
    expect(unlisted(row.total, row.peers)).toBe(0);
  });

  it("does not claim an exact number of clients when not all of them are listed", () => {
    const total = { active: 900, opening: 0, closing: 0, addresses: 300 };
    const one = listener("10.0.0.1", 80, { total, peers: [peer("10.0.0.7", 100)] });
    expect(only(found([one]))).toMatchObject({ total, addressesAtMost: false });
    const two = only(found([one, listener("10.0.0.2", 80, { total, peers: [] })]));
    expect(two).toMatchObject({ total: { active: 1800, addresses: 600 }, addressesAtMost: true });
    expect(unlisted(two.total, two.peers)).toBe(1700);
  });

  it("finds the row after the addresses of the port were split or joined", () => {
    const list = found([listener("0.0.0.0", 80), listener("::", 80)]);
    expect(rowNamed(rows(list), "tcp/80/::")?.key).toBe("tcp/80/0.0.0.0");
    expect(rowNamed(rows(list), "tcp/81/::")).toBeNull();
  });
});

describe("programs", () => {
  const list = found([listener("0.0.0.0", 80)]);
  const socket = "0.0.0.0 80";

  it("says why a program is not named", () => {
    expect(only(list).gap).toBe("notAsked");
    expect(only(list, { reading: true }).gap).toBe("reading");
    expect(only(list, { denied: true }).gap).toBe("rootOnly");
    expect(only(list, { failed: true }).gap).toBe("failed");
    expect(only(list, { asked: new Set([socket]) }).gap).toBe("unseen");
    expect(only(found(list.listeners, { allPrograms: true })).gap).toBe("unseen");
    expect(only(list, { programs: new Map([[socket, [program(socket, "nginx")]]]) }).gap).toBeNull();
  });

  it("names the unit when the program is not known, and tells a socket from a service", () => {
    const service = only(found([listener("0.0.0.0", 80, { unit: { name: "nginx.service", user: false } })]));
    expect([holderText(service), serviceOf(service)]).toEqual(["nginx.service", "nginx.service"]);
    const waiting = only(found([listener("0.0.0.0", 80, { unit: { name: "late.socket", user: false } })], { programs: [program(socket, "systemd", [1])] }));
    expect([holderText(waiting), serviceOf(waiting)]).toEqual(["systemd", null]);
    expect(holderText(only(list))).toBeNull();
    // Службы пользователя в «Службах» нет: переход показал бы чужую с тем же именем.
    const own = only(found([listener("0.0.0.0", 80, { unit: { name: "nginx.service", user: true } })]));
    expect([holderText(own), serviceOf(own)]).toEqual(["nginx.service", null]);
  });

  it("tells what root has read from what is read every time", () => {
    const both = found([listener("0.0.0.0", 80), listener("0.0.0.0", 9000)], { programs: [program("0.0.0.0 9000", "node")] });
    const root = { denied: false, failed: false, reading: false };
    const asRoot = new Map([[socket, [program(socket, "nginx")]]]);
    expect(rowsOf(both, knowledgeOf(both, asRoot, new Set(), root)).map(({ readAsRoot }) => readAsRoot)).toEqual([true, false]);
    const byRoot = { ...both, allPrograms: true };
    expect(rowsOf(byRoot, knowledgeOf(byRoot, asRoot, new Set(), root)).map(({ readAsRoot }) => readAsRoot)).toEqual([false, false]);
  });

  it("asks root only about ports it has not asked about", () => {
    expect(needsOwners(list, new Set())).toBe(true);
    expect(needsOwners(list, new Set([socket]))).toBe(false);
    expect(needsOwners(found(list.listeners, { allPrograms: true }), new Set())).toBe(false);
    expect(needsOwners(found(list.listeners, { programs: [program(socket, "nginx")] }), new Set())).toBe(false);
    // Временный порт запроса имени не стоит записи в журнале sudo.
    expect(needsOwners(found([listener("0.0.0.0", 40_000, { protocol: "udp" })]), new Set())).toBe(false);
    expect(needsOwners(found([listener("0.0.0.0", 40_000)]), new Set())).toBe(true);
  });
});

describe("search", () => {
  const list = found([
    listener("0.0.0.0", 22, { unit: { name: "ssh.service", user: false } }), listener("127.0.0.1", 5432, { owner: { id: 999, name: "postgres" } }), listener("0.0.0.0", 8080), listener("10.1.2.3", 80),
  ], { programs: [program("0.0.0.0 8080", "node")] });
  /** Названия найденных строк. */
  const titles = (query: string, wideOnly = false): string[] => visibleRows(rows(list), query, wideOnly).map(portTitle);

  it("puts the exact port first", () => {
    expect(titles("80")).toEqual(["80 TCP", "8080 TCP"]);
  });

  it("looks at programs, units, owners and addresses", () => {
    expect(titles(" NODE ")).toEqual(["8080 TCP"]);
    expect(titles("ssh.serv")).toEqual(["22 TCP"]);
    expect(titles("postgres")).toEqual(["5432 TCP"]);
    expect(titles("10.1.2")).toEqual(["80 TCP"]);
    expect(titles("zzz")).toEqual([]);
  });

  it("leaves out the ports only the server itself can reach", () => {
    expect(titles("", true)).toEqual(["22 TCP", "8080 TCP", "80 TCP"]);
  });

  it("finds an outgoing connection by its address and port", () => {
    const peers = [peer("10.0.0.3", 4, { port: 443 }), peer("fd00::1", 1, { port: 53, protocol: "udp" })];
    expect(visiblePeers(peers, ":443")).toEqual([peers[0]]);
    expect(visiblePeers(peers, "udp")).toEqual([peers[1]]);
    expect(visiblePeers(peers, "")).toEqual(peers);
  });
});
