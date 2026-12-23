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
  const fake = {
    /** Все вызовы команд по порядку. */
    calls: [],
    /** Команды, для которых нет обработчика: сценарий считает это ошибкой. */
    unmocked: [],
    files: { "/etc/app.conf": { content: "port=80\n", sha: "sha-1", lineEnding: "lf" } },
    keys: [],
    cron: [],
    /** Сохранённые команды. */
    commands: [],
    /** Что вернёт окно выбора файлов; `null` — пользователь закрыл окно. */
    picked: null,
    /** Файрвол «сервера» и порт, на который пришло SSH-соединение. */
    firewall: { provider: "ufw", enabled: false, rules: [], sshPort: 22 },
    /** Учётные записи «сервера»; `active` — пользователь соединения, `kept` — почему нельзя стереть его каталог. */
    accounts: { active: "root", users: [], groups: [] },
    /** Что каркас сохранил в «базе»: вкладки и настройки вида. */
    workspace: { tabs: [], activeServerId: null },
    settings: { language: "en", theme: "light", scale: 100, sidebarCollapsed: false, expandedGroups: ["system", "storage", "container-platform", "network", "access"] },
    /** Ошибка, с которой «запустилось» приложение. */
    startupError: null,
    /** Хранилище паролей заперто: команды к серверам отвечают просьбой о мастер-пароле. */
    locked: false,
    /** Команды, которые сейчас выполняются; задержанные сценарием не считаются. */
    running: 0,
    /** Событие Tauri, ближайшая подписка на которое завершится ошибкой. */
    failListen: null,
    /** Сохранённые серверы. */
    servers: ["Test", "Other"].map((name, index) => ({ id: `s${index + 1}`, name, host: "localhost", username: "root", port: 2221 + index, authMethod: "password", tags: [], notes: "", favorite: false, createdAt: now, updatedAt: now })),
    /** Возможности «сервера»: они приходят с подключением. */
    capabilities: { distro: "Debian", packageManager: "apt-get", initSystem: "systemd", systemd: true, docker: true, podman: false, sudo: true, networkTool: "ss", journalctl: true, logread: false, cron: true, architecture: "x86_64", coreutilsVariant: "gnu", root: true },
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
        { mount: "/boot", filesystem: "/dev/sda1", usedBytes: 200 * 1024 ** 2, availableBytes: 300 * 1024 ** 2, totalBytes: 500 * 1024 ** 2, percent: 40 },
        { mount: "/", filesystem: "/dev/sda2", usedBytes: 18 * 1024 ** 3, availableBytes: 22 * 1024 ** 3, totalBytes: 40 * 1024 ** 3, percent: 45 },
        { mount: "/data", filesystem: "/dev/sdb1", usedBytes: 95 * 1024 ** 3, availableBytes: 5 * 1024 ** 3, totalBytes: 100 * 1024 ** 3, percent: 95 },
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
    /** Обработчики событий Tauri, на которые подписался интерфейс. */
    listeners: {},
  };
  window.__fake = fake;

  /**
   * Начальные состояния для отдельного кадра: их задаёт адрес страницы
   * (`?seed=restored`). Так проверяется то, что бывает только при запуске.
   */
  const seeds = {
    /** Две вкладки прошлого запуска, выбрана вторая. */
    restored: () => { fake.workspace = { tabs: [{ serverId: "s1", section: "services" }, { serverId: "s2", section: "files" }], activeServerId: "s2" }; fake.settings.language = "ru"; },
    /** База, которую обновила более новая версия. */
    tooNew: () => { fake.startupError = { kind: "databaseTooNew", path: "/data/servmgrbox.sqlite3" }; },
    /** Единственная вкладка прошлого запуска стоит на терминале. */
    terminal: () => { fake.workspace = { tabs: [{ serverId: "s1", section: "terminal" }], activeServerId: "s1" }; },
    /** Старым экранам не удалось подписаться на события бэкенда. */
    noEvents: () => { fake.failListen = "log-stream-output"; },
    /** Сервер без systemd и контейнеров. */
    bare: () => { Object.assign(fake.capabilities, { systemd: false, docker: false, podman: false, packageManager: "apk" }); },
    /** Две вкладки прошлого запуска стоят на обзоре. */
    overview: () => { fake.workspace = { tabs: [{ serverId: "s1", section: "overview" }, { serverId: "s2", section: "overview" }], activeServerId: "s1" }; },
    /** Тот же сервер, а вкладка прошлого запуска стоит не на обзоре. */
    bareFiles: () => { seeds.bare(); fake.workspace = { tabs: [{ serverId: "s1", section: "files" }], activeServerId: "s1" }; },
  };
  seeds[new URLSearchParams(location.search).get("seed")]?.();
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
  fake.emit = (event, payload) => fake.listeners[event]?.({ event, id: 1, payload });
  /** Сколько команд выполняется. Ноль значит, что интерфейс дождался всех ответов, кроме задержанных сценарием. */
  fake.busy = () => fake.running;
  /**
   * Сбой подключения в том виде, в каком его отдаёт бэкенд: шаг назван кодом,
   * сообщение сервера лежит рядом.
   */
  fake.connectionFailure = (step, serverId, detail, target = null) => {
    const server = fake.servers.find((item) => item.id === serverId);
    return { kind: "connectionFailed", step, server: server.name, host: server.host, port: server.port, detail, target, message: `Could not connect to ${server.host}: ${detail}` };
  };
  /** Аргументы всех вызовов команды. */
  fake.argsOf = (command) => fake.calls.filter((call) => call.command === command).map((call) => call.args);

  /** Карточка обзора с возможностями сервера; остальные карточки сценариям не нужны. */
  const profileCard = (serverId) => ({ kind: "profile", summary: { serverId, architecture: "x86_64", hostname: "test", os: "Debian 12", kernel: "6.1", capabilities: fake.capabilities, connectedAt: now } });

  const handlers = {
    get_startup_error: () => fake.startupError,
    set_quit_label: () => null,
    get_workspace: () => structuredClone(fake.workspace),
    save_workspace: ({ workspace }) => { fake.workspace = structuredClone(workspace); return null; },
    get_settings: () => structuredClone(fake.settings),
    save_settings: ({ settings }) => { fake.settings = structuredClone(settings); return null; },
    get_state: () => ({ version: 1, sshKeys: [], sshConfigEntries: [], servers: structuredClone(fake.servers) }),
    // Как настоящий бэкенд: изменённый сервер теряет подключение.
    save_server: ({ draft }) => {
      const known = fake.servers.find((server) => server.id === draft.id);
      const server = { ...(known ?? { id: `s${fake.servers.length + 1}`, createdAt: now }), ...draft, updatedAt: now };
      if (known) Object.assign(known, server);
      else fake.servers.push(server);
      return { server: structuredClone(server), invalidatedServerIds: known ? [server.id] : [] };
    },
    get_credential_status: () => ({ configured: true, unlocked: !fake.locked }),
    unlock_credentials: () => { fake.locked = false; return { configured: true, unlocked: true }; },
    connect_server: ({ serverId }) => ({ serverId, connectedAt: now, capabilities: structuredClone(fake.capabilities) }),
    disconnect_server: () => null,
    cancel_operation: () => null,
    get_dashboard: ({ serverId }) => [profileCard(serverId)],
    // Между двумя чтениями процессор занят на пятую часть времени.
    get_overview: ({ serverId }) => {
      const ticks = (fake.ticks[serverId] ??= { busy: 1000, total: 10000 });
      ticks.busy += 100;
      ticks.total += 500;
      const overview = structuredClone({ ...fake.overview, ...(fake.overviewOf[serverId] ?? {}) });
      return { serverId, collectedAt: now, hostname: `host-${serverId}`, ...overview, cpu: overview.cpu && { ticks: { ...ticks }, ...overview.cpu } };
    },
    list_remote_files: () => ({ hasMore: false, items: Object.keys(fake.files).map((path) => ({ name: path.split("/").pop(), path, kind: "file", sizeBytes: fake.files[path].content.length, hidden: false, permissions: "rw-r--r--" })) }),
    read_remote_file: ({ path }) => { const file = fake.files[path]; return { content: file.content, sha256: file.sha, lineEnding: file.lineEnding }; },
    write_remote_file: ({ path, content, expectedSha256 }) => {
      const current = fake.files[path]?.sha ?? null;
      if (expectedSha256 !== current) return { status: "changed", current };
      const sha = `sha-${++shaCounter}`;
      fake.files[path] = { content, sha, lineEnding: "lf" };
      return { status: "saved", sha256: sha, inPlace: false };
    },
    get_authorized_keys: () => fake.keys.map((key) => ({ ...key })),
    authorized_key_action: ({ action, key, id, confirmLast }) => {
      if (action === "add") {
        if (fake.keys.some((item) => item.key === key)) return { status: "alreadyPresent" };
        fake.keys.push({ id: `k${fake.keys.length + 100}`, kind: key.split(" ")[0], fingerprint: "SHA256:NEW", comment: "", key });
        return { status: "done" };
      }
      const index = fake.keys.findIndex((item) => item.id === id);
      if (index < 0) return { status: "notFound" };
      if (fake.keys.length === 1 && !confirmLast) return { status: "lastKey" };
      fake.keys.splice(index, 1);
      return { status: "done" };
    },
    get_services: () => ({ hasMore: false, items: [] }),
    get_saved_commands: () => structuredClone(fake.commands),
    run_saved_command: ({ serverId, command }) => ({ serverId, serverName: fake.servers.find((server) => server.id === serverId)?.name ?? "", stdout: `output of ${command} on ${serverId}`, stderr: "", exitCode: 0 }),
    get_disk_snapshot: () => ({ mounts: [], largestFiles: [{ path: "/var/lib/big.img", sizeBytes: 1024, modifiedAt: null }], largestDirs: [], dockerUsage: null, scanWarnings: [] }),
    start_terminal: ({ request }) => ({ sessionId: request.sessionId }),
    close_terminal: () => null,
    terminal_input: () => null,
    terminal_resize: () => null,
    get_cron_jobs: () => fake.cron.map((job) => ({ ...job })),
    save_cron_job: () => ({ status: "done" }),
    cron_action: () => ({ status: "done" }),
    remote_file_action: ({ action, path }) => { if (action === "delete") delete fake.files[path]; return null; },
    upload_path: ({ localPath }) => ({ transferId: "t1", direction: "upload", path: localPath, completedBytes: 1, totalBytes: 1, completedFiles: 1, totalFiles: 1, done: true }),
    get_accounts: () => structuredClone({ users: fake.accounts.users, groups: fake.accounts.groups }),
    account_delete_plan: ({ name }) => { const user = fake.accounts.users.find((item) => item.name === name); return { name, uid: user.uid, home: user.home, system: user.system, homeKeptBecause: user.kept ?? null }; },
    delete_account: ({ plan }) => { fake.accounts.users = fake.accounts.users.filter((user) => user.name !== plan.name); return { status: "done" }; },
    set_account_groups: ({ name, groups, confirmAdminLoss }) => {
      const user = fake.accounts.users.find((item) => item.name === name);
      if (name === fake.accounts.active && user.supplementaryGroups.includes("sudo") && !groups.includes("sudo") && !confirmAdminLoss) return { status: "adminAccessAtRisk", groups: ["sudo"] };
      user.supplementaryGroups = groups; user.groups = [name, ...groups];
      return { status: "done" };
    },
    account_action: () => ({ status: "done" }),
    accept_host_key: () => null,
    replace_host_key: () => null,
    get_firewall: () => ({ provider: fake.firewall.provider, enabled: fake.firewall.enabled, rules: [...fake.firewall.rules] }),
    firewall_enable_plan: () => ({ provider: fake.firewall.provider, sshPort: fake.firewall.sshPort, sshPortSource: "connection", ruleExists: false, ruleToAdd: `ufw allow ${fake.firewall.sshPort}/tcp`, rollbackSeconds: 90 }),
    firewall_action: ({ action, port, protocol, confirmSshPort }) => {
      if (action === "enable") { fake.firewall.enabled = true; return { status: "done" }; }
      if (action === "disable") { fake.firewall.enabled = false; return { status: "done" }; }
      if (action === "deny" && protocol === "tcp" && port === fake.firewall.sshPort && !confirmSshPort) return { status: "sshPortAtRisk", port };
      fake.firewall.rules.push(`${port}/${protocol} ${action.toUpperCase()}`);
      return { status: "done" };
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
      if (command === "plugin:event|listen") { fake.listeners[args.event] = window[`_${args.handler}`]; return args.handler; }
      // Окно выбора файлов: сценарий заранее говорит, что «выбрал пользователь».
      if (command === "plugin:dialog|open" && fake.picked) return fake.picked;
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
