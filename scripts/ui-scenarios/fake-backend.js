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
    /** Файрвол «сервера» и порт, на который пришло SSH-соединение. */
    firewall: { provider: "ufw", enabled: false, rules: [], sshPort: 22 },
    /** Учётные записи «сервера»; `active` — пользователь соединения, `kept` — почему нельзя стереть его каталог. */
    accounts: { active: "root", users: [], groups: [] },
    next: {},
    held: {},
    /** Обработчики событий Tauri, на которые подписался интерфейс. */
    listeners: {},
  };
  window.__fake = fake;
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
  /** Аргументы всех вызовов команды. */
  fake.argsOf = (command) => fake.calls.filter((call) => call.command === command).map((call) => call.args);

  const handlers = {
    get_state: () => ({ version: 1, sshKeys: [], sshConfigEntries: [], servers: [{ id: "s1", name: "Test", host: "localhost", username: "root", port: 2221, authMethod: "password", tags: [], notes: "", favorite: false, createdAt: now, updatedAt: now }, { id: "s2", name: "Other", host: "localhost", username: "root", port: 2222, authMethod: "password", tags: [], notes: "", favorite: false, createdAt: now, updatedAt: now }] }),
    get_credential_status: () => ({ configured: true, unlocked: true }),
    connect_server: ({ serverId }) => ({ serverId, connectedAt: now }),
    disconnect_server: () => null,
    cancel_operation: () => null,
    get_dashboard: () => [],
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
      if (command === "plugin:event|listen") { fake.listeners[args.event] = window[`_${args.handler}`]; return args.handler; }
      if (command.startsWith("plugin:")) return command.includes("listen") ? 1 : null;
      if (fake.held[command]) await fake.held[command].gate;
      if (fake.next[command]) { const once = fake.next[command]; delete fake.next[command]; return once(args ?? {}); }
      if (!handlers[command]) { fake.unmocked.push(command); throw { kind: "message", message: `unmocked command ${command}` }; }
      return handlers[command](args ?? {});
    },
  };
  window.__TAURI_EVENT_PLUGIN_INTERNALS__ = { unregisterListener: () => undefined };
})();
