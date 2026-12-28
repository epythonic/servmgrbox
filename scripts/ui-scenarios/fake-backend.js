/**
 * Подставной бэкенд Tauri для сценариев интерфейса.
 *
 * Заменяет window.__TAURI_INTERNALS__, через который интерфейс вызывает
 * команды. Состояние «сервера» лежит в window.__fake, и сценарий может менять
 * его за спиной у приложения: так воспроизводится правка файла, ключей или
 * crontab кем-то другим.
 *
 *   __fake.next[command] = (args) => result   разовый ответ на команду
 *   __fake.hold(command)                      задержать ответ на команду
 *   __fake.release(command)                   отпустить задержанный ответ
 *   __fake.emit(event, payload)               послать интерфейсу событие Tauri
 *   __fake.busy()                             сколько команд сейчас выполняется, не считая задержанных
 *   __fake.locked = true                      «запереть» хранилище паролей
 */
(() => {
  const now = new Date().toISOString();
  /** Файловая система с этими занятыми и доступными гигабайтами. */
  const fileSystem = (mount, source, used, available) => ({
    mount, otherMounts: [], source, fileSystem: "ext4", kind: "disk", silent: false, inodes: { total: 1000000, used: 120000, percent: 12 },
    space: { totalBytes: (used + available) * 1024 ** 3, usedBytes: used * 1024 ** 3, availableBytes: available * 1024 ** 3, reservedBytes: 0, percent: (used / (used + available)) * 100 },
  });
  const fake = {
    /** Все вызовы команд по порядку. */
    calls: [],
    /** Что работает в каждом терминале. */
    terminalJob: { state: "idle" },
    /** Что работает в отдельных терминалах, по сеансу; важнее общего ответа. */
    terminalJobs: {},
    /** Журналы: первые строки, чем читается системный, видны ли все записи, файлы и последнее слежение. */
    logs: {
      text: "Dec 26 12:00:00 web sshd[70]: Server listening\nDec 26 12:00:01 web sshd[70]: 0 errors\n",
      system: "journal",
      partial: false,
      files: { files: [{ path: "/var/log/nginx/access.log", size: 20480, modified: 1798200000, readable: true }, { path: "/var/log/auth.log", size: 512, modified: 1798100000, readable: false }], closedFolders: true, truncated: false },
      session: null,
    },
    /** Система, которую видит интерфейс: сценарии не должны зависеть от компьютера, где они идут. */
    system: "X11; Linux x86_64",
    /** Занимает ли окно весь экран. */
    fullscreen: false,
    /** Буфер обмена; `refused` — система не даёт ни читать, ни писать. */
    clipboard: { text: "", refused: false },
    /** Команды, для которых нет обработчика: сценарий считает это ошибкой. */
    unmocked: [],
    files: { "/etc/app.conf": { content: "port=80\n", sha: "sha-1", lineEnding: "lf" } },
    /**
     * Записи папок «сервера», кроме файлов из `files`: путь → свойства записи
     * (`kind`, `sizeBytes`, `mode`, `owner`, `link`…). Файлы из `files` — обычные
     * файлы root с правами 644.
     */
    entries: { "/etc": { kind: "directory" } },
    /** Причины, по которым папку нельзя прочитать: путь → код причины. */
    folderFailures: {},
    /** Файлы со списком серверов: путь → `{ password, preview, reason }`; `reason` — чем плох сам файл. */
    listFiles: {},
    /** Что вернёт окно «сохранить как»; `null` — пользователь закрыл окно. */
    saveTarget: null,
    /** Службы «сервера»; чего сценарий не задал, то взято у обычной работающей службы. */
    units: [],
    /** Сведения о службах сверх обычных: имя → изменённые свойства. */
    profiles: {},
    /** Контейнеры, образы, тома и сети «сервера»; чего в записи нет, добавляет `fake.container`. */
    containers: [],
    images: [],
    volumes: [],
    networks: [],
    /** Нагрузка работающих контейнеров: идентификатор → [процессор, байты памяти]. */
    load: {},
    /**
     * Проекты Compose «сервера»: запущенные, найденные папки и то, что сказали
     * файлы (имя проекта или путь файла → сведения).
     */
    compose: { program: "docker compose", byName: true, projects: [], folders: [], roots: ["/root", "/opt", "/srv", "/var/www"], truncated: false, profiles: {} },
    /** Сведения о контейнерах сверх обычных: имя → изменённые свойства. */
    containerProfiles: {},
    /** SSH-ключи «сервера»; чего в ключе нет, добавляет `fake.key`. */
    keys: [],
    /** Что сказано вокруг ключей: программа, помеха, прочие строки файла. */
    keyFacts: { program: "openssh", obstacle: null, otherLines: 0, hidden: 0, missing: false },
    /** Ответ на чтение настроек sshd. */
    keySettings: { status: "read", settings: { keyFiles: [".ssh/authorized_keys"], keyCommand: false, pubkey: true, keyAlone: true, password: true, strictModes: true, requiredRsaSize: 1024, algorithms: ["ssh-ed25519"] } },
    /** Задачи cron «сервера» и то, что сказано вокруг них; чего в задаче нет, добавляет `fake.cronJob`. */
    cron: { clock: "2026-12-24T12:00:00+03:00", program: "debian", daemon: "running", jobs: [], userFailure: null, unread: [], cut: [] },
    /** Сохранённые команды и то, чем они кончаются на «сервере», по имени; чего здесь нет, то выполнено. */
    commands: [],
    /** Ответ чтения процессов и сведения о них по номеру. */
    /** Файловые системы, измерения по папкам и место контейнеров. */
    disk: {
      systems: [fileSystem("/", "/dev/sda2", 18, 22)],
      measured: {},
      containers: { program: "docker", kinds: [
        { name: "Images", count: 12, active: 3, size: "1.2GB", reclaimable: "900MB (75%)" },
        { name: "Containers", count: 5, active: 3, size: "4.1MB", reclaimable: "0B (0%)" },
        { name: "Build Cache", count: null, active: null, size: "300MB", reclaimable: "300MB" },
      ] },
    },
    /** Питание «сервера»: что назначено, кто работает и вернётся ли доступ. */
    power: {
      serverTime: 1798200000, boot: { bootId: "one", initStarted: "5" }, keepsTime: true, plan: { state: "nothing" }, loginClosed: false,
      people: [], holders: [], work: { status: "idle" }, interrupted: false, accessUnit: "ssh.service", autostart: "yes", reboot: { state: "unknown", running: "6.1.0-9-amd64" },
    },
    forecast: { config: { state: "valid" }, accessUnit: "ssh.service", autostart: "yes" },
    /** Защита «сервера»: исправления, автоматические обновления и срок поддержки. */
    security: {
      manager: "apt", managerName: "apt",
      updates: { answer: "known", fixes: [{ name: "libssl3", from: "3.0.14", to: "3.0.15", held: false }, { name: "mysql-server", from: "8.0", to: "8.4", held: true }], others: 5, listsUpdatedAt: 1798196000, sourceChangedAt: 1798120000, detail: "" },
      support: { release: "Debian GNU/Linux 13 (trixie)", ends: null, extendedEnds: null },
      autoUpdates: { installed: true, switchedOn: false, problems: [{ kind: "switchedOff" }, { kind: "timerOff", name: "apt-daily-upgrade.timer" }], lastRunAt: 1798000000, reboots: false, rebootTime: null, skippedSources: [], skippedPackages: [], onlyPackages: [] },
      reboot: { state: "unknown", running: "6.1.0-9-amd64" }, now: 1798200000,
    },
    /**
     * Признаки бед по серверам: чего здесь нет, то спокойно. `system` и `containers`
     * дополняют обычный ответ, `updates` заменяет его.
     */
    signals: {},
    /** Проблемы, которые скрыл пользователь. */
    hiddenProblems: [],
    /** Прошлые сводки серверов: `{ serverId, summary }`. */
    summaries: [],
    /** Файл, который отменяет записанную настройку автоматических обновлений. */
    autoOverride: null,
    /** Программы со старыми файлами. */
    outdated: {
      complete: true, gap: null,
      programs: [
        { owner: { kind: "system" }, name: "systemd", processes: 1, files: ["/usr/lib/libc.so.6"] },
        { owner: { kind: "session" }, name: "<b>bash</b>", processes: 1, files: ["/usr/lib/libc.so.6"] },
        { owner: { kind: "other" }, name: "crond", processes: 1, files: ["/usr/lib/libc.so.6"] },
        { owner: { kind: "service", unit: { name: "nginx.service", user: false } }, name: "nginx", processes: 3, files: ["/usr/lib/a.so", "/usr/lib/b.so", "/usr/lib/c.so", "/usr/lib/d.so"] },
      ],
    },
    /** Размеры для очистки. */
    cleanup: { gap: null, journalBytes: 900 * 1024 ** 2, manager: "apt", packagesBytes: 50 * 1024 ** 2, containers: { program: "docker", images: 2, buildCache: "49.15kB" }, containersClosed: false, containersDetail: "" },
    processes: { processes: [], uptimeSeconds: 1000, earlierUptimeSeconds: null, ticksPerSecond: 100, cores: 4, memoryTotalBytes: 8 * 1024 ** 3, ownOnly: false },
    processDetails: {},
    commandRuns: {},
    /** Что вернёт окно выбора файлов; `null` — пользователь закрыл окно. */
    picked: null,
    /** Файрвол «сервера» и порт, на который пришло SSH-соединение; чего в правиле нет, добавляет `fake.rule`. */
    firewall: { provider: "ufw", other: false, enabled: false, unlisted: "deny", zone: null, rules: [], sshPort: 22 },
    /** Ответ о файрволе вместо прочитанных правил: состояние неизвестно или файрвола нет. */
    firewallGap: null,
    /** Учётные записи «сервера»; `active` — пользователь соединения. */
    accounts: { active: "root", users: [], groups: [], shells: ["/bin/sh", "/bin/bash"], canChangeShell: true },
    /** Состояние входа по имени; чего здесь нет, то открыто. */
    logins: {},
    /** Ответ о входе вместо прочитанного: он неизвестен. */
    loginsGap: null,
    /** Что в плане удаления отличается от обычного, по имени. */
    removal: {},
    /** Пакеты «сервера» и то, что есть в его репозиториях. */
    packages: { manager: "apt", packages: [], upgradesKnown: true, detail: "", listsUpdatedAt: 1798195328, work: { status: "idle" }, unfinished: [], interrupted: false, reboot: { state: "unknown", running: "6.1.0-9-amd64" } },
    repository: [],
    /** Что уйдёт вместе с пакетом, по имени. */
    needs: {},
    /** Порты и соединения «сервера» и программы, которые видит только root. */
    sockets: { listeners: [], outgoing: [], outgoingTotal: { active: 0, opening: 0, closing: 0, addresses: 0 }, programs: [], allPrograms: false, sshPort: 22 },
    socketOwners: { status: "read", programs: [] },
    /** Сохранённые туннели, их состояния по идентификатору и номер последней перемены. */
    tunnels: [],
    tunnelStates: {},
    tunnelRevision: 0,
    /** Чем кончится запуск туннеля, по имени; чего здесь нет, то работает. */
    tunnelOutcomes: {},
    /** Что каркас сохранил в «базе»: вкладки и настройки вида. */
    workspace: { tabs: [], activeServerId: null },
    settings: { language: "en", theme: "light", scale: 100, sidebarCollapsed: false, dockHeight: null, vaultLockMinutes: null, watchWhileHidden: null, expandedGroups: ["system", "storage", "container-platform", "network", "access"] },
    /** Ошибка, с которой «запустилось» приложение. */
    startupError: null,
    /** Хранилище паролей заперто: команды к серверам отвечают просьбой о мастер-пароле. */
    locked: false,
    /** Хранилище паролей: есть ли файл и какой мастер-пароль; `null` — подойдёт любой. */
    vault: { configured: true, setUp: false, password: null },
    /** Какие секреты сохранены у сервера. */
    secrets: {},
    /** Что есть в `~/.ssh` этого компьютера и что за файлы по этим путям. */
    ssh: { sources: { keys: [], entries: [] }, files: {} },
    /** Команды, которые сейчас выполняются; задержанные сценарием не считаются. */
    running: 0,
    /** Событие Tauri, ближайшая подписка на которое завершится ошибкой. */
    failListen: null,
    /** Сохранённые серверы. */
    servers: ["Test", "Other"].map((name, index) => ({ id: `s${index + 1}`, name, host: "localhost", username: "root", port: 2221 + index, authMethod: "password", tags: [], notes: "", card: { responsible: "", hosting: "", backupPlace: "", backupCheckedOn: "", caution: "" }, favorite: false, createdAt: now, updatedAt: now })),
    /** Сохранённые сообщения о серверах и просят ли слать толчки при невидимом окне. */
    messages: [],
    pulse: false,
    /** Серверы, до которых проверка не дозванивается, и чем она тогда отвечает. */
    silent: new Set(),
    silence: { kind: "connectionFailed", step: "timeout", serverId: "s1", server: "Test", host: "localhost", port: 2221, detail: "", target: null, message: "timed out", login: null },
    /** Сохранённая опись серверов. */
    inventory: [],
    /** Что ответит чтение части: `inventoryAnswers[serverId][part]`, а от root — `inventoryAsRoot[part]`; иначе на сервере ничего нет. */
    inventoryAnswers: {},
    inventoryAsRoot: {},
    emptyInventory: { system: { distro: "Debian GNU/Linux 12", architecture: "x86_64" }, containers: { items: null }, services: { items: [] }, ports: { items: [] }, sites: { items: [], servers: [], unreadFiles: 0 } },
    /** Чем кончится визит обхода, по серверу; чего здесь нет, то прочитано. Прежний отказ — `rejectedVisits`. */
    visitAnswers: {},
    rejectedVisits: {},
    /** Неудачные визиты в «базе», сколько визитов идёт сейчас, шло сразу и сколько длится один. */
    visits: [],
    visiting: 0,
    widestVisits: 0,
    visitMs: 30,
    /** Закрыть приложение велит система: выход из неё или выключение. */
    quitBySystem: false,
    /** Серверы, к которым подключён пользователь. */
    openServers: new Set(),
    /** Возможности «сервера»: они приходят с подключением. */
    capabilities: { distro: "Debian", packageManager: "apt-get", systemd: true, docker: true, podman: false, sudo: true, journalctl: true, logread: false, cron: true, architecture: "x86_64", root: true },
    /**
     * Обзор «сервера». Сценарий меняет поля, чтобы показать сервер, который
     * чего-то не сообщил; `overviewOf[serverId]` задаёт отличия одного сервера.
     */
    overview: {
      os: "Debian GNU/Linux 12 (bookworm)", kernel: "6.1.0-18-amd64", architecture: "x86_64",
      cpu: { percent: 12, cores: 4, model: "AMD EPYC 7B13" },
      memory: { usedBytes: 3 * 1024 ** 3, freeBytes: 5 * 1024 ** 3, totalBytes: 8 * 1024 ** 3, percent: 37.5 },
      swap: { usedBytes: 0, totalBytes: 2 * 1024 ** 3, percent: 0 },
      disks: [
        fileSystem("/boot", "/dev/sda1", 0.2, 0.3),
        fileSystem("/", "/dev/sda2", 18, 22),
        fileSystem("/data", "/dev/sdb1", 95, 5),
      ],
      uptimeSeconds: 169330,
      loadAverages: [2, 1, 0.5],
      interfaces: [{ name: "lo", addresses: ["127.0.0.1/8"] }, { name: "eth0", addresses: ["10.0.0.2/24", "fe80::1/64"] }],
    },
    overviewOf: {},
    /** Счётчики процессора по серверам: растут с каждым чтением обзора. */
    ticks: {},
    next: {},
    held: {},
    /** Подписчики на события Tauri: событие → номер подписки → обработчик. */
    listeners: {},
  };
  window.__fake = fake;

  /**
   * Начальные состояния для отдельного кадра: их задаёт адрес страницы
   * (`?seed=restored`). Так проверяется то, что бывает только при запуске.
   */
  const seeds = {
    /** Задачи cron, с которыми бывает всякое. */
    cron: () => {
      fake.workspace = { tabs: [{ serverId: "s1", section: "cron" }, { serverId: "s2", section: "cron" }], activeServerId: "s1" };
      const skipped = (reason, line = null) => ({ run: { kind: "skipped", skip: { reason, line } } });
      fake.cron.jobs = [
        fake.cronJob("/usr/bin/backup --all", "0 9 * * 1-5", { summary: { kind: "weekly", days: [1, 2, 3, 4, 5], times: [540] }, run: { kind: "next", at: "2026-12-25T09:00:00+03:00" } }),
        fake.cronJob("tar cf /b/$(date +%F).tar /srv", "7,22 3-5 1 */2 mon", { summary: { kind: "custom" } }),
        fake.cronJob("/opt/warm-up", "@reboot", { summary: { kind: "atStart" }, run: { kind: "atStart" } }),
        fake.cronJob("/usr/bin/old", "0 0 1 * *", { summary: { kind: "monthly", day: 1, times: [0] }, enabled: false, run: { kind: "disabled" } }),
        fake.systemJob("/etc/crontab", 12, "run-parts /etc/cron.hourly"),
        fake.systemJob("/etc/cron.d/backup.bak", 3, "/old/backup", skipped("fileName")),
        fake.systemJob("/etc/cron.d/broken", 2, "/one", skipped("badLine", 5)),
        fake.systemJob("/etc/cron.d/tokyo", 4, "/market/open", { run: { kind: "otherZone", zone: "Asia/Tokyo" } }),
      ];
    },
    /** Правила файрвола, с которыми бывает всякое. */
    firewall: () => {
      // На первый сервер входят через агент: вопросы предупреждают о подтверждении.
      Object.assign(fake.servers[0], { authMethod: "agent", agentKey: "ssh-ed25519 AAAAwork work" });
      fake.workspace = { tabs: [{ serverId: "s1", section: "firewall" }, { serverId: "s2", section: "firewall" }], activeServerId: "s1" };
      fake.firewall.rules = [
        fake.rule("allow 22/tcp"),
        fake.rule("allow from 10.0.0.0/8 to any port 5432 proto tcp", { ports: "5432", source: "10.0.0.0/8", comment: "database" }),
        fake.rule("allow 'WWW Full'", { ports: null, protocol: "any", service: { name: "WWW Full", ports: ["80,443/tcp"] } }),
        fake.rule("deny 9090/tcp"),
        fake.rule("allow proto ah from 192.0.2.0/24", { ports: null, protocol: "any", action: "other", parsed: false }),
        fake.rule("deny out 25/tcp", { ports: "25", direction: "out", removable: false }),
      ];
    },
    /** Пользователи и группы, с которыми бывает всякое. */
    users: () => {
      Object.assign(fake.servers[0], { authMethod: "agent", agentKey: "ssh-ed25519 AAAAwork work" });
      fake.workspace = { tabs: [{ serverId: "s1", section: "users" }, { serverId: "s2", section: "users" }], activeServerId: "s1" };
      fake.accounts.active = "alice";
      fake.accounts.users = [
        fake.user("root", 0, { system: true, home: "/root", shell: "/bin/bash" }),
        fake.user("www-data", 33, { system: true, home: "/var/www", shell: "/usr/sbin/nologin", shellState: "noLogin" }),
        fake.user("alice", 1000, { supplementaryGroups: ["ops", "sudo"], lastLogin: { status: "known", at: "2026-12-24T10:00:00+00:00", from: "192.0.2.7" } }),
        fake.user("bob", 1001, { supplementaryGroups: ["docker"], lastLogin: { status: "absent" } }),
        fake.user("eve", 1002, { home: "/srv", shell: "/no/such", shellState: "missing" }),
        fake.user("netuser", 5000, { local: false, primaryGroup: "users" }),
      ];
      fake.accounts.groups = [
        fake.group("root", 0, { system: true, primaryOf: ["root"] }), fake.group("sudo", 27, { system: true, members: ["alice"] }),
        fake.group("users", 100, { system: true, primaryOf: ["netuser"] }), fake.group("docker", 998, { system: true, members: ["bob"] }),
        fake.group("alice", 1000, { primaryOf: ["alice"] }), fake.group("bob", 1001, { primaryOf: ["bob"] }), fake.group("ops", 1003, { members: ["alice"] }),
      ];
      fake.logins = { bob: { state: "keyOnly" }, "www-data": { state: "keyOnly" } };
      fake.removal = { eve: { homeKept: "notOwned", crontab: true } };
    },
    /** Пакеты, с которыми бывает всякое. */
    packages: () => {
      fake.workspace = { tabs: [{ serverId: "s1", section: "packages" }, { serverId: "s2", section: "packages" }], activeServerId: "s1" };
      const upgrade = (version, security = false) => ({ upgrade: { version, security } });
      fake.packages.packages = [
        fake.package("bash", "Shell <b>of</b> the server"),
        fake.package("curl", "Command line tool for URLs", upgrade("8.1")),
        fake.package("libssl3", "TLS library", upgrade("3.0.15", true)),
        fake.package("mysql-server", "Database", { ...upgrade("8.4"), held: true }),
        fake.package("nginx", "Web server", upgrade("1.26")),
        fake.package("openssh-server", "SSH server"),
        fake.package("shop", "Our shop"),
      ];
      fake.repository = [["nginx", "Web server"], ["nginx-doc", "Documentation"], ["jq", "JSON processor"], ["exim4", "Mail server"]].map(([name, description]) => ({ name, description }));
      fake.needs = { libssl3: ["curl", "nginx"] };
    },
    /** Порты, с которыми бывает всякое: служба, база, контейнер, сокет systemd, чужая программа. */
    sockets: () => {
      fake.workspace = { tabs: [{ serverId: "s1", section: "sockets" }, { serverId: "s2", section: "sockets" }], activeServerId: "s1" };
      const clients = (address, count, states) => ({ protocol: "tcp", address, port: null, count, states });
      fake.sockets.listeners = [
        fake.listener("0.0.0.0", 22, { unit: { name: "ssh.service", user: false }, total: { active: 2, opening: 0, closing: 1, addresses: 2 }, peers: [clients("10.0.0.1", 2, [{ state: "established", count: 1 }, { state: "timeWait", count: 1 }]), clients("192.0.2.7", 1, [{ state: "established", count: 1 }])] }),
        fake.listener("::", 22, { unit: { name: "ssh.service", user: false } }),
        fake.listener("0.0.0.0", 80, { unit: { name: "nginx.service", user: false }, total: { active: 1200, opening: 3, closing: 0, addresses: 300 }, peers: [clients("198.51.100.20", 700, [{ state: "established", count: 700 }]), clients("198.51.100.21", 100, [{ state: "established", count: 97 }, { state: "synReceived", count: 3 }])] }),
        fake.listener("127.0.0.1", 5432, { owner: { id: 999, name: "postgres" } }),
        fake.listener("0.0.0.0", 5353, { protocol: "udp", owner: { id: 110, name: null } }),
        fake.listener("::", 7777, { unit: { name: "late.socket", user: false }, alsoIpv4: null }),
        fake.listener("0.0.0.0", 8080, { container: { engine: "docker", id: null, address: "172.18.0.2", port: 80 } }),
        fake.listener("fd12:3456:789a:bcde:f012:3456:789a:bcde", 9000, { owner: { id: 1000, name: "admin" } }),
      ];
      fake.sockets.programs = [{ socket: "tcp fd12:3456:789a:bcde:f012:3456:789a:bcde 9000", name: "<b>my</b> \"odd) app", pids: [500], unit: null, container: null }];
      fake.sockets.outgoing = [{ protocol: "tcp", address: "10.0.0.3", port: 5432, count: 4, states: [{ state: "established", count: 4 }] }, { protocol: "udp", address: "fd00::53", port: 53, count: 1, states: [{ state: "established", count: 1 }] }];
      fake.sockets.outgoingTotal = { active: 7, opening: 0, closing: 0, addresses: 4 };
      const owner = (socket, name, pids, unit = null) => ({ socket, name, pids, unit: unit && { name: unit, user: false }, container: null });
      fake.socketOwners.programs = [
        owner("tcp 0.0.0.0 22", "sshd", [70], "ssh.service"), owner("tcp :: 22", "sshd", [70], "ssh.service"), owner("tcp 0.0.0.0 80", "nginx", [80, 81, 82], "nginx.service"),
        owner("tcp 127.0.0.1 5432", "postgres", [99]), owner("tcp :: 7777", "systemd", [1]), owner("tcp 0.0.0.0 8080", "docker-proxy", [88], "docker.service"),
      ];
      fake.containers = [{ name: "shop-web-1", ports: ["0.0.0.0:8080->80/tcp"] }, { name: "other", ports: ["127.0.0.1:18080->80/tcp"] }];
    },
    /** Процессы: служба, глухой, sshd подключения, поток ядра, зомби и с именем, похожим на разметку. */
    maintenance: () => {
      fake.workspace = { tabs: [{ serverId: "s1", section: "maintenance" }, { serverId: "s2", section: "maintenance" }], activeServerId: "s1" };
    },
    /** Защита сервера; пакеты те же, что у него ждут исправлений. */
    security: () => {
      fake.workspace = { tabs: [{ serverId: "s1", section: "security" }, { serverId: "s2", section: "security" }], activeServerId: "s1" };
      const upgrade = (version, security) => ({ upgrade: { version, security } });
      fake.packages.packages = [
        fake.package("curl", "Command line tool for URLs", upgrade("8.1", false)),
        fake.package("libssl3", "TLS library", upgrade("3.0.15", true)),
        fake.package("mysql-server", "Database", { ...upgrade("8.4", true), held: true }),
      ];
    },
    disk: () => {
      fake.workspace = { tabs: [{ serverId: "s1", section: "disk" }, { serverId: "s2", section: "disk" }], activeServerId: "s1" };
      const silent = { space: null, inodes: null, kind: "network" };
      fake.disk.systems = [
        { ...fileSystem("/", "/dev/sda2", 30, 8), space: { totalBytes: 40 * 1024 ** 3, usedBytes: 30 * 1024 ** 3, availableBytes: 8 * 1024 ** 3, reservedBytes: 2 * 1024 ** 3, percent: 79 } },
        { ...fileSystem("/data", "/dev/sdb1", 95, 5), otherMounts: ["/srv/data"], fileSystem: "btrfs", inodes: null },
        { ...fileSystem("/mnt/dead", "files:/srv", 0, 0), ...silent, fileSystem: "nfs4", silent: true },
        { ...fileSystem("/mnt/closed", "me@there:/", 0, 0), ...silent, fileSystem: "fuse.sshfs" },
        { ...fileSystem("/run", "tmpfs", 0.1, 0.9), fileSystem: "tmpfs", kind: "memory" },
      ];
      fake.disk.measured = {
        "/": () => fake.measured("/", {
          entries: [
            fake.diskEntry("/", 22, "folder"), fake.diskEntry("/var", 13, "folder"), fake.diskEntry("/var/lib", 12, "folder"),
            fake.diskEntry("/var/lib/two  spaces <b>x.bin", 10, "file"), fake.diskEntry("/home", 5, "folder"), { ...fake.diskEntry("/swap.img", 2, "file"), lengthBytes: 8 * 1024 ** 3 },
          ],
          unnamed: [{ folder: "/", beginning: "/odd", bytes: 1024 ** 3 }],
        }),
        "/var/lib": () => fake.measured("/var/lib", { entries: [fake.diskEntry("/var/lib", 4, "folder"), fake.diskEntry("/var/lib/left.bin", 4, "file")], whole: false }),
      };
    },
    processes: () => {
      fake.workspace = { tabs: [{ serverId: "s1", section: "processes" }, { serverId: "s2", section: "processes" }], activeServerId: "s1" };
      fake.processes.processes = [
        fake.process(1, "systemd", { parent: 0, command: "/sbin/init" }),
        fake.process(2, "kthreadd", { parent: 0, kernel: true, memoryBytes: null }),
        fake.process(70, "sshd", { command: "sshd: admin [priv]", guardsAccess: true }),
        fake.process(80, "nginx", { command: "nginx: master process /usr/sbin/nginx", cpuTicks: 500, earlierCpuTicks: 455, memoryBytes: 80 * 1024 ** 2 }),
        fake.process(81, "nginx", { parent: 80, command: "nginx: worker process", user: "www-data", userId: 33, cpuTicks: 100, earlierCpuTicks: 95 }),
        fake.process(90, "<b>odd</b> app", { command: "<i>odd</i> --flag", user: null, userId: 1234, memoryBytes: 2 * 1024 ** 3 }),
        fake.process(95, "defunct", { state: "zombie", memoryBytes: null }),
      ];
      fake.processDetails[80] = { command: "nginx: master process /usr/sbin/nginx -g daemon on;", folder: "/", program: "/usr/sbin/nginx", unit: { name: "nginx.service", user: false }, container: null };
    },
    /** Команды: своя, общая, от root с вопросом и с именем, похожим на разметку. */
    commands: () => {
      fake.workspace = { tabs: [{ serverId: "s1", section: "commands" }, { serverId: "s2", section: "commands" }], activeServerId: "s1" };
      fake.commands = [
        fake.command("c1", "<b>Disk</b>", "df -h"),
        fake.command("c2", "Clean up", "docker system prune -f\necho done", { serverId: null, asRoot: true, ask: true }),
        fake.command("c3", "Follow the log", "tail -f /var/log/nginx/access.log"),
      ];
    },
    /** Туннели всех трёх видов; имя одного похоже на разметку. */
    tunnels: () => {
      fake.workspace = { tabs: [{ serverId: "s1", section: "tunnels" }, { serverId: "s2", section: "tunnels" }], activeServerId: "s1" };
      const tunnel = (id, name, change) => ({ id, serverId: "s1", name, kind: "local", bindHost: "localhost", bindPort: 5432, targetHost: "127.0.0.1", targetPort: 5432, ...change });
      fake.tunnels = [
        tunnel("t1", "Database", {}),
        tunnel("t2", "<b>Proxy</b>", { kind: "socks", bindPort: 1080, targetHost: "", targetPort: 0 }),
        tunnel("t3", "Preview", { kind: "remote", bindHost: "0.0.0.0", bindPort: 8080, targetHost: "localhost", targetPort: 3000 }),
      ];
      fake.sockets.listeners = [fake.listener("0.0.0.0", 80), fake.listener("0.0.0.0", 53, { protocol: "udp" })];
    },
    /** Сотни портов и адресов: по ним видно, что прокручивается. */
    manySockets: () => {
      seeds.sockets();
      fake.sockets.listeners.push(...Array.from({ length: 700 }, (_, index) => fake.listener("0.0.0.0", 20_000 + index, { owner: { id: 1000, name: "admin" } })));
      fake.sockets.listeners[0].peers = Array.from({ length: 200 }, (_, index) => ({ protocol: "tcp", address: `10.9.${index}.7`, port: null, count: 1, states: [{ state: "established", count: 1 }] }));
      fake.sockets.listeners[0].total = { active: 230, opening: 0, closing: 0, addresses: 230 };
    },
    /** Две тысячи пакетов: по ним видно, не запаздывает ли список. */
    manyPackages: () => {
      seeds.packages();
      fake.packages.packages.push(...Array.from({ length: 2000 }, (_, index) => fake.package(`lib-number-${String(index).padStart(4, "0")}`, "One of many libraries with a rather long description of what it is for", index % 40 ? {} : { upgrade: { version: "2.0", security: index % 80 === 0 } })));
    },
    /** Ключи, с которыми бывает всякое. */
    keys: () => {
      fake.workspace = { tabs: [{ serverId: "s1", section: "ssh-keys" }, { serverId: "s2", section: "ssh-keys" }], activeServerId: "s1" };
      const limits = (change) => ({ from: null, command: null, expires: null, authority: false, restricted: false, ...change });
      fake.keys = [
        fake.key("anna@laptop", { own: "yes" }),
        fake.key("backup@storage", { kind: "ssh-rsa", bits: 3072, options: 'restrict,command="/usr/bin/backup --all",from="10.0.0.0/8"', limits: limits({ from: "10.0.0.0/8", command: "/usr/bin/backup --all", restricted: true }), verdict: { kind: "commandOnly" } }),
        fake.key("contractor", { options: 'expiry-time="20200101"', limits: limits({ expires: { at: "2020-01-01T00:00:00", utc: false } }), verdict: { kind: "expired" } }),
        fake.key("office ca", { options: "cert-authority", limits: limits({ authority: true }), verdict: { kind: "authority" } }),
        fake.key("typo", { options: "no-pty, no-user-rc", verdict: { kind: "badOptions" } }),
        fake.key("old rsa", { kind: "ssh-rsa", bits: 1024, verdict: { kind: "tooShort", required: 2048 } }),
        fake.key("future", { options: "brand-new", unknownOptions: ["brand-new"], verdict: { kind: "unknown" } }),
        fake.key("", { kind: "sk-ssh-ed25519@openssh.com", fingerprint: "SHA256:nX0hpi5mKbTIJ10yBq5/sLQhiI1Y0RBAqN0drDdgJWs" }),
      ];
      fake.keyFacts.otherLines = 2;
    },
    /**
     * Переход на ключ: `s1` подключён по паролю, через него ходит `s3`, а `s2` уже
     * входит по ключу. У компьютера есть ключи всех видов, у агента — свой и общий.
     */
    keySwitch: () => {
      seeds.keys();
      fake.settings.language = "ru";
      fake.keys = [fake.key("old@desk")];
      Object.assign(fake.servers[1], { authMethod: "privateKey", keyPath: "/home/u/.ssh/shared" });
      fake.servers.push({ ...fake.servers[1], id: "s3", name: "Inner", authMethod: "password", keyPath: null, jumpHostId: "s1" });
      const agented = fake.agentKey("vault key");
      fake.agents = { "": { state: "listed", address: "/run/agent.sock", detail: "", keys: [fake.agentKey("same", { fingerprint: "SHA256:plain" }), agented, fake.agentKey("signed", { usage: "certificate" })] } };
      fake.loginKeys = [
        fake.loginKey("lone", { state: "noPublicHalf", fingerprint: null, algorithm: "ssh-rsa" }),
        fake.loginKey("locked", { state: "needsPhrase" }),
        fake.loginKey("old", { state: "oldFormat", algorithm: "ssh-rsa" }),
        fake.loginKey("plain"),
        fake.loginKey("shared", { state: "phraseSaved" }),
      ];
    },
    /** То же на английском. */
    keySwitchEnglish: () => { seeds.keySwitch(); fake.settings.language = "en"; },
    /** То же без единого ключа. */
    noKeys: () => { seeds.keySwitch(); fake.loginKeys = []; fake.agents = { "": { state: "noAddress", address: null, detail: "", keys: [] } }; },
    /** Две вкладки прошлого запуска, выбрана вторая. */
    restored: () => { fake.workspace = { tabs: [{ serverId: "s1", section: "services" }, { serverId: "s2", section: "files" }], activeServerId: "s2" }; fake.settings.language = "ru"; },
    /** Окно macOS: рамку и кнопки рисует система, интерфейс увеличен. */
    macos: () => { fake.system = "Macintosh; Intel Mac OS X 10_15_7"; fake.settings.scale = 160; },
    /**
     * Беды двух серверов: у первого полный диск, упавшая служба, больной контейнер
     * и ждущие исправления, у второго Docker доступен только root.
     */
    problems: () => {
      fake.workspace = { tabs: [{ serverId: "s1", section: "files" }, { serverId: "s2", section: "overview" }], activeServerId: "s1" };
      fake.settings.expandedGroups = ["storage"];
      fake.units = [{ name: "nginx.service", description: "A web server", active: "failed", sub: "failed" }, { name: "ssh.service", description: "OpenBSD Secure Shell server" }];
      fake.signals = {
        s1: {
          system: { disks: [fileSystem("/", "/dev/sda2", 92, 8), { ...fileSystem("/mnt/nas", "nas:/srv", 1, 1), silent: true, space: null, inodes: null }], services: { status: "known", names: ["nginx.service"] } },
          containers: { status: "known", troubled: [{ name: "<b>api</b>", trouble: "restarting" }], complete: true },
          updates: { manager: "apt", managerName: "apt", now: 1798200000, reboot: { state: "unknown", running: "6.1.0-9-amd64" }, updates: { answer: "known", fixes: [{ name: "libssl3", from: "1", to: "2", held: false }], others: 0, listsUpdatedAt: 1798195328, sourceChangedAt: 1798190000, detail: "" } },
        },
        s2: { containers: { status: "needsRoot" } },
      };
    },
    /**
     * Сто сообщений о трёх серверах, вкладка есть у первого. Три новых: служба
     * ночью упала и поднялась, диск заполнился, пропадала сеть.
     */
    messages: () => {
      fake.workspace = { tabs: [{ serverId: "s1", section: "overview" }], activeServerId: "s1" };
      fake.servers.push({ ...fake.servers[0], id: "s3", name: "Third", port: 2300 });
      const [minute, now] = [60_000, Date.now()];
      const message = (id, ago, fact, change = {}) => ({ id, serverId: "s1", topic: `${fact.kind}:${fact.name ?? fact.mount ?? ""}`, level: "critical", fact, startedAt: now - ago * minute, raisedAt: now - ago * minute, checkedAt: now - (ago - 10) * minute, endedAt: now - (ago - 15) * minute, outcome: "ended", times: 1, seen: true, ...change });
      fake.messages = [
        message("night", 20, { kind: "service", name: "nginx.service" }, { seen: false, times: 4 }),
        message("disk", 40, { kind: "disk", mount: "/var", by: "space", percent: 96 }, { serverId: "s2", seen: false, outcome: "going", endedAt: null }),
        message("net", 60, { kind: "network" }, { serverId: null, topic: "network", level: "attention", seen: false, outcome: "endedUnseen" }),
        message("markup", 80, { kind: "container", name: "<b>api</b>\nnext", trouble: "restarting" }, { serverId: "s3", level: "attention" }),
        message("strange", 90, { kind: "later" }),
        ...Array.from({ length: 96 }, (_, index) => message(`old${index}`, 3000 + index * 60, { kind: "service", name: `worker-${index}.service` }, { serverId: "s2" })),
      ];
    },
    /** Три сервера без вкладок: о втором есть прошлая сводка, о третьем ничего не известно. */
    summary: () => {
      fake.workspace = { tabs: [], activeServerId: null };
      fake.servers.push({ ...fake.servers[0], id: "s3", name: "Third", port: 2300 });
      fake.summaries = [{ serverId: "s2", summary: { readAt: Date.UTC(2026, 11, 20, 10, 0), memoryPercent: 61, disk: { mount: "/var", percent: 93 }, load: 0.25, cores: 2, problems: 1, level: "attention" } }];
      fake.signals = { s1: { system: { disks: [fileSystem("/", "/dev/sda2", 41, 59), fileSystem("/srv/projects/customers/archive/postgresql", "/dev/sdb1", 78, 22)] } } };
    },
    /** Тридцать серверов на русском, у каждого второго есть прошлая сводка. */
    manyServers: () => {
      fake.settings.language = "ru";
      fake.workspace = { tabs: [{ serverId: "s1", section: "overview" }], activeServerId: null };
      for (let number = 3; number <= 30; number += 1) fake.servers.push({ ...fake.servers[0], id: `s${number}`, name: `web-${number}.production.example`, port: 2300 + number, groupName: number % 3 ? "Рабочие" : undefined, tags: number % 4 ? [] : ["база", "резерв"] });
      fake.summaries = fake.servers.filter((_, index) => index % 2).map(({ id }, index) => ({ serverId: id, summary: { readAt: Date.UTC(2026, 11, 20, 10, index), memoryPercent: index % 5 ? 20 + index : null, disk: { mount: index % 3 ? "/" : "/var/lib/docker/volumes/customers/postgresql", percent: 40 + index }, load: index / 4, cores: 1 + (index % 8), problems: index % 4, level: index % 4 ? "attention" : null } }));
      fake.signals = { s1: { system: { load: 9.5, disks: [fileSystem("/", "/dev/sda2", 97, 3)], services: { status: "known", names: ["nginx.service"] } } } };
    },
    /** Пятьдесят серверов для обхода; вкладка открыта у первого. */
    sweep: () => {
      fake.settings.language = "ru";
      fake.workspace = { tabs: [{ serverId: "s1", section: "overview" }], activeServerId: null };
      for (let number = 3; number <= 50; number += 1) fake.servers.push({ ...fake.servers[0], id: `s${number}`, name: `web-${String(number).padStart(2, "0")}`, port: 2300 + number });
    },
    /** База, которую обновила более новая версия. */
    tooNew: () => { fake.startupError = { kind: "databaseTooNew", path: "/data/servmgrbox.sqlite3" }; },
    /** Прежняя версия сохранила вкладку на терминале: теперь он открывается в нижней панели. */
    terminal: () => { fake.workspace = { tabs: [{ serverId: "s1", section: "terminal" }], activeServerId: "s1" }; },
    /** Две вкладки прошлого запуска, третий сервер без вкладки, службы и контейнеры: для нижней панели. */
    dock: () => {
      fake.workspace = { tabs: [{ serverId: "s1", section: "overview" }, { serverId: "s2", section: "overview" }], activeServerId: "s1" };
      Object.assign(fake.capabilities, { systemd: true, journalctl: true, docker: true });
      fake.units = [{ name: "ssh.service", description: "OpenBSD Secure Shell server" }, { name: "nginx.service", description: "A web server" }];
      fake.containers = [{ name: "web", image: "nginx:1" }];
      fake.servers.push({ ...fake.servers[1], id: "s3", name: "Third", port: 2223 });
    },
    /** При первой загрузке окна не удалось подписаться на события бэкенда; повтор проходит. */
    noEvents: () => { if (performance.getEntriesByType("navigation")[0].type !== "reload") fake.failListen = "log-stream-output"; },
    /** Сервер без systemd и контейнеров. */
    bare: () => { Object.assign(fake.capabilities, { systemd: false, docker: false, podman: false, packageManager: "apk" }); },
    /** Две вкладки прошлого запуска стоят на обзоре. */
    overview: () => { fake.workspace = { tabs: [{ serverId: "s1", section: "overview" }, { serverId: "s2", section: "overview" }], activeServerId: "s1" }; },
    /** Тот же сервер, а вкладка прошлого запуска стоит не на обзоре. */
    /** Две вкладки на «Службах» и служба каждого вида. */
    services: () => {
      fake.workspace = { tabs: [{ serverId: "s1", section: "services" }, { serverId: "s2", section: "services" }], activeServerId: "s1" };
      fake.units = [
        { name: "nginx.service", description: "A high performance web server" },
        { name: "ssh.service", description: "OpenBSD Secure Shell server", guardsAccess: true },
        { name: "backup.service", description: "Nightly copy of the database", active: "inactive", sub: "dead", autostart: "disabled" },
        { name: "mailer.service", description: "Sends mail", active: "failed", sub: "failed" },
        { name: "journald.service", description: "Journal Service", autostart: "unmanaged" },
        { name: "hidden.service", load: "masked", active: "inactive", sub: "dead", autostart: "masked" },
        { name: "tty.service", description: "Console", autostart: "runtime", active: "active", sub: "exited" },
        { name: "odd.service", autostart: "other", autostartRaw: "brand-new" },
        { name: "silent.service", active: "inactive", sub: "dead", autostart: null },
      ];
    },
    /** Две вкладки на «Контейнерах» и контейнер в каждом состоянии. */
    containers: () => {
      fake.workspace = { tabs: [{ serverId: "s1", section: "containers" }, { serverId: "s2", section: "containers" }], activeServerId: "s1" };
      const started = Math.floor(Date.now() / 1000) - 3 * 3600;
      fake.containers = [
        { name: "web", image: "nginx:1.27", startedAt: started, ports: ["0.0.0.0:8080->80/tcp"], health: "healthy", project: "shop", restartPolicy: "unless-stopped" },
        { name: "db", image: "postgres:17", startedAt: started, health: "unhealthy", project: "shop" },
        { name: "loop", image: "broken:1", state: "restarting", exitCode: 3, restartPolicy: "always" },
        { name: "job", image: "backup:1", state: "exited", exitCode: 7, outOfMemory: true },
        { name: "old", image: "nginx:1.20", state: "exited", exitCode: 143 },
        { name: "idle", image: "redis:7", state: "paused", startedAt: started },
        { name: "fresh", image: "redis:7", state: "created" },
        { name: "odd", image: "odd:1", state: "other", stateRaw: "hibernating" },
      ];
      fake.load = { web: [1.5, 40 * 1024 ** 2] };
      fake.images = [
        { id: "aaa111", repository: "nginx", tag: "1.27", sizeBytes: 190_000_000, createdAt: 1700000000 },
        { id: "aaa111", repository: "nginx", tag: "stable", sizeBytes: 190_000_000, createdAt: 1700000000 },
        { id: "bbb222", repository: null, tag: null, sizeBytes: null, createdAt: null },
      ];
      fake.volumes = [{ name: "pgdata", driver: "local", mountpoint: "/var/lib/docker/volumes/pgdata/_data", inUse: true }, { name: "stale", driver: "local", mountpoint: null, inUse: false }];
      fake.networks = [{ id: "0123456789abcdef", name: "bridge", driver: "bridge", scope: "local", builtin: true }, { id: "fedcba9876543210", name: "shop_default", driver: "bridge", scope: "local", builtin: false }];
    },
    /** Две вкладки на «Файлах» и папка /srv со всем, что бывает в папке: скрытое, ссылки, чужой владелец, закрытая папка. */
    files: () => {
      fake.workspace = { tabs: [{ serverId: "s1", section: "files" }, { serverId: "s2", section: "files" }], activeServerId: "s1" };
      Object.assign(fake.entries, {
        "/srv": { kind: "directory" }, "/srv/alpha": { kind: "directory" }, "/srv/Beta": { kind: "directory" }, "/srv/.cache": { kind: "directory" },
        "/srv/empty": { kind: "directory" }, "/srv/locked": { kind: "directory" }, "/srv/veiled": { kind: "directory" }, "/srv/veiled/.secret": {},
        "/srv/zeta.log": { sizeBytes: 5000, modifiedAt: 1700000300 },
        "/srv/big.bin": { sizeBytes: 9_000_000, modifiedAt: null, owner: null, group: null, uid: 1001, gid: 1001, mode: null },
        "/srv/current": { kind: "symlink", link: { target: "alpha", end: "directory" } },
        "/srv/dead": { kind: "symlink", link: { target: "/nowhere", end: "broken" } },
      });
      fake.files["/srv/notes.txt"] = { content: "hello\n", sha: "sha-n", lineEnding: "lf" };
      fake.files["/srv/.profile"] = { content: "", sha: "sha-p", lineEnding: "lf" };
      fake.folderFailures["/srv/locked"] = "permissionDenied";
    },
    /** Две вкладки на Compose: упавшая служба, работающий, остановленный и ещё не запущенный проекты. */
    compose: () => {
      fake.workspace = { tabs: [{ serverId: "s1", section: "compose" }, { serverId: "s2", section: "compose" }], activeServerId: "s1" };
      fake.compose.projects = [
        fake.composeProject("blog", { web: [{}] }),
        fake.composeProject("shop", { web: [{ image: "nginx:1.27" }], db: [{ state: "exited", exitCode: 3 }], extra: [{ state: "exited", exitCode: 143 }] }, { files: ["/srv/shop/compose.yml", "/srv/shop/compose.override.yml"] }),
        fake.composeProject("staging", { web: [{ state: "exited", exitCode: 143 }] }, { directory: "/data/far", files: ["/data/far/compose.yml"] }),
      ];
      fake.compose.folders = [
        { directory: "/srv/shop", path: "/srv/shop/compose.yml", others: ["/srv/shop/compose.override.yml", "/srv/shop/docker-compose.prod.yml"] },
        { directory: "/opt/new", path: "/opt/new/compose.yml", others: [] },
      ];
      fake.compose.profiles = {
        shop: fake.composeProfile({ web: { image: "nginx:1.27", dependsOn: ["db"], environment: ["DB_PASSWORD", "TZ"] }, db: { image: "postgres:17" }, extra: { built: true, image: null }, worker: {} }, { created: ["worker"], recreated: ["web"] }),
        blog: fake.composeProfile({ web: {} }),
        staging: fake.composeProfile({ web: {} }),
        "/opt/new/compose.yml": fake.composeProfile({ app: {}, cache: {} }, { created: ["app", "cache"] }),
      };
    },
    /** Проектов Compose нет ни среди контейнеров, ни на диске. */
    noCompose: () => { fake.workspace = { tabs: [{ serverId: "s1", section: "compose" }], activeServerId: "s1" }; },
    /** Три сервера, третий ходит через второй; в `~/.ssh` есть ключи и настройки. */
    servers: () => {
      fake.settings.language = "ru";
      fake.servers.push({ ...fake.servers[1], id: "s3", name: "Inner", host: "10.0.0.3", port: 22, jumpHostId: "s2", groupName: "Home", tags: ["db"], notes: "first line" });
      fake.secrets = { s1: { password: true, sudoPassword: true } };
      const entry = (alias, change) => ({ alias, host: alias, username: null, port: 22, keyPath: null, agent: null, jump: null, partial: false, ...change });
      fake.ssh = {
        sources: {
          keys: [{ path: "/home/u/.ssh/id_ed25519", name: "id_ed25519", algorithm: "ssh-ed25519", encrypted: true }],
          entries: [
            entry("web", { host: "10.0.0.9", username: "anna", port: 2200, keyPath: "/home/u/.ssh/id_ed25519" }),
            entry("inside", { partial: true, jump: { name: "bastion", host: "bastion.example", username: null, port: 22, several: true } }),
            entry("agented", { host: "10.0.0.8", agent: { path: "/run/vault.sock", key: null } }),
            entry("nested", { jump: { name: "other", host: "localhost", username: "root", port: 2222, several: false } }),
          ],
        },
        files: { "/home/u/.ssh/id_ed25519": { state: "encrypted", algorithm: "ssh-ed25519" }, "/home/u/.ssh/id_ed25519.pub": { state: "publicKey" } },
      };
      fake.agents = {
        "": { state: "listed", address: "/run/agent.sock", detail: "", keys: [fake.agentKey("work <b>laptop</b>"), fake.agentKey("signed", { usage: "certificate", algorithm: "ssh-ed25519-cert-v01@openssh.com" })] },
        "/run/vault.sock": { state: "listed", address: "/run/vault.sock", detail: "", keys: [] },
      };
    },
    /** Опись двух серверов недельной давности и третьего, где она не читалась; подключённых нет. */
    described: () => {
      seeds.restored();
      fake.servers[0].groupName = "acme";
      fake.servers.push({ ...fake.servers[1], id: "s3", name: "Quiet", host: "10.0.0.3" });
      const at = Date.now() - 7 * 86400000;
      const record = (serverId, part, content, change) => ({ serverId, part, readAt: at, asRoot: false, complete: true, content: { part, ...content }, failure: null, ...change });
      const port = (number, program, change) => ({ port: number, protocol: "tcp", address: "0.0.0.0", program, unit: null, engine: null, programReadAt: null, ...change });
      const container = (name, image, change) => ({ name, image, state: "running", project: null, sites: [], ...change });
      const service = (name, active = "active") => ({ name, active, autostart: "enabled" });
      fake.inventory = [
        record("s1", "system", { distro: "Debian GNU/Linux 12", architecture: "x86_64" }),
        record("s1", "sites", { items: [{ name: "shop.example.ru", server: "nginx" }, { name: "www.shop.example.ru", server: "nginx" }], servers: ["nginx"], unreadFiles: 0 }),
        record("s1", "containers", { items: null }),
        record("s1", "services", { items: [service("nginx.service"), service("postgresql.service"), service("old.service", "failed")] }),
        record("s1", "ports", { items: [port(80, "nginx"), port(443, "nginx"), port(5432, "postgres", { address: "127.0.0.1" })] }),
        record("s2", "system", { distro: "Alpine Linux v3.21", architecture: "aarch64" }),
        record("s2", "sites", { items: [{ name: "open.example", server: "nginx" }], servers: ["nginx"], unreadFiles: 2 }, { complete: false }),
        record("s2", "containers", { items: [container("<b>db</b>", "postgres:16", { project: "billing" }), container("web", "traefik/whoami", { sites: ["who.example"] })] }),
        record("s2", "services", { items: null }),
        record("s2", "ports", { items: [port(8080, null)] }),
      ];
    },
    /** Как `restored`, но на второй сервер входят по ключу. */
    keyLogin: () => { seeds.restored(); Object.assign(fake.servers[1], { authMethod: "privateKey", keyPath: "~/.ssh/work" }); },
    /** Ни одного сервера. */
    noServers: () => { seeds.restored(); fake.servers = []; fake.workspace = { tabs: [], activeServerId: null }; },
    /** Список серверов с первого раза не читается. */
    listFails: () => { fake.next.list_servers = () => { throw { kind: "message", message: "Could not read servers: database is locked" }; }; },
    bareContainers: () => { seeds.bare(); fake.workspace = { tabs: [{ serverId: "s1", section: "containers" }], activeServerId: "s1" }; },
    bareFiles: () => { seeds.bare(); fake.workspace = { tabs: [{ serverId: "s1", section: "files" }], activeServerId: "s1" }; },
  };
  let shaCounter = 1;

  /** Задерживает ответ на команду, пока сценарий не вызовет release. */
  fake.hold = (command) => {
    let open;
    const gate = new Promise((resolve) => { open = resolve; });
    fake.held[command] = { gate, open };
  };
  fake.release = (command) => {
    const held = fake.held[command];
    delete fake.held[command];
    held?.open();
  };
  /** Посылает интерфейсу событие так, как это сделал бы Tauri (например, перетаскивание файла в окно). */
  fake.emit = (event, payload) => { for (const handler of [...(fake.listeners[event]?.values() ?? [])]) handler({ event, id: 1, payload }); };
  /** Сколько команд выполняется. Ноль значит, что интерфейс дождался всех ответов, кроме задержанных сценарием. */
  fake.busy = () => fake.running;
  /**
   * Сбой подключения в том виде, в каком его отдаёт бэкенд: шаг назван кодом,
   * сообщение сервера лежит рядом, а `login` говорит, чем входили.
   */
  fake.connectionFailure = (step, serverId, detail, target = null, login = null) => {
    const server = fake.servers.find((item) => item.id === serverId);
    return { kind: "connectionFailed", step, server: server.name, host: server.host, port: server.port, detail, target, message: `Could not connect to ${server.host}: ${detail}`, login: login && { serverId, username: server.username, method: server.authMethod, key: null, offers: null, secondFactor: false, ...login } };
  };
  /** Ключ агента в том виде, в каком его отдаёт бэкенд. */
  fake.agentKey = (name, change = {}) => ({ publicKey: `ssh-ed25519 AAAA${name.replace(/\W/g, "")} ${name}`, name, algorithm: "ssh-ed25519", fingerprint: `SHA256:${name.replace(/\W/g, "")}`, usage: "usable", ...change });
  /** Сохранённая команда сервера `s1`. */
  fake.command = (id, name, command, change = {}) => ({ id, serverId: "s1", name, command, asRoot: false, ask: false, ...change });
  /** Вывод команды, которая сейчас выполняется. */
  /** Процесс списка. */
  fake.process = (pid, name, change = {}) => ({
    pid, name, startedTicks: 1000 + pid, parent: 1, command: null, userId: 0, user: "root", state: "sleeping", kernel: false,
    threads: 1, cpuTicks: 10, earlierCpuTicks: 10, memoryBytes: 1024 ** 2, guardsAccess: false, ...change,
  });
  fake.print = (text, skipped = 0) => fake.emit("command-output", { operationId: fake.argsOf("run_saved_command").at(-1).operationId, text, skipped });
  /** Отказ туннеля в том виде, в каком его отдаёт бэкенд. */
  fake.tunnelFailure = (reason, change = {}) => ({ reason, field: null, target: "", detail: "", connection: null, ...change });
  /** Меняет состояние туннеля и сообщает о нём событием. Возвращает то же, что команда запуска. */
  fake.setTunnel = (id, state) => {
    fake.tunnelRevision += 1;
    const report = { id, serverId: fake.tunnels.find((tunnel) => tunnel.id === id).serverId, revision: fake.tunnelRevision, state };
    fake.tunnelStates[id] = report;
    fake.emit("tunnel-changed", structuredClone(report));
    return report;
  };
  /** Состояние работающего туннеля. */
  fake.runningTunnel = (change = {}) => ({ status: "running", since: 1798200000000, connections: 0, listens: null, narrowed: false, lastRefusal: null, ...change });
  /** Отказ в действии с файлом в том виде, в каком его отдаёт бэкенд. */
  fake.fileFailure = (reason, path, detail = "") => ({ kind: "fileFailed", reason, path, detail });
  /** Есть ли на «сервере» запись с таким путём. */
  fake.exists = (path) => path in fake.files || path in fake.entries;
  /** Записи папки «сервера» в том виде, в каком их отдаёт бэкенд. */
  fake.folder = (folder) => {
    const prefix = folder === "/" ? "/" : `${folder}/`;
    const paths = [...new Set([...Object.keys(fake.entries), ...Object.keys(fake.files)])].filter((path) => path.startsWith(prefix) && path !== folder && !path.slice(prefix.length).includes("/"));
    return paths.map((path) => {
      const name = path.slice(prefix.length);
      const file = fake.files[path];
      const given = fake.entries[path] ?? {};
      return { name, path, kind: "file", sizeBytes: file ? file.content.length : given.kind === "directory" ? null : 0, modifiedAt: 1700000000, mode: given.kind === "directory" ? 0o755 : 0o644, uid: 0, gid: 0, owner: "root", group: "root", hidden: name.startsWith("."), link: null, ...given };
    });
  };
  /** Служба «сервера» в том виде, в каком её отдаёт бэкенд. */
  fake.unit = (given) => ({ description: null, load: "loaded", active: "active", sub: "running", autostart: "enabled", autostartRaw: null, guardsAccess: false, ...given });
  /** Сведения о службе: у работающей есть процесс и память, у остановленной их нет. */
  fake.profile = (name) => {
    const unit = fake.unit(fake.units.find((item) => item.name === name));
    const running = unit.active === "active";
    return {
      unit, since: 1700000000, mainPid: running ? 4242 : null, memoryBytes: running ? 36 * 1024 ** 2 : null, tasks: running ? 3 : null,
      command: `/usr/sbin/${name.replace(".service", "")} -D`, unitFile: `/lib/systemd/system/${name}`, result: "success", exitStatus: 0, canReload: true,
      journalPartial: false, journal: [`2026-12-24T07:39:03+0000 host systemd[1]: Started ${name}.`], ...fake.profiles[name],
    };
  };
  /** Отказ в действии со службой в том виде, в каком его отдаёт бэкенд. */
  fake.serviceFailure = (reason, unit, detail = "", profile = null) => ({ kind: "serviceFailed", reason, unit, detail, profile });
  /** SSH-ключ в том виде, в каком его отдаёт бэкенд; строка файла — вид, отпечаток и комментарий. */
  fake.key = (comment, change = {}) => {
    const fingerprint = change.fingerprint ?? `SHA256:${comment}`;
    return {
      id: `line of ${comment || fingerprint}`, kind: "ssh-ed25519", bits: 256, fingerprint, comment, options: "",
      limits: { from: null, command: null, expires: null, authority: false, restricted: false }, unknownOptions: [], verdict: { kind: "works" }, sure: (change.verdict?.kind ?? "works") === "works", own: "no", ...change,
    };
  };
  /** Ключ из `~/.ssh` для перехода; фраза у всех одна — `right words`. */
  fake.loginKey = (name, change = {}) => ({ path: `/home/u/.ssh/${name}`, name, algorithm: "ssh-ed25519", fingerprint: `SHA256:${name}`, state: "ready", ...change });
  /** Отказ перевести сервер на ключ в том виде, в каком его отдаёт бэкенд. */
  fake.keyLoginFailure = (reason, change = {}) => ({ kind: "keyLoginFailed", reason, obstacle: null, verdict: null, connection: null, left: null, detail: "", ...change });
  /** Отказ по ключам в том виде, в каком его отдаёт бэкенд. */
  fake.keyFailure = (reason, change = {}) => ({ kind: "keyFailed", reason, target: "", detail: "", ...change });
  /** Разбирает «вид данные комментарий»; данными служит слово, а отпечатком — оно же. */
  fake.parseKey = (text) => {
    const found = /^(?:(\S+) )?(ssh-ed25519|ssh-rsa) (\S+)(?: (.*))?$/u.exec(text.trim());
    if (!found) throw fake.keyFailure("notAKey");
    const [, options = "", kind, data, comment = ""] = found;
    if (data === "CUT") throw fake.keyFailure("truncated");
    return { ...fake.key(comment, { kind, options, fingerprint: `SHA256:${data}` }), id: `line of ${text.trim()}` };
  };
  /** Отказ в действии с учётной записью: код причины и то, к чему он относится. */
  fake.packageFailure = (reason, names = [], detail = "") => ({ kind: "packageFailed", reason, names, detail });
  /** Открытый порт с соединениями; чего не сказано, то обычное. */
  fake.listener = (address, port, change = {}) => {
    const protocol = change.protocol ?? "tcp";
    const scope = ["0.0.0.0", "::"].includes(address) ? "all" : address.startsWith("127.") ? "loopback" : "address";
    return { protocol, address, port, scope, alsoIpv4: false, socket: `${protocol} ${address} ${port}`, owner: { id: 0, name: "root" }, unit: null, container: null, total: { active: 0, opening: 0, closing: 0, addresses: 0 }, peers: [], ...change };
  };
  /** Установленный пакет «сервера». */
  fake.package = (name, description, change = {}) => ({ name, version: "1.0", architecture: "all", description, held: false, upgrade: null, ...change });
  /** План изменения: как настоящий, он называет всех, кого заденет. */
  fake.packagePlan = (change) => {
    const { packages } = fake.packages;
    const planned = ({ name, version, upgrade }, kind) => ({ name, from: kind === "install" ? null : version, to: kind === "remove" ? null : (upgrade?.version ?? "1.0"), security: kind === "upgrade" ? upgrade.security : null });
    const plan = { installs: [], upgrades: [], removals: [], staying: [], approximate: false, accessUnknown: false, downloadBytes: null };
    if (change.kind === "install") {
      plan.installs.push(planned({ name: change.name, version: null }, "install"));
      plan.downloadBytes = 2048;
    }
    if (change.kind === "remove") plan.removals = packages.filter(({ name }) => name === change.name || fake.needs[change.name]?.includes(name)).map((item) => planned(item, "remove"));
    const wanted = { upgrade: (item) => item.name === change.name, upgradeAll: () => true, upgradeSecurity: (item) => item.upgrade.security }[change.kind];
    if (wanted) {
      plan.upgrades = packages.filter((item) => item.upgrade && !item.held && wanted(item)).map((item) => planned(item, "upgrade"));
      if (change.kind !== "upgrade") plan.staying = packages.filter((item) => item.upgrade && item.held && wanted(item)).map(({ name, held }) => ({ name, held }));
    }
    plan.lines = [...plan.installs, ...plan.upgrades, ...plan.removals].map(({ name, from, to }) => `${name} ${from} ${to}`);
    return plan;
  };
  /** Делает с пакетами «сервера» то, что обещал план. */
  fake.applyPlan = (plan) => {
    const gone = new Set(plan.removals.map(({ name }) => name));
    fake.packages.packages = fake.packages.packages.filter(({ name }) => !gone.has(name));
    for (const { name, to } of plan.upgrades) Object.assign(fake.packages.packages.find((item) => item.name === name), { version: to, upgrade: null });
    for (const { name } of plan.installs) fake.packages.packages.push(fake.package(name, fake.repository.find((item) => item.name === name)?.description ?? ""));
  };
  fake.accountFailure = (reason, target = "", detail = "") => ({ kind: "accountFailed", reason, target, detail });
  /** Обычный местный пользователь. */
  fake.user = (name, uid, change = {}) => ({
    name, uid, gid: uid, home: `/home/${name}`, shell: "/bin/sh", shellState: "login", primaryGroup: name, supplementaryGroups: [],
    lastLogin: { status: "unknown" }, system: false, local: true, ...change,
  });
  /** Обычная местная группа. */
  fake.group = (name, gid, change = {}) => ({ name, gid, members: [], primaryOf: [], system: false, local: true, ...change });
  /** Отказ в действии с файрволом: код причины и то, к чему он относится. */
  fake.firewallFailure = (reason, change = {}) => ({ kind: "firewallFailed", reason, target: "", detail: "", ...change });
  /** Правило файрвола; действие и порт короткой записи (`allow 22/tcp`) берутся из неё самой. */
  fake.rule = (id, change = {}) => {
    const [, action = "allow", ports = null, protocol = "tcp"] = /^(allow|deny) (\d+)\/(tcp|udp)$/u.exec(id) ?? [];
    return {
      id, comment: null, action: id.startsWith("deny") ? "deny" : action, direction: "in", ports, protocol, service: null, source: null, destination: null,
      interface: null, scope: "both", parsed: true, removable: true, opensSsh: action === "allow" && ports === String(fake.firewall.sshPort), ...change,
    };
  };
  /** Правила, которые сейчас открывают порт SSH. */
  fake.openingSsh = () => fake.firewall.rules.filter((rule) => rule.opensSsh).map((rule) => rule.id);
  /** Файрвол так, как его прочитал бы бэкенд. */
  fake.firewallState = () => {
    if (fake.firewallGap) return structuredClone(fake.firewallGap);
    const { sshPort, sshSource = "connection", access, ...firewall } = fake.firewall;
    const ids = fake.openingSsh();
    const derived = ids.length ? { kind: "rules", ids } : { kind: firewall.unlisted === "allow" ? "policy" : "closed" };
    return structuredClone({ status: "read", firewall: { ...firewall, ssh: { port: sshPort, source: sshSource, access: access ?? derived } } });
  };
  /** Задача cron пользователя в том виде, в каком её отдаёт бэкенд; идентификатор — содержимое строки. */
  fake.cronJob = (command, schedule = "0 2 * * *", change = {}) => ({ id: `user:${schedule} ${command}${change.enabled === false ? ":off" : ""}`, origin: { kind: "user" }, user: "root", schedule, summary: { kind: "daily", times: [120] }, command, enabled: true, run: { kind: "next", at: "2026-12-25T02:00:00+03:00" }, ...change });
  /** Задача системного файла. */
  fake.systemJob = (path, line, command, change = {}) => ({ ...fake.cronJob(command, "17 * * * *"), id: `system:${path}:${line}`, origin: { kind: "system", path, line }, summary: { kind: "hourly", minute: 17 }, run: { kind: "next", at: "2026-12-24T12:17:00+03:00" }, ...change });
  /** Отказ по crontab в том виде, в каком его отдаёт бэкенд. */
  fake.cronFailure = (reason, change = {}) => ({ kind: "cronFailed", reason, target: "", detail: "", field: null, hint: null, ...change });
  /** Контейнер «сервера» в том виде, в каком его отдаёт бэкенд; идентификатор — имя, дополненное нулями. */
  fake.container = (given) => ({ id: given.name.padEnd(64, "0"), image: "app:1", state: "running", stateRaw: null, health: null, startedAt: null, finishedAt: null, exitCode: null, outOfMemory: false, ports: [], restartPolicy: null, autoRemove: false, project: null, ...given,
    // Время работы считает сервер по своим часам.
    runningSeconds: (given.state ?? "running") === "running" && given.startedAt ? Math.floor(Date.now() / 1000) - given.startedAt : null });
  /** Итог удавшегося действия в том виде, в каком его отдаёт бэкенд. */
  fake.outcome = (container) => (container ? { kind: "present", container: fake.container(container) } : { kind: "gone" });
  /** Ищет контейнер по имени или идентификатору; чего нет, на то отказ. */
  fake.findContainer = (target) => {
    const found = fake.containers.find((item) => item.name === target || fake.container(item).id === target);
    if (!found) throw fake.containerFailure("notFound", target);
    return found;
  };
  /** Отказ в действии с ресурсом в том виде, в каком его отдаёт бэкенд. */
  fake.containerFailure = (reason, target, detail = "", container = null) => ({ kind: "containerFailed", reason, target, detail, container });
  /** Проект Compose из `/srv/<имя>`: служба → её контейнеры, у каждого только отличия от работающего. */
  fake.composeProject = (name, services, change = {}) => ({
    name, directory: `/srv/${name}`, files: [`/srv/${name}/compose.yml`], mixedFiles: false,
    services: Object.entries(services).map(([service, copies]) => ({ name: service, containers: copies.map((copy, index) => fake.container({ name: `${name}-${service}-${index + 1}`, project: name, ...copy })) })),
    ...change,
  });
  /** Сведения из файлов проекта: служба → отличия от обычной, и что изменит применение. */
  fake.composeProfile = (services, changes = {}) => ({
    name: null,
    services: Object.entries(services).map(([name, change]) => ({ name, image: `${name}:1`, built: false, dependsOn: [], environment: [], replicas: null, ...change })),
    changes: { predictable: true, created: [], recreated: [], reduced: [], unlisted: [], ...changes },
  });
  /** Отказ в действии с проектом Compose в том виде, в каком его отдаёт бэкенд. */
  fake.composeFailure = (reason, target, change = {}) => ({ kind: "composeFailed", reason, target, detail: "", changes: null, project: null, ...change });
  /** Ищет проект, как бэкенд: запущенный — по имени, новый — по файлу, если папка не занята. */
  fake.findProject = (target) => {
    const { projects } = fake.compose;
    if (target.kind === "known") {
      const found = projects.find((item) => item.name === target.name);
      if (!found) throw fake.composeFailure("notFound", target.name);
      return found;
    }
    const directory = target.path.slice(0, target.path.lastIndexOf("/"));
    const owner = projects.find((item) => item.directory === directory);
    if (owner) throw fake.composeFailure("occupied", owner.name);
    return null;
  };
  /** Аргументы всех вызовов команды. */
  fake.argsOf = (command) => fake.calls.filter((call) => call.command === command).map((call) => call.args);
  /** Запись измерения: размер в гигабайтах. */
  fake.diskEntry = (path, gigabytes, kind) => ({ path, bytes: gigabytes * 1024 ** 3, kind, modifiedAt: 1798000000, lengthBytes: kind === "file" ? gigabytes * 1024 ** 3 : 4096 });
  /** Удачное измерение папки; занято 30 ГБ, две папки закрыты, один файл удалён, но открыт. */
  fake.measured = (folder, change = {}) => ({
    status: "measured",
    measurement: {
      folder, entries: [], unnamed: [], walked: 120345, unread: 2, cut: false, capped: false, whole: true, fileSystem: "ext4", usedBytes: 30 * 1024 ** 3,
      held: [{ path: "/var/log/nginx/access.log", bytes: 3 * 1024 ** 3, mounts: ["/"], processes: [{ pid: 80, name: "nginx" }, { pid: 81, name: null }], holders: 23 }],
      gap: { reason: "passwordRejected", detail: "" },
      ...change,
    },
  });
  /** Состояние хранилища паролей. */
  fake.vaultStatus = () => ({ configured: fake.vault.configured, unlocked: !fake.locked && (fake.vault.configured || fake.vault.setUp) });
  /** Сервер и все, кто подключается через него. */
  /** Стирает сводки и опись сервера и всех, кто подключается через него. */
  fake.forgetSummaries = (serverId) => {
    const moved = fake.routedThrough(serverId);
    fake.summaries = fake.summaries.filter((item) => !moved.includes(item.serverId));
    fake.inventory = fake.inventory.filter((item) => !moved.includes(item.serverId));
  };
  fake.routedThrough = (serverId) => {
    const affected = [serverId];
    for (const id of affected) affected.push(...fake.servers.filter((server) => server.jumpHostId === id && !affected.includes(server.id)).map((server) => server.id));
    return affected;
  };
  // Начальное состояние собирается помощниками, поэтому задаётся после них.
  seeds[new URLSearchParams(location.search).get("seed")]?.();
  Object.defineProperty(navigator, "userAgent", { value: `Mozilla/5.0 (${fake.system})` });

  const handlers = {
    get_startup_error: () => fake.startupError,
    set_quit_label: () => null,
    get_workspace: () => structuredClone(fake.workspace),
    save_workspace: ({ workspace }) => { fake.workspace = structuredClone(workspace); return null; },
    get_settings: () => structuredClone(fake.settings),
    save_settings: ({ settings }) => { fake.settings = structuredClone(settings); return null; },
    list_servers: () => structuredClone(fake.servers),
    read_ssh_sources: () => structuredClone(fake.ssh.sources),
    inspect_private_key: ({ path }) => ({ state: "missing", algorithm: null, ...fake.ssh.files[path] }),
    // Агентов может быть несколько: системный лежит под пустым адресом.
    list_agent_keys: ({ path, known }) => ({
      ...structuredClone(fake.agents[path ?? ""] ?? { state: "unavailable", address: path, detail: `${path}: No such file or directory`, keys: [] }),
      known: known && fake.agentKey(known.split(" ").slice(2).join(" "), { publicKey: known, fingerprint: "SHA256:kept" }),
    }),
    get_saved_secrets: ({ serverId }) => (fake.locked ? null : { password: false, keyPassphrase: false, sudoPassword: false, ...fake.secrets[serverId] }),
    get_server_change_effect: ({ draft }) => {
      const known = fake.servers.find((server) => server.id === draft.id);
      const secret = draft.secrets[draft.authMethod === "password" ? "password" : "keyPassphrase"];
      const same = known && ["host", "port", "username", "authMethod", "keyPath", "agentKey", "agentPath", "jumpHostId"].every((name) => (known[name] ?? "") === (draft[name] ?? ""));
      return !known || (same && secret.kind === "keep") ? [] : fake.routedThrough(draft.id);
    },
    get_server_delete_effect: ({ serverId }) => fake.routedThrough(serverId),
    // Как настоящий бэкенд: всё или ничего, а соединения закрывает только то, от чего они зависят.
    save_server: ({ draft }) => {
      const invalidatedServerIds = handlers.get_server_change_effect({ draft });
      const { secrets, secretsFrom, isNew, ...fields } = draft;
      const kept = Object.values(secrets).every(({ kind }) => kind === "keep");
      if (!kept || (secretsFrom && fake.vault.configured)) {
        if (!fake.vault.configured && !fake.vault.setUp) throw { kind: "masterPasswordSetupRequired", message: "Create a master password" };
        if (fake.locked) throw { kind: "masterPasswordRequired", message: "Unlock the credential vault" };
        const saved = { ...fake.secrets[secretsFrom ?? draft.id] };
        for (const [name, change] of Object.entries(secrets)) if (change.kind !== "keep") saved[name] = change.kind === "set";
        fake.secrets[draft.id] = saved;
        fake.vault.configured = true;
      }
      const known = fake.servers.find((server) => server.id === draft.id);
      const server = { ...(known ?? { createdAt: now }), ...fields, updatedAt: now };
      if (["host", "port", "jumpHostId"].some((name) => known && (known[name] ?? "") !== (server[name] ?? ""))) fake.forgetSummaries(draft.id);
      if (known) Object.assign(known, server);
      else if (isNew) fake.servers.push(server);
      return { server: structuredClone(server), invalidatedServerIds };
    },
    delete_server: ({ serverId }) => {
      const invalidatedServerIds = fake.routedThrough(serverId);
      fake.forgetSummaries(serverId);
      fake.servers = fake.servers.filter((server) => server.id !== serverId);
      if (!fake.locked) delete fake.secrets[serverId];
      return { invalidatedServerIds, secretsErased: !fake.locked };
    },
    export_server_list: ({ path, password }) => {
      fake.listFiles[path] = { password, preview: null };
      return fake.servers.length;
    },
    check_server_list: ({ path }) => {
      const reason = fake.listFiles[path]?.reason;
      if (reason) throw { kind: "serverListFailed", reason, detail: "" };
      return null;
    },
    preview_server_list: ({ path, password }) => {
      const file = fake.listFiles[path];
      if (password !== file.password) throw { kind: "serverListFailed", reason: "notOpened", detail: "" };
      return structuredClone(file.preview);
    },
    // Как настоящий бэкенд: файл уже не тот — отказ, а загруженный сервер получает новый номер.
    import_server_list: ({ path, fingerprint }) => {
      const { preview } = fake.listFiles[path];
      if (preview.fingerprint !== fingerprint) throw { kind: "serverListFailed", reason: "changed", detail: "" };
      fake.servers.push(...preview.added.map((server, place) => ({ id: `loaded-${place}`, authMethod: "password", tags: [], notes: "", card: { responsible: "", hosting: "", backupPlace: "", backupCheckedOn: "", caution: "" }, favorite: false, createdAt: "", updatedAt: "", ...server })));
      return preview.added.length;
    },
    get_credential_status: () => fake.vaultStatus(),
    unlock_credentials: ({ masterPassword }) => {
      if (fake.vault.configured && fake.vault.password && masterPassword !== fake.vault.password) throw { kind: "masterPasswordInvalid", message: "The master password is incorrect" };
      fake.vault.password ??= masterPassword;
      fake.vault.setUp = true;
      fake.locked = false;
      return fake.vaultStatus();
    },
    note_use: () => null,
    refuse_quit: () => null,
    note_quit_question: () => fake.quitBySystem,
    lock_credentials: () => { fake.locked = fake.vault.configured; fake.vault.setUp = false; return fake.vaultStatus(); },
    change_master_password: ({ currentPassword, newPassword }) => {
      if (fake.vault.password && currentPassword !== fake.vault.password) throw { kind: "masterPasswordInvalid", message: "The master password is incorrect" };
      fake.vault.password = newPassword;
      fake.locked = false;
      return fake.vaultStatus();
    },
    reset_credentials: () => { fake.vault = { configured: false, setUp: false, password: null }; fake.secrets = {}; fake.locked = false; return fake.vaultStatus(); },
    connect_server: ({ serverId }) => {
      fake.openServers.add(serverId);
      fake.visits = fake.visits.filter((visit) => visit.serverId !== serverId);
      return { serverId, connectedAt: now, capabilities: structuredClone(fake.capabilities) };
    },
    disconnect_server: ({ serverId }) => { fake.openServers.delete(serverId); return null; },
    cancel_operation: () => null,
    // Между двумя чтениями процессор занят на пятую часть времени.
    get_overview: ({ serverId }) => {
      const ticks = (fake.ticks[serverId] ??= { busy: 1000, total: 10000 });
      ticks.busy += 100;
      ticks.total += 500;
      const overview = structuredClone({ ...fake.overview, ...(fake.overviewOf[serverId] ?? {}) });
      return { serverId, collectedAt: now, hostname: `host-${serverId}`, ...overview, cpu: overview.cpu && { ticks: { ...ticks }, ...overview.cpu } };
    },
    // Как настоящий бэкенд: порядок, поиск и счёт относятся ко всей папке.
    list_remote_folder: ({ request }) => {
      const reason = fake.folderFailures[request.path];
      if (reason) throw fake.fileFailure(reason, request.path, reason === "permissionDenied" ? "Permission denied" : "");
      const all = fake.folder(request.path);
      const needle = request.filter.toLowerCase();
      const shown = all.filter((entry) => (request.showHidden || !entry.hidden) && entry.name.toLowerCase().includes(needle));
      const value = (entry) => ({ name: entry.name.toLowerCase(), size: entry.sizeBytes ?? -1, modified: entry.modifiedAt ?? -1 })[request.sort];
      shown.sort((left, right) => {
        const folders = (left.kind !== "directory") - (right.kind !== "directory");
        if (folders) return folders;
        const [a, b] = request.descending ? [value(right), value(left)] : [value(left), value(right)];
        return a < b ? -1 : a > b ? 1 : left.name.localeCompare(right.name);
      });
      const items = shown.slice(request.offset, request.offset + request.limit);
      return { items, hasMore: request.offset + items.length < shown.length, total: shown.length, hiddenCount: all.filter((entry) => entry.hidden).length, truncated: false, unnamed: fake.unnamed ?? 0 };
    },
    create_remote_folder: ({ path }) => { if (fake.exists(path)) throw fake.fileFailure("exists", path); fake.entries[path] = { kind: "directory" }; return null; },
    create_remote_file: ({ path }) => { if (fake.exists(path)) throw fake.fileFailure("exists", path); fake.files[path] = { content: "", sha: `sha-${++shaCounter}`, lineEnding: "lf" }; return null; },
    rename_remote_path: ({ path, newName }) => {
      const target = `${path.slice(0, path.lastIndexOf("/"))}/${newName}`;
      if (fake.exists(target)) throw fake.fileFailure("exists", target);
      for (const store of [fake.files, fake.entries]) if (store[path]) { store[target] = store[path]; delete store[path]; }
      return null;
    },
    delete_remote_paths: ({ paths }) => {
      for (const path of paths) for (const store of [fake.files, fake.entries]) for (const key of Object.keys(store)) if (key === path || key.startsWith(`${path}/`)) delete store[key];
      return { done: paths.length, total: paths.length, skipped: [], stopped: null };
    },
    change_remote_access: ({ paths, mode, owner, group }) => {
      const skipped = [];
      for (const path of paths) {
        const entry = (fake.entries[path] ??= { kind: "file" });
        if (mode && entry.kind === "symlink") skipped.push(path);
        else if (mode) entry.mode = Number.parseInt(mode, 8);
        if (owner) entry.owner = owner;
        if (group) entry.group = group;
      }
      return { done: paths.length - skipped.length, total: paths.length, skipped, stopped: null };
    },
    download_path: () => null,
    read_remote_file: ({ path }) => { const file = fake.files[path]; return { content: file.content, sha256: file.sha, lineEnding: file.lineEnding }; },
    write_remote_file: ({ path, content, expectedSha256 }) => {
      const current = fake.files[path]?.sha ?? null;
      if (expectedSha256 !== current) return { status: "changed", current };
      const sha = `sha-${++shaCounter}`;
      fake.files[path] = { content, sha, lineEnding: "lf" };
      return { status: "saved", sha256: sha, inPlace: false };
    },
    list_authorized_keys: () => structuredClone({ ...fake.keyFacts, keys: fake.keys }),
    read_key_settings: () => structuredClone(fake.keySettings),
    inspect_public_key: ({ text }) => {
      const { kind, bits, fingerprint, comment, options, limits, unknownOptions } = fake.parseKey(text);
      return { kind, bits, fingerprint, comment, options, limits, unknownOptions };
    },
    add_authorized_key: ({ key }) => {
      const added = fake.parseKey(key);
      const present = fake.keys.find((item) => item.fingerprint === added.fingerprint);
      if (present) return { status: "alreadyPresent", id: present.id };
      fake.keys.push(added);
      return { status: "done", id: added.id };
    },
    list_login_keys: () => structuredClone(fake.loginKeys),
    create_login_key: ({ phrase }) => {
      if (phrase === "") throw fake.keyLoginFailure("phraseNeeded");
      const made = fake.loginKey("servmgrbox_ed25519", { state: phrase === null ? "ready" : "needsPhrase" });
      fake.loginKeys.push(made);
      return structuredClone(made);
    },
    // Как настоящий бэкенд: фраза проверяется до сервера, а настройки меняются последними.
    switch_to_key: ({ serverId, key }) => {
      const file = fake.loginKeys.find(({ path }) => path === key.path);
      if (file && ["needsPhrase", "phraseUnknown"].includes(file.state)) {
        if (!key.phrase) throw fake.keyLoginFailure("phraseNeeded");
        if (key.phrase !== "right words") throw fake.keyLoginFailure("phraseWrong");
      }
      const server = fake.servers.find((item) => item.id === serverId);
      Object.assign(server, file ? { authMethod: "privateKey", keyPath: key.path } : { authMethod: "agent", agentKey: key.publicKey });
      fake.keys.push(fake.key(file?.name ?? "agent key", { own: "yes" }));
      return { server: structuredClone(server), invalidatedServerIds: fake.routedThrough(serverId) };
    },
    // Как настоящий бэкенд: опасность считается по файлу, а не по списку на экране.
    remove_authorized_key: ({ id, accepted, settings }) => {
      const key = fake.keys.find((item) => item.id === id);
      if (!key) return { status: "notFound" };
      const others = fake.keys.filter((item) => item !== key);
      const left = others.filter((item) => item.sure);
      const own = left.some((item) => item.fingerprint === key.fingerprint) ? "no" : key.own;
      const last = left.length === 0;
      if ((last && !accepted.includes("last")) || (own !== "no" && !accepted.includes("own"))) return { status: "needsConsent", own, last, doubtful: last && others.some((item) => ["works", "unknown"].includes(item.verdict.kind)), password: settings?.password ?? null };
      fake.keys.splice(fake.keys.indexOf(key), 1);
      return { status: "done" };
    },
    // Как настоящий бэкенд: упавшие первыми.
    list_services: ({ keep }) => {
      // Остановленный экземпляр шаблона systemd выгружает: он виден, только если о нём спросили.
      const units = fake.units.filter((unit) => !unit.name.includes("@") || unit.active !== "inactive" || keep.includes(unit.name)).map(fake.unit);
      return { units: [...units.filter((unit) => unit.active === "failed"), ...units.filter((unit) => unit.active !== "failed")], truncated: false };
    },
    read_service: ({ service }) => {
      if (!fake.units.some((unit) => unit.name === service)) throw fake.serviceFailure("notFound", service);
      return fake.profile(service);
    },
    // Как настоящий бэкенд: служба доступа без отметки о согласии не останавливается.
    run_service_action: ({ service, action, accessLossAccepted }) => {
      const unit = fake.units.find((item) => item.name === service);
      if (!unit) throw fake.serviceFailure("notFound", service);
      if (unit.guardsAccess && ["stop", "disable"].includes(action) && !accessLossAccepted) throw fake.serviceFailure("accessUnit", service);
      if (action === "start" || action === "restart") Object.assign(unit, { active: "active", sub: "running" });
      if (action === "stop") Object.assign(unit, { active: "inactive", sub: "dead" });
      if (action === "enable") unit.autostart = "enabled";
      if (action === "disable") unit.autostart = "disabled";
      return fake.profile(service);
    },
    list_containers: () => ({ runtime: "docker", items: fake.containers.map(fake.container), truncated: false }),
    list_images: () => ({ runtime: "docker", items: structuredClone(fake.images), truncated: false }),
    list_volumes: () => ({ runtime: "docker", items: structuredClone(fake.volumes), truncated: false }),
    list_networks: () => ({ runtime: "docker", items: structuredClone(fake.networks), truncated: false }),
    read_container_load: () => Object.entries(fake.load).map(([name, [cpuPercent, memoryUsageBytes]]) => ({ id: name.padEnd(12, "0"), cpuPercent, memoryUsageBytes, memoryPercent: null, memoryLimitBytes: null })),
    read_container: ({ container }) => {
      const found = fake.container(fake.findContainer(container));
      return {
        container: found, command: "nginx -g 'daemon off;'", mounts: [{ source: "pgdata", destination: "/data", readOnly: false }, { source: "/srv", destination: "/srv", readOnly: true }], networks: ["shop_default"],
        environment: ["PATH", "SECRET"], memoryLimitBytes: null, cpuLimit: "0.5", journal: ["started", "[error] written to stderr"], journalError: null, ...fake.containerProfiles[found.name],
      };
    },
    inspect_resource: ({ kind, name }) => JSON.stringify([{ kind, name, Env: ["SECRET=hunter2"] }], null, 2),
    run_container_action: ({ container, action }) => {
      const found = fake.findContainer(container);
      // Созданный с `--rm` после остановки удаляет себя.
      if (action === "remove" || (action === "stop" && found.autoRemove)) {
        fake.containers = fake.containers.filter((item) => item !== found);
        return fake.outcome(null);
      }
      if (action === "stop") Object.assign(found, { state: "exited", exitCode: 143, health: null });
      else if (action === "pause") found.state = "paused";
      else Object.assign(found, { state: "running", exitCode: null, startedAt: Math.floor(Date.now() / 1000) });
      return fake.outcome(found);
    },
    create_container: ({ draft }) => {
      if (fake.containers.some((item) => item.name === draft.name)) throw fake.containerFailure("nameTaken", draft.name);
      const created = { name: draft.name || "eager_bell", image: draft.image, ports: draft.ports };
      fake.containers.push(created);
      return fake.outcome(created);
    },
    pull_image: ({ image }) => { const [repository, tag = "latest"] = image.split(":"); fake.images.push({ id: "ccc333", repository, tag, sizeBytes: 1000, createdAt: 1700000000 }); return null; },
    create_container_resource: ({ kind, name }) => {
      const list = kind === "volume" ? fake.volumes : fake.networks;
      if (list.some((item) => item.name === name)) throw fake.containerFailure("nameTaken", name);
      list.push(kind === "volume" ? { name, driver: "local", mountpoint: null, inUse: false } : { id: "1".repeat(64), name, driver: "bridge", scope: "local", builtin: false });
      return null;
    },
    // Как настоящий бэкенд: том, которым пользуются, остаётся, а образ удаляется по имени с меткой.
    remove_container_resource: ({ kind, name }) => {
      if (kind === "volume" && fake.volumes.find((item) => item.name === name)?.inUse) throw fake.containerFailure("inUse", name, `remove ${name}: volume is in use`);
      if (kind === "image") fake.images = fake.images.filter((item) => (item.repository ? `${item.repository}:${item.tag}` : item.id) !== name);
      if (kind === "volume") fake.volumes = fake.volumes.filter((item) => item.name !== name);
      if (kind === "network") fake.networks = fake.networks.filter((item) => item.name !== name);
      return null;
    },
    container_exec: ({ container }) => ({ command: `exec docker exec -it '${fake.findContainer(container).name}' '/bin/sh'`, shell: "/bin/sh" }),
    list_compose_projects: () => structuredClone({ program: fake.compose.program, byName: fake.compose.byName, projects: fake.compose.projects, truncated: false }),
    find_compose_files: () => structuredClone({ folders: fake.compose.folders, roots: fake.compose.roots, truncated: fake.compose.truncated }),
    read_compose_project: ({ target }) => {
      fake.findProject(target);
      const profile = fake.compose.profiles[target.name ?? target.path];
      if (!profile.services) throw profile;
      return structuredClone(profile);
    },
    // Как настоящий бэкенд: то, на что не согласились, останавливает применение, а служба меняется одна.
    run_compose_action: ({ request }) => {
      const { target, action, service, agreed } = request;
      const found = fake.findProject(target);
      const profile = fake.compose.profiles[target.name ?? target.path];
      const { changes } = profile;
      if (["up", "rebuild"].includes(action) && found && [...changes.recreated, ...changes.reduced].some((name) => !agreed.includes(name))) throw fake.composeFailure("changed", found.name, { changes: structuredClone(changes) });
      if (action === "down") { fake.compose.projects = fake.compose.projects.filter((item) => item !== found); return { kind: "gone" }; }
      const name = found?.name ?? target.path.split("/").at(-2);
      const project = found ?? fake.composeProject(name, {}, { directory: `/opt/${name}`, files: [target.path] });
      if (!found) fake.compose.projects.push(project);
      if (action === "up" || action === "rebuild") {
        for (const { name: wanted } of profile.services) if (!project.services.some((item) => item.name === wanted)) project.services.push(...fake.composeProject(name, { [wanted]: [{}] }).services);
        fake.compose.profiles[name] = { ...profile, changes: fake.composeProfile({}).changes };
      }
      for (const item of project.services) {
        if (action === "pull" || (service && item.name !== service)) continue;
        if (action === "scale") item.containers = fake.composeProject(name, { [service]: Array.from({ length: request.replicas }, () => ({})) }).services[0].containers;
        for (const container of item.containers) Object.assign(container, action === "stop" ? { state: "exited", exitCode: 143 } : { state: "running", exitCode: null });
      }
      return { kind: "present", project: structuredClone(project) };
    },
    get_saved_commands: ({ serverId }) => structuredClone(fake.commands.filter((command) => command.serverId === null || command.serverId === serverId)),
    // Как настоящий бэкенд: поля проверяются при сохранении, и отказ называет поле.
    save_saved_command: ({ input }) => {
      const field = !input.name.trim() ? "name" : !input.command.trim() ? "command" : null;
      if (field) throw { kind: "commandFailed", reason: "empty", field, detail: "" };
      const saved = { ...input, id: input.id ?? `c${fake.commands.length + 10}` };
      fake.commands = [...fake.commands.filter(({ id }) => id !== saved.id), saved].sort((left, right) => left.name.localeCompare(right.name));
      return saved;
    },
    delete_saved_command: ({ id }) => { fake.commands = fake.commands.filter((command) => command.id !== id); },
    run_saved_command: ({ serverId, command }) => {
      const name = fake.commands.find((item) => item.command === command)?.name;
      return { outcome: { status: "finished", exitCode: 0, background: 0 }, output: `output of ${command} on ${serverId}\n`, dropped: 0, ...fake.commandRuns[name] };
    },
    get_terminal_command: ({ command, asRoot }) => (asRoot ? `sudo sh -c '${command}'` : command),
    list_file_systems: () => structuredClone(fake.disk.systems),
    measure_folder: ({ folder }) => (fake.disk.measured[folder]?.() ?? fake.measured(folder)),
    get_container_disk_usage: () => structuredClone(fake.disk.containers),
    get_power_state: () => structuredClone(fake.power),
    check_access_after_reboot: () => structuredClone(fake.forecast),
    // Как настоящий бэкенд: занятое не заменяется, а риск без согласия — отказ.
    change_power: ({ request }) => {
      const refuse = (reason, detail = "") => { throw { kind: "powerFailed", reason, detail }; };
      if ((fake.forecast.config.state === "invalid" || fake.forecast.autostart === "no") && !request.accessLossAccepted) refuse("accessAtRisk");
      if (fake.power.plan.state === "planned") refuse("occupied");
      if (request.minutes === null) return { outcome: "started" };
      const word = request.kind === "reboot" ? "reboot" : "poweroff";
      fake.power.plan = { state: "planned", plan: { kind: request.kind, word, atMicros: (fake.power.serverTime + request.minutes * 60) * 1e6, message: "Scheduled by servmgrbox" } };
      return { outcome: "planned", state: structuredClone(fake.power) };
    },
    cancel_power: ({ plan }) => {
      if (fake.power.plan.plan?.atMicros !== plan.atMicros) throw { kind: "powerFailed", reason: "changed", detail: "" };
      fake.power.plan = { state: "nothing" };
      return structuredClone(fake.power);
    },
    probe_boot: () => structuredClone(fake.power.boot),
    get_cleanup_sizes: () => structuredClone(fake.cleanup),
    run_cleanup: ({ job }) => {
      if (job.kind === "containers") {
        fake.cleanup.containers = { program: "docker", images: 0, buildCache: "0B" };
        return { outcome: "containers", imagesRemoved: 2, imagesFreed: "12.5MB", cacheFreed: "49.15kB", problem: "" };
      }
      const key = job.kind === "journal" ? "journalBytes" : "packagesBytes";
      const beforeBytes = fake.cleanup[key];
      fake.cleanup[key] = job.kind === "journal" ? Math.min(beforeBytes, job.keepMegabytes * 1024 ** 2) : 0;
      return { outcome: "measured", beforeBytes, afterBytes: fake.cleanup[key] };
    },
    read_problem_signals: ({ serverId, part }) => {
      if (fake.silent.has(serverId)) throw structuredClone(fake.silence);
      const own = fake.signals[serverId]?.[part];
      if (part === "containers") return structuredClone({ part, ...(own ?? { status: "known", troubled: [], complete: true }) });
      if (part === "updates") return structuredClone({ part, ...(own ?? { manager: "apt", managerName: "apt", now: 1798200000, reboot: { state: "notNeeded", running: "6.1.0-9-amd64" }, updates: { answer: "known", fixes: [], others: 0, listsUpdatedAt: 1798195328, sourceChangedAt: 1798190000, detail: "" } }) });
      const memory = { usedBytes: 3 * 1024 ** 3, freeBytes: 5 * 1024 ** 3, totalBytes: 8 * 1024 ** 3, percent: 37.5 };
      return structuredClone({ part, memory, load: 0.5, cores: 4, uptimeSeconds: 90000, disks: [fileSystem("/", "/dev/sda2", 18, 22)], services: { status: "known", names: [] }, ...own });
    },
    get_server_summaries: () => structuredClone(fake.summaries),
    get_inventory: () => structuredClone(fake.inventory),
    // Как настоящий бэкенд: неудача оставляет прежние сведения с их временем.
    read_inventory_part: ({ serverId, part, asRoot }) => {
      const answer = (asRoot && fake.inventoryAsRoot[part]) || fake.inventoryAnswers[serverId]?.[part] || { content: { part, ...fake.emptyInventory[part] } };
      const before = fake.inventory.find((item) => item.serverId === serverId && item.part === part) ?? { serverId, part, readAt: null, asRoot: false, complete: true, content: null };
      const record = answer.gap
        ? { ...before, failure: { at: Date.now(), gap: answer.gap, detail: answer.detail ?? "" } }
        : { serverId, part, readAt: Date.now(), asRoot, complete: answer.complete ?? true, content: answer.content, failure: null };
      fake.inventory = [...fake.inventory.filter((item) => item.serverId !== serverId || item.part !== part), record];
      return structuredClone(record);
    },
    get_server_visits: () => structuredClone(fake.visits),
    // Как настоящий бэкенд: хранилище нужно, только если к кому-то входят с сохранённым секретом.
    plan_visits: ({ secrets }) => fake.servers.map((server) => {
      const way = [server];
      while (way.at(-1).jumpHostId) way.push(fake.servers.find(({ id }) => id === way.at(-1).jumpHostId));
      const open = fake.openServers.has(server.id);
      const rejectedBy = open ? null : way.find(({ id }) => fake.rejectedVisits[id])?.id ?? null;
      if (secrets && fake.locked && !open && !rejectedBy && way.some(({ authMethod }) => authMethod !== "agent")) throw { kind: "masterPasswordRequired", message: "Unlock the credential vault" };
      return { serverId: server.id, way: way.map(({ id }) => id), open, agent: !open && way.some(({ authMethod }) => authMethod === "agent"), rejectedBy };
    }),
    visit_server: async ({ serverId }) => {
      fake.visiting += 1;
      fake.widestVisits = Math.max(fake.widestVisits, fake.visiting);
      await new Promise((resolve) => setTimeout(resolve, fake.visitMs));
      fake.visiting -= 1;
      const answer = fake.visitAnswers[serverId] ?? { outcome: "read" };
      fake.visits = fake.visits.filter((visit) => visit.serverId !== serverId);
      if (answer.outcome !== "read") {
        fake.visits.push({ serverId, at: Date.now(), outcome: answer });
        return structuredClone(answer);
      }
      const records = ["system", "sites", "containers", "services", "ports"].map((part) => {
        const gap = answer.gaps?.[part];
        return { serverId, part, readAt: gap ? null : Date.now(), asRoot: false, complete: true, content: gap ? null : { part, ...fake.emptyInventory[part] }, failure: gap ? { at: Date.now(), gap, detail: "" } : null };
      });
      fake.inventory = [...fake.inventory.filter((item) => item.serverId !== serverId), ...records];
      return structuredClone({ outcome: "read", records });
    },
    // Как настоящий бэкенд: сводка с прежнего адреса не записывается.
    save_server_summary: ({ serverId, address, summary }) => {
      const server = fake.servers.find(({ id }) => id === serverId);
      if (!server || server.host !== address.host || server.port !== address.port || (server.jumpHostId ?? null) !== address.jumpHostId) return null;
      fake.summaries = [...fake.summaries.filter((item) => item.serverId !== serverId), { serverId, summary: structuredClone(summary) }];
      return null;
    },
    get_server_messages: () => structuredClone(fake.messages),
    // Как настоящий бэкенд: сообщение с прежнего адреса не записывается, а стёртое изменением не возвращается.
    add_server_message: ({ message, address }) => {
      const server = fake.servers.find(({ id }) => id === message.serverId);
      if (message.serverId !== null && (!server || server.host !== address?.host || server.port !== address.port || (server.jumpHostId ?? null) !== address.jumpHostId)) return null;
      fake.messages = [...fake.messages.filter(({ id }) => id !== message.id), structuredClone(message)];
      return null;
    },
    change_server_message: ({ message }) => {
      fake.messages = fake.messages.map((item) => (item.id === message.id ? structuredClone(message) : item));
      return null;
    },
    clear_server_messages: () => { fake.messages = []; return null; },
    set_watch_pulse: ({ active }) => { fake.pulse = active; return null; },
    get_hidden_problems: () => structuredClone(fake.hiddenProblems),
    set_hidden_problem: ({ serverId, problem, level }) => {
      fake.hiddenProblems = fake.hiddenProblems.filter((item) => item.serverId !== serverId || item.problem !== problem);
      if (level) fake.hiddenProblems.push({ serverId, problem, level });
      return null;
    },
    get_security_state: () => structuredClone(fake.security),
    get_outdated_programs: () => structuredClone(fake.outdated),
    // Как настоящий бэкенд: записанное действует, только если его не отменяет другой файл.
    set_auto_updates: ({ enabled }) => {
      const auto = fake.security.autoUpdates;
      if (!fake.autoOverride) {
        auto.switchedOn = enabled;
        auto.problems = auto.problems.filter(({ kind }) => kind !== "switchedOff");
        if (!enabled) auto.problems.unshift({ kind: "switchedOff" });
      }
      return { status: "read", autoUpdates: structuredClone(auto), overriddenBy: fake.autoOverride };
    },
    start_terminal: () => null,
    close_terminal: () => null,
    get_terminal_job: ({ sessionId }) => structuredClone(fake.terminalJobs[sessionId] ?? fake.terminalJob),
    // Как настоящий бэкенд: строки приходят событиями, а чего показать нельзя — отказ с причиной.
    start_log_stream: ({ request: { sessionId, log } }) => {
      const { kind } = log.source;
      const origin = kind === "file" ? { kind: "file", path: log.source.path } : { kind: kind === "container" || kind === "compose" ? "program" : fake.logs.system };
      fake.logs.session = sessionId;
      setTimeout(() => { fake.emit("log-stream-output", { sessionId, text: fake.logs.text, dropped: 0 }); }, 0);
      return { origin, partial: fake.logs.partial && origin.kind === "journal" };
    },
    close_log_stream: () => null,
    log_stream_shown: () => null,
    get_log_files: () => structuredClone(fake.logs.files),
    terminal_input: () => null,
    terminal_resize: () => null,
    terminal_seen: () => null,
    list_cron_jobs: () => structuredClone(fake.cron),
    // Как настоящий бэкенд: строка с новым содержимым получает новый идентификатор, а прежний ничего не находит.
    save_cron_job: ({ input }) => {
      const { jobs } = fake.cron;
      const index = jobs.findIndex((job) => job.id === input.id);
      if (input.id !== null && index < 0) return { status: "gone" };
      const job = fake.cronJob(input.command, input.schedule, { enabled: input.enabled, ...(input.enabled ? {} : { run: { kind: "disabled" } }) });
      if (index < 0) jobs.push(job);
      else jobs[index] = job;
      return { status: "done" };
    },
    run_cron_action: ({ id, action }) => {
      const { jobs } = fake.cron;
      const index = jobs.findIndex((job) => job.id === id);
      if (index < 0) return { status: "gone" };
      const { command, schedule } = jobs[index];
      if (action === "delete") jobs.splice(index, 1);
      else jobs[index] = fake.cronJob(command, schedule, action === "enable" ? {} : { enabled: false, run: { kind: "disabled" } });
      return { status: "done" };
    },
    // Правила расписаний живут в бэкенде; здесь только то, что набирают сценарии.
    forecast_cron_schedule: ({ schedule }) => {
      const known = {
        "0 * * * *": { summary: { kind: "hourly", minute: 0 }, runs: ["2026-12-24T13:00:00+03:00", "2026-12-24T14:00:00+03:00", "2026-12-24T15:00:00+03:00"] },
        "30 6 * * 1": { summary: { kind: "weekly", days: [1], times: [390] }, runs: ["2026-12-28T06:30:00+03:00", "2027-01-04T06:30:00+03:00", "2027-01-11T06:30:00+03:00"] },
        "0 9 * * 1-5": { summary: { kind: "weekly", days: [1, 2, 3, 4, 5], times: [540] }, runs: ["2026-12-25T09:00:00+03:00", "2026-12-28T09:00:00+03:00", "2026-12-29T09:00:00+03:00"] },
        "@reboot": { summary: { kind: "atStart" }, run: { kind: "atStart" }, runs: [] },
        "0 0 31 2 *": { summary: { kind: "custom" }, run: { kind: "never" }, runs: [] },
      };
      if (schedule === "5/15 * * * *") throw { kind: "cronFailed", reason: "field", target: "5/15", detail: "", field: "minute", hint: { kind: "stepNeedsRange", suggestion: "5-59/15" } };
      if (schedule.trim().split(/\s+/).length !== 5 && !known[schedule]) throw { kind: "cronFailed", reason: "fieldCount", target: "", detail: "", field: null, hint: null };
      const { summary, runs, run } = known[schedule] ?? { summary: { kind: "custom" }, runs: ["2026-12-25T03:00:00+03:00"] };
      return { summary, runs, run: run ?? { kind: "next", at: runs[0] } };
    },
    // Как настоящий бэкенд: занятое имя не заменяется, пока об этом не попросили.
    upload_path: ({ localPath, remotePath, overwrite }) => {
      const target = `${remotePath === "/" ? "" : remotePath}/${localPath.split(/[\\/]/).pop()}`;
      if (!overwrite && fake.exists(target)) throw { kind: "uploadConflict", message: "1 remote file already exists", paths: [target], count: 1 };
      return null;
    },
    list_processes: ({ twice }) => structuredClone({ ...fake.processes, earlierUptimeSeconds: twice ? fake.processes.uptimeSeconds - 0.5 : null }),
    read_process: ({ pid, startedTicks }) => {
      if (!fake.processes.processes.some((one) => one.pid === pid && one.startedTicks === startedTicks)) throw { kind: "processFailed", reason: "gone", detail: "" };
      return structuredClone(fake.processDetails[pid] ?? { command: null, folder: null, program: null, unit: null, container: null });
    },
    signal_process: ({ pid, startedTicks }) => {
      const { processes } = fake.processes;
      if (!processes.some((one) => one.pid === pid && one.startedTicks === startedTicks)) throw { kind: "processFailed", reason: "gone", detail: "" };
      fake.processes.processes = processes.filter((one) => one.pid !== pid);
      return "ended";
    },
    get_tunnels: ({ serverId }) => structuredClone(fake.tunnels.filter((tunnel) => tunnel.serverId === serverId)),
    get_tunnel_states: ({ serverId }) => structuredClone(Object.values(fake.tunnelStates).filter((report) => report.serverId === serverId)),
    // Как настоящий бэкенд: поля проверяются при сохранении, и отказ называет поле.
    save_tunnel: ({ input }) => {
      const refuse = (reason, field) => { throw { kind: "tunnelFailed", ...fake.tunnelFailure(reason, { field }) }; };
      if (!input.name.trim()) refuse("empty", "name");
      if (!input.bindPort) refuse("badPort", "bindPort");
      if (input.kind === "socks" && !["localhost", "127.0.0.1", "::1"].includes(input.bindHost)) refuse("notLoopback", "bindHost");
      if (input.kind !== "socks" && !input.targetHost) refuse("empty", "targetHost");
      if (input.kind !== "socks" && !input.targetPort) refuse("badPort", "targetPort");
      const saved = { ...input, id: input.id ?? `t${fake.tunnels.length + 10}`, ...(input.kind === "socks" ? { targetHost: "", targetPort: 0 } : {}) };
      fake.tunnels = [...fake.tunnels.filter(({ id }) => id !== saved.id), saved].sort((left, right) => left.name.localeCompare(right.name));
      return saved;
    },
    delete_tunnel: ({ id }) => { fake.tunnels = fake.tunnels.filter((tunnel) => tunnel.id !== id); delete fake.tunnelStates[id]; },
    start_tunnel: ({ id }) => {
      const { name } = fake.tunnels.find((tunnel) => tunnel.id === id);
      return fake.setTunnel(id, fake.tunnelOutcomes[name] ?? fake.runningTunnel());
    },
    stop_tunnel: ({ id }) => { fake.setTunnel(id, { status: "stopped" }); },
    read_sockets: () => structuredClone(fake.sockets),
    read_socket_owners: () => structuredClone(fake.socketOwners),
    read_packages: () => structuredClone(fake.packages),
    search_packages: ({ query }) => ({ packages: fake.repository.filter(({ name }) => name.includes(query)), more: false }),
    read_package: ({ name }) => ({ version: "1.0", description: `All about ${name}`, homepage: `https://example.com/${name}`, installedBytes: 1048576, depends: ["libc6"] }),
    // Как настоящий бэкенд: занятый менеджер и доступ к серверу проверяются до плана.
    plan_package_change: ({ change }) => {
      const { work } = fake.packages;
      if (work.status === "busy") throw fake.packageFailure("busy", work.program ? [work.program] : []);
      const plan = fake.packagePlan(change);
      if (plan.removals.some(({ name }) => name === "openssh-server")) throw fake.packageFailure("protected", ["openssh-server"]);
      return plan;
    },
    // Как настоящий бэкенд: другой план останавливает изменение.
    run_package_change: ({ change, lines }) => {
      const plan = fake.packagePlan(change);
      if (plan.lines.join() !== lines.join()) throw fake.packageFailure("changed", [change.name ?? ""]);
      fake.applyPlan(plan);
      if (change.kind === "finish") Object.assign(fake.packages, { interrupted: false, unfinished: [] });
      return { status: "done", newSettings: [] };
    },
    check_package_change: ({ plan }) => {
      const names = new Set(fake.packages.packages.map(({ name }) => name));
      const remaining = plan.installs.map(({ name }) => name).filter((name) => !names.has(name));
      return remaining.length ? { status: "partly", remaining, detail: "", newSettings: null } : { status: "done", newSettings: null };
    },
    refresh_package_lists: () => { Object.assign(fake.packages, { upgradesKnown: true, detail: "", listsUpdatedAt: 1798200000 }); return { complete: true, detail: "" }; },
    read_accounts: () => structuredClone({ ...fake.accounts, users: fake.accounts.users.map((user) => ({ ...user, protection: user.uid === 0 ? "root" : user.name === fake.accounts.active ? "active" : null })) }),
    read_account_logins: () => {
      if (fake.loginsGap) return structuredClone(fake.loginsGap);
      return { status: "read", logins: fake.accounts.users.map(({ name }) => ({ name, state: "open", passwordLocked: false, expired: false, expiresOn: null, ...fake.logins[name] })) };
    },
    check_new_account: ({ input }) => {
      if (!/^[A-Za-z_][\w.-]*$/u.test(input.name)) throw fake.accountFailure("badName", input.name);
      if (input.home && !input.home.startsWith("/")) throw fake.accountFailure("badHome", input.home);
      return null;
    },
    create_account: ({ input }) => {
      const { users } = fake.accounts;
      if (users.some((user) => user.name === input.name)) throw fake.accountFailure("nameTaken", input.name);
      if (input.home === "/srv") throw fake.accountFailure("homeExists", input.home);
      users.push(fake.user(input.name, 1100 + users.length, { supplementaryGroups: input.groups }));
      fake.logins[input.name] = { state: input.password === null ? "keyOnly" : "open" };
      return { status: "done" };
    },
    plan_account_removal: ({ name }) => {
      const { uid, home } = fake.accounts.users.find((user) => user.name === name);
      return { name, uid, home, homeKept: null, homeSharedWith: null, crontab: false, ...fake.removal[name] };
    },
    remove_account: ({ name }) => { fake.accounts.users = fake.accounts.users.filter((user) => user.name !== name); return { status: "done" }; },
    set_account_lock: ({ name, locked }) => { fake.logins[name] = { state: locked ? "locked" : "open", passwordLocked: locked }; return { status: "done" }; },
    set_account_password: ({ name, acceptOwnPassword }) => {
      if (name === fake.accounts.active && !acceptOwnPassword) return { status: "ownPassword" };
      return { status: fake.logins[name]?.passwordLocked ? "stillClosed" : "done" };
    },
    set_account_shell: ({ name, shell }) => {
      if (!fake.accounts.shells.includes(shell)) throw fake.accountFailure("shellMissing", shell);
      fake.accounts.users.find((user) => user.name === name).shell = shell;
      return { status: "done" };
    },
    change_account_groups: ({ name, groups, acceptAdminLoss }) => {
      const user = fake.accounts.users.find((item) => item.name === name);
      const lost = user.supplementaryGroups.filter((group) => ["sudo", "ops"].includes(group) && !groups.includes(group));
      if (name === fake.accounts.active && lost.length && !acceptAdminLoss) return { status: "adminAccessAtRisk", groups: lost };
      user.supplementaryGroups = groups;
      return { status: "done" };
    },
    create_account_group: ({ name }) => {
      if (fake.accounts.groups.some((group) => group.name === name)) throw fake.accountFailure("nameTaken", name);
      fake.accounts.groups.push(fake.group(name, 1200));
      return { status: "done" };
    },
    delete_account_group: ({ name }) => { fake.accounts.groups = fake.accounts.groups.filter((group) => group.name !== name); return { status: "done" }; },
    accept_host_key: () => null,
    replace_host_key: () => null,
    read_firewall: () => fake.firewallState(),
    firewall_enable_plan: () => {
      const { provider, sshPort } = fake.firewall;
      const ruleExists = fake.openingSsh().length > 0;
      return { provider, sshPort, sshPortSource: "connection", ruleExists, ruleToAdd: ruleExists ? null : `ufw allow ${sshPort}/tcp`, rollbackSeconds: 90 };
    },
    enable_firewall: () => {
      const { firewall } = fake;
      if (!fake.openingSsh().length) firewall.rules.push(fake.rule(`allow ${firewall.sshPort}/tcp`));
      firewall.enabled = true;
      return { status: "done" };
    },
    disable_firewall: () => { fake.firewall.enabled = false; return { status: "done" }; },
    // Местная проверка: настоящий бэкенд разбирает адрес и обнуляет биты узла.
    check_firewall_rule: ({ rule }) => {
      if (rule.port < 1 || rule.port > 65535) throw fake.firewallFailure("badPort");
      if (rule.source !== null && !/^[\d.]+(?:\/\d+)?$/u.test(rule.source)) throw fake.firewallFailure("badSource");
      return { source: rule.source === "10.1.2.3/8" ? "10.0.0.0/8" : rule.source };
    },
    // Как настоящий бэкенд: повтор не добавляется, порт SSH требует согласия, запрет встаёт первым.
    add_firewall_rule: ({ rule, acceptSshRisk }) => {
      const { firewall } = fake;
      const { effect, port, protocol, source } = rule;
      const id = source ? `${effect} from ${source} to any port ${port} proto ${protocol}` : `${effect} ${port}/${protocol}`;
      if (firewall.rules.some((known) => known.id === id)) return { status: "alreadyPresent", id };
      if (effect === "deny" && protocol === "tcp" && port === firewall.sshPort && !acceptSshRisk) return { status: "needsConsent", sshPort: port };
      const added = fake.rule(id, { ports: String(port), protocol, source });
      firewall.rules = effect === "deny" ? [added, ...firewall.rules] : [...firewall.rules, added];
      return { status: "done", id, shadowed: false };
    },
    remove_firewall_rule: ({ id, acceptSshRisk }) => {
      const { firewall } = fake;
      const rule = firewall.rules.find((known) => known.id === id);
      if (!rule) throw fake.firewallFailure("changed", { target: id });
      const last = rule.opensSsh && fake.openingSsh().length === 1 && firewall.unlisted !== "allow";
      if ((last || !rule.parsed) && !acceptSshRisk) return { status: "needsConsent", sshPort: firewall.sshPort };
      firewall.rules = firewall.rules.filter((known) => known !== rule);
      return { status: "done", id: null, shadowed: false };
    },
  };

  window.__TAURI_INTERNALS__ = {
    metadata: { currentWindow: { label: "main" }, currentWebview: { windowLabel: "main", label: "main" } },
    transformCallback: (callback) => { const id = Math.floor(Math.random() * 1e9); window[`_${id}`] = callback; return id; },
    unregisterCallback: () => undefined,
    convertFileSrc: (path) => path,
    invoke: async (command, args) => {
      fake.calls.push({ command, args });
      if (command === "plugin:event|listen" && fake.failListen === args.event) { fake.failListen = null; throw "event.listen not allowed"; }
      // Как в Tauri: у события сколько угодно подписчиков, и отписавшийся его больше не получает.
      if (command === "plugin:event|listen") { (fake.listeners[args.event] ??= new Map()).set(args.handler, window[`_${args.handler}`]); return args.handler; }
      if (command === "plugin:event|unlisten") { fake.listeners[args.event]?.delete(args.eventId); return null; }
      // Окно выбора файлов: сценарий заранее говорит, что «выбрал пользователь».
      if (command === "plugin:dialog|open" && fake.picked) return fake.picked;
      if (command === "plugin:dialog|save") return fake.saveTarget;
      if (command === "plugin:window|is_fullscreen") return fake.fullscreen;
      if (command.startsWith("plugin:clipboard-manager|")) {
        if (fake.clipboard.refused) throw "the clipboard is not available";
        if (command.endsWith("|read_text")) return fake.clipboard.text;
        fake.clipboard.text = args.text;
        return null;
      }
      if (command.startsWith("plugin:")) return command.includes("listen") ? 1 : null;
      if (fake.held[command]) await fake.held[command].gate;
      // Ответ приходит не в том же тике, что и вызов: так сценарий видит операцию в строке, как при настоящем бэкенде.
      fake.running += 1;
      try {
        await new Promise((resolve) => setTimeout(resolve, 0));
        if (fake.locked && args?.operationId) throw { kind: "masterPasswordRequired", message: "Unlock the credential vault" };
        if (fake.next[command]) { const once = fake.next[command]; delete fake.next[command]; return once(args ?? {}); }
        if (!handlers[command]) { fake.unmocked.push(command); throw { kind: "message", message: `unmocked command ${command}` }; }
        return handlers[command](args ?? {});
      } finally {
        fake.running -= 1;
      }
    },
  };
  window.__TAURI_EVENT_PLUGIN_INTERNALS__ = { unregisterListener: () => undefined };
})();
