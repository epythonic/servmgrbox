# servmgrbox

A Tauri 2 desktop app for managing Linux servers over SSH without an agent. The backend is Rust (`src-tauri/`), the interface is TypeScript (`src/`). Based on Serverbox 1.0.7.

Before working on an unfamiliar part, read [docs/AUDIT.md](docs/AUDIT.md): it lists the known bugs and the work plan. The architecture overview is in [README.ru.md](README.ru.md).

## Language

- Chat replies, comments, docstrings and documentation are written in Russian.
- Everything in code is in English: names of modules, types, functions, variables and files, localization keys, error and log texts meant for developers.
- Commit messages are in English, in the imperative mood, as in the history (`Add ...`, `Remove ...`).
- Interface texts are never written directly in code: only through localization keys, in Russian and English at once.
- OpenSpec artifacts are in Russian; structural headings and the SHALL/MUST keywords stay in English.
- The README exists in three languages (`README.md`, `README.ru.md`, `README.ro.md`): a change to one means a change to all.

## Comments and docstrings

A docstring in Russian is required:

- for every module: `//!` at the top of a Rust file, a `/** ... */` block at the top of a TypeScript file, a comment at the top of `<script setup>` in a Vue component, a header in a shell script;
- for every type: `struct`, `enum`, `trait`, `class`, `interface`, `type`;
- for every function and method, private ones included, and for every Tauri command;
- for fields and variants whose purpose is not obvious from the name.

What to write:

- Purpose: why it exists and when it is called. Do not restate the name and the signature.
- What is not obvious: side effects on the server, whether root is needed, what is returned on error, what the caller must guarantee.
- A comment inside a function body explains the reason for a decision, not the action.
- Format: `///` and `//!` in Rust, JSDoc (`/** */`) in TypeScript and Vue.

Translate old English comments into Russian in the files you change. Do not touch files in a separate commit just to translate them.

## Modern code

- Use the latest stable versions of the language and of dependencies. Before adding a dependency, check its current version instead of relying on memory.
- Rust: the target is edition 2024 (`Cargo.toml` currently says 2021; the migration is a separate task). Write new code so that it builds in both: `let ... else`, `if let` chains, `async fn` in traits, `std::sync::LazyLock` instead of `lazy_static` and `once_cell`.
- TypeScript: `strict`, no `any` and no `as` to get around type checking; `satisfies`, discriminated unions, `unknown` at the boundaries.
- Vue: Vue 3 only, Composition API and `<script setup lang="ts">`. Options API, mixins and a global event bus are forbidden.
- CSS: variables, nesting, `@layer`, container queries. No preprocessors and no `!important`.
- Do not leave commented-out code, compatibility layers, deprecated wrappers, or a `TODO` without a reference to an audit item or an OpenSpec change. When you replace something, delete the old version.
- Never build markup from strings or with `innerHTML`, and keep no global state variables: the old interface was made that way, and its screens broke each other.
- Replacing a major dependency or changing the approach (for example, `ssh2` to `russh`) is discussed with the user first.

## Structure

The interface and the backend are not mixed: the interface does not access the network or files, it only calls Tauri commands and listens to events. Business logic, SSH, secrets and the parsing of command output live in Rust.

### Backend, `src-tauri/src/`

Current state:

| File | Contents |
| --- | --- |
| `lib.rs` | Tauri commands, `AppError`, the window |
| `ssh.rs` | connections, checking the host key, the reason a connection failed (`ConnectionFailure`), what a server has (`scripts/capabilities.sh`), command execution, `quote_shell` |
| `command_guard.rs`, `crash.rs` | the border around the commands: a command runs off the window thread, and a panic inside it becomes the answer `crashed`; `survive`, which catches a panic of a long session |
| `dial.rs` | the connection before SSH: the addresses of a name one by one, the port of this computer, the memory of rejected logins (`was_rejected_recently`) |
| `server_path.rs`, `server_files.rs` | a path on the server (`ServerPath`: bytes, only `/` divides it) and SFTP around it (`ServerFiles`), the only place where it becomes a `std::path::Path` |
| `window_place.rs` | the size and the place of the window at the start |
| `ssh_agent.rs`, `agent_login.rs` | the protocol of ssh-agent (its keys, a signature, the time limits) and the login with its signature; the second is one of the two modules where `unsafe` is allowed |
| `quit_request.rs` | the request of macOS to quit (the Dock, logging out, shutting down): it is answered after the question in the window; the other module where `unsafe` is allowed |
| `known_hosts.rs` | the `known_hosts` file shared with OpenSSH: parsing, verdict, editing |
| `sudo.rs` | running commands as root: choosing the method, checking the sudo password |
| `container_runtime.rs` | Docker or Podman and the rights they need |
| `remote_write.rs`, `scripts/*.sh` | safe replacement of files on a server |
| `file_failure.rs` | the reason an action on a file was refused (`FileFailure`), shared by the files section and the editor |
| `container_failure.rs` | the reason an action on a container, image, volume or network was refused (`ContainerFailure`) |
| `container_items.rs` | reading and parsing containers together with their Compose labels, shared by `containers.rs` and `compose.rs` |
| `compose_target.rs` | what a Compose project is made of (name, folder, files, taken from the labels of its containers) and which program runs it; shared by `compose.rs` and `logs.rs` |
| `journal_access.rs` | whether the user of the connection sees the whole systemd journal and by which way to read it (`scripts/journal_access.sh`), shared by `logs.rs` and `services.rs` |
| `compose_failure.rs` | the reason an action on a Compose project was refused (`ComposeFailure`) |
| `cron_failure.rs` | the reason reading or changing a crontab was refused (`CronFailure`) |
| `key_failure.rs` | the reason reading or changing `authorized_keys` was refused (`KeyFailure`) |
| `firewall_failure.rs` | the reason reading or changing the firewall was refused (`FirewallFailure`) |
| `account_failure.rs` | the reason reading or changing users and groups was refused (`AccountFailure`) |
| `package_failure.rs` | the reason an action on packages was refused (`PackageFailure`) |
| `tunnel_failure.rs` | the reason a tunnel cannot be used or was not saved (`TunnelFailure`) |
| `command_failure.rs` | the reason a saved command was not saved or not run (`CommandFailure`); the exit code of a command is an outcome, not a failure |
| `process_failure.rs` | the reason a process got no signal (`ProcessFailure`); a process that got it and goes on is an outcome, not a failure |
| `power_failure.rs` | the reason a reboot or a shutdown was not planned, cancelled or started (`PowerFailure`); a connection lost after the start is an outcome, not a failure |
| `security_failure.rs` | the reason the automatic updates were not changed (`SecurityFailure`); a setting that was written but has no effect is an outcome, not a failure |
| `cleanup_failure.rs` | the reason a cleanup was refused (`CleanupFailure`); a cleanup that freed nothing is an outcome, not a failure |
| `terminal_failure.rs` | the reason a terminal did not open (`TerminalFailure`); the end of an open one is a `SessionEnd`, not a failure |
| `log_failure.rs` | the reason a log is not shown (`LogFailure`); a log the user sees only in part is an outcome, not a failure |
| `long_session.rs` | what terminals and followed logs share: reading without waiting, the question to a silent server, the exit code |
| `process_group.rs` | whose process it is by its cgroup, a systemd unit or a container, shared by `sockets.rs` and `processes.rs` |
| `utf8_stream.rs` | text from bytes that come in portions, shared by the terminal, the live logs and the saved commands |
| `file_systems.rs` | the file systems of a server, each told once with all its places (`scripts/file_systems.sh`), shared by `overview.rs`, `disk.rs` and `problems.rs` |
| `memory_load.rs` | memory, swap and load from `/proc`, shared by `overview.rs` and `problems.rs` |
| `package_upgrades.rs` | what can be upgraded, which upgrades fix vulnerabilities, whether “none” can be believed and how fresh the lists are (`scripts/package_upgrades.sh`), shared by `packages.rs`, `security.rs` and `problems.rs` |
| `package_manager.rs` | which package manager a server has and whether it is working (`scripts/package_common.sh`), shared by `packages.rs`, `power.rs` and `cleanup.rs` |
| `reboot_need.rs` | whether a server needs a reboot and why (`scripts/reboot_need.sh`), shared by `packages.rs` and `power.rs` |
| `ssh_config_check.rs` | whether sshd will start with its settings (`scripts/ssh_config_check.sh`), shared by `services.rs` and `power.rs` |
| `container_usage.rs` | the space of images, containers, volumes and the build cache in the words of the program, shared by `disk.rs` and `cleanup.rs` |
| `kernel_address.rs` | addresses as `/proc/net` writes them, shared by `sockets.rs` and `tunnels.rs` |
| `script_output.rs` | the mark that separates the parts of a server script's output, splitting by it, and sending a script through stdin that stays open (`over_stdin`) |
| `overview.rs`, `processes.rs` (with `processes/`: reading the processes from `/proc`), `services.rs`, `packages.rs` (with `packages/`: the lists of APT and of apk, reading, the plan of a change, the change and its outcome), `containers.rs` (with `containers/`: lists, details, actions, creation), `compose.rs` (with `compose/`: projects, files on the disk, what applying the files changes, actions), `logs.rs`, `sockets.rs` (with `sockets/`: reading the open ports and connections of the kernel), `file_browser.rs`, `file_editor.rs`, `file_transfer.rs`, `cron_jobs.rs` (with `cron_jobs/`: the text of a crontab, installing it, the list, which system files cron skips), `accounts.rs` (with `accounts/`: the list, whether an account can log in, creation, changes, removal, the check of the own account), `authorized_keys.rs` (with `authorized_keys/`: a line and its options, whether sshd accepts a key, what the server says, the key of the connection, editing), `firewall.rs` (with `firewall/`: the state, the rules in the words of UFW and firewalld, enabling, changing a rule, the server behind the `Host` trait), `disk.rs` (with `disk/`: parsing a measurement, the space used by containers) | sections, one module each |
| `security.rs` (with `security/`: the state, the automatic updates, the sources they may use, the programs with old files) | security updates: the fixes that wait, whether “none” can be believed, the automatic updates of APT, what works with replaced files |
| `problems.rs` (with `problems/`: the problems the user has hidden) | the facts for the problem center: memory, load, disks, failed services, troubled containers, fixes and the reboot, in three parts; what of it is a problem is decided by the interface |
| `power.rs` (with `power/`: reading the state and the words of logind) | rebooting and shutting down: the plan, whether the access will come back, the change, the sign of a new boot |
| `cleanup.rs` | ready cleanups: the systemd journal, downloaded package files, nameless images and the build cache |
| `saved_commands.rs` | saved commands: the check of the fields, a run through `scripts/command_run.sh`, the live output, the stop, the outcome |
| `cron_schedule.rs` | cron schedules: validation, a description for display and the next runs |
| `terminal.rs` (with `terminal/`: the thread of a session, what is running in it), `log_stream.rs` (following a log; what to run is decided by `logs.rs`), `tunnels.rs` (with `tunnels/`: the check of the fields, accepting on this computer and on the server, the shared SSH sessions, passing the data, the SOCKS5 handshake) | long-lived sessions |
| `servers.rs`, `server_failure.rs` | saved servers: saving a server with its secrets as a whole, a copy, deleting, which connections a change closes; the reason one was not saved (`ServerFailure`) |
| `server_summaries.rs` | the last known state of every server for the server list; forgotten by `servers.rs` together with the address |
| `ssh_config.rs`, `private_keys.rs` | what the server form reads from `~/.ssh`: the entries of the config by the rules of OpenSSH, and what a key file is |
| `host_name.rs`, `wildcard.rs` | whether a text looks like an address, shared by the servers and the tunnels; the OpenSSH patterns, shared by `known_hosts.rs`, `ssh_config.rs` and `security/` |
| `credentials.rs`, `credential_failure.rs` | the password vault and the reason it was not opened or changed (`CredentialFailure`) |
| `storage.rs`, `migrations.rs`, `models.rs` | SQLite, schema upgrades, models |
| `workspace.rs` | open tabs and appearance settings |

Rules:

- One section is one module named after what it does (`firewall.rs`, `packages.rs`).
- Code that several sections need goes one layer down (`container_runtime.rs`, `ssh.rs`, `process_group.rs`, `file_systems.rs`), not into another section.
- A Tauri command is thin: parse the arguments, call a module function, return the result. There must be no logic in `lib.rs`. It is declared `#[tauri::command]`, never `async`: an async one would run past `command_guard.rs`, and its panic would leave the interface waiting for ever. A command whose order matters (the input of a terminal) or that touches the menu is named in `IMMEDIATE` there.
- Layers: command → section module → `container_runtime.rs` → `sudo.rs` / `remote_write.rs` → `ssh.rs`. Section modules do not depend on each other or on Tauri.
- Write the parsing of server command output as pure functions of a string, so that they can be tested without SSH.
- Scripts that run on the server live as separate files in `scripts/` and are included with `include_str!`, not assembled in Rust strings.
- A server has three cached connections (`ssh.rs`): one for the screens, taken with `with_client`, one for long work, taken with `with_long_work_client`, and one for the commands the user wrote, taken with `with_command_client`. A command that can run for long (a file transfer, packages, Compose, an image pull, measuring a folder, an action on a service or a container) uses the second, so that a read for a screen never waits behind it. A saved command has no time limit and would hold a firewall change back, hence the third.

### Interface, `src/`

The whole interface is Vue 3:

```text
src/
├── main.ts         # entry point
├── app/            # shell: root component, navigation, server tabs, the dock, palette
├── features/       # one folder per section: overview/, files/, docker/, firewall/ ...
│   └── <feature>/  #   components, composables and types of that section
├── shared/
│   ├── api/        # typed wrappers around Tauri commands and events; operations.ts runs commands as operations
│   ├── ui/         # shared components that know nothing about sections
│   ├── lib/        # the queue of operations, the question gate, formatting and other pure functions
│   └── i18n/       # ru and en dictionaries
└── styles/         # theme variables and base styles
```

- `invoke` and `listen` are called only from `shared/api/`. Components do not import them.
- A command sent to a server runs as an operation: through `runOperation` from `shared/api/operations.ts`, never through a bare `invoke`. A new command gets its kind in the `operationKinds` table of `shared/lib/operation-queue.ts`: `read` (may be cancelled by a newer read of the same place), `action` (queued per server, never cancelled automatically) or `long` (queued, runs over the second connection). A command missing from the table is treated as an action. A new command also gets its name in the `operations.names` dictionaries. What goes over the own connection of an open terminal or log (input, size, confirmations, the question what is running, closing) is not an operation and uses `invoke`.
- A server's connection and what the server has (`ServerCapabilities`) come from `shared/api/sessions.ts`: `openSession` before the first read, `capabilitiesOf` and `isConnected` for display. A screen does not call `connect_server` itself and does not keep its own copy of either. The reason a connection failed stays in the session and is shown by the connect card (`shared/lib/connection-failure.ts`).
- A screen is a folder in `features/` and one line in `src/app/screens.ts`; the table names every section except the terminal and the logs (`ScreenId` and `ToolId` in `shared/sections.ts`). The shell gives the screen its `server` and opens the session before showing it; the screen asks for another section with the `open` event, naming what to open inside it when needed (`SectionTarget` in `shared/sections.ts`: the terminal or the log of a container, the log of a Compose project, a folder, a search among the containers, the services or the processes, the form of a new tunnel to a port, a change of packages to ask about; for a screen of the shell `src/app/workspace.ts` prepares its store before showing it), and never navigates itself. It reads through `runOperation` in a slot of its own server (`overview:<serverId>`), refreshes with `usePolling` from `shared/lib/polling.ts` (reads it starts itself are `background: true`, so the operation bar stays quiet), and keeps its state per server in a Pinia store that forgets a server when its session closes. A screen that refreshes itself passes every failed read to `endSessionAfter` from `shared/api/sessions.ts` (a refused question or a rejected login must not repeat every period) and drops its running read when it leaves the page. What the server did not report is shown as "no data", never as zero or a placeholder; numbers, sizes and durations go through `useFormatters` from `shared/i18n/format.ts`.
- A screen with a dialog, an editor or unsaved text holds the navigation with `holdNavigation` from `shared/lib/navigation-lock.ts` for as long as it is open: the shell then does not switch the section or the tab, and asks before the window closes over unsaved work. A question that can come in a batch (one per file of an upload) is asked with `confirmInTurn` from `shared/ui/confirm.ts`, which also checks that the question is still wanted when its turn comes. A question whose consent can cost the access to the server is marked `danger`: the refusal is then its main button. A dialog of a screen is a `ModalDialog`; a question of an operation lies over it and leaves its content alone.
- The terminal and the logs are tabs of the dock under the section (`src/app/dock.ts`), shared by all servers; a server tab never stands on them. The dock knows the tabs, which one is chosen and its height; what is inside belongs to `features/terminal/` and `features/logs/`, found by the id of the tab. The name of the server stands on every tab and stands out when another server is shown above. A hidden tab stays alive and goes on reading. Everything that closes terminals (a tab, a disconnect, the app) asks first through `losses` of the dock, one question for all of it, with the programs and their servers.
- WebKit takes back a scroll position that was set together with the growth of the content, one frame later. A list that follows its end repeats the scroll in the next frames (`settle` in `features/logs/LogText.vue`). Chromium does not do this, so the scenarios will not show it.
- The system windows that pick local files and folders, and files dropped into the window, are reached only through `shared/api/local-files.ts`. A refusal of an action on a file comes as `FileFailure` and is put into words by `shared/lib/file-failure.ts`; a refusal of an action on a service comes as `ServiceFailure` (`services.rs`, `shared/lib/service-failure.ts`), and on a container, image, volume or network as `ContainerFailure` (`container_failure.rs`, `shared/lib/container-failure.ts`), and on a Compose project as `ComposeFailure` (`compose_failure.rs`, `shared/lib/compose-failure.ts`), and on a crontab as `CronFailure` (`cron_failure.rs`, `shared/lib/cron-failure.ts`), and on the SSH keys as `KeyFailure` (`key_failure.rs`, `shared/lib/key-failure.ts`), and on the firewall as `FirewallFailure` (`firewall_failure.rs`, `shared/lib/firewall-failure.ts`), and on users and groups as `AccountFailure` (`account_failure.rs`, `shared/lib/account-failure.ts`), and on packages as `PackageFailure` (`package_failure.rs`, `shared/lib/package-failure.ts`), and on a tunnel as `TunnelFailure` (`tunnel_failure.rs`, `shared/lib/tunnel-failure.ts`), and on a saved command as `CommandFailure` (`command_failure.rs`, `shared/lib/command-failure.ts`), and on a process as `ProcessFailure` (`process_failure.rs`, `shared/lib/process-failure.ts`), and on a reboot or a shutdown as `PowerFailure` (`power_failure.rs`, `shared/lib/power-failure.ts`), and on a cleanup as `CleanupFailure` (`cleanup_failure.rs`, `shared/lib/cleanup-failure.ts`), and on the automatic updates as `SecurityFailure` (`security_failure.rs`, `shared/lib/security-failure.ts`), and of a terminal as `TerminalFailure` (`terminal_failure.rs`, `shared/lib/terminal-failure.ts`), and of a log as `LogFailure` (`log_failure.rs`, `shared/lib/log-failure.ts`), and on a saved server as `ServerFailure` (`server_failure.rs`, `shared/lib/server-failure.ts`), and of the password vault as `CredentialFailure` (`credential_failure.rs`, `shared/lib/credential-failure.ts`). An action whose answer without an error is not yet a success (a command with an exit code) names its result for the list of operations with `judge` in `RunOptions`.
- A section does not import from another section; shared code moves up into `shared/`.
- One component is one file and one job. Past 300 lines, split it.
- State belongs to a server and a section, not to a module as a whole: data from one server must never be shown under the name of another (audit item 2.5).
- The problems of all connected servers live in `features/problems/store.ts`; when to read them is decided by the shell (`src/app/problem-watch.ts`): a schedule per session, a check right after an action, nothing while the window is hidden. The shell takes the marks for the tabs and the tree from the store. The problem center tells about the server, the operation bar about what the app did.
- The summaries in the server list are made of the same readings (`features/problems/summary.ts`, `summaries.ts`): no reading of their own, and the marks come from the problems, never from limits of their own. The row belongs to `features/problems/ServerSummary.vue`, the shell puts it into the slot of `ServerList.vue` and saves it (`src/app/summary-watch.ts`). What is not of now always stands with its time.
- The list of the saved servers, and which form is open, belong to `features/servers/store.ts`; the shell and the dock ask it for names. A saved or deleted server goes through `serverSaved` and `serverDeleted` of `src/app/workspace.ts`: they close the sessions the backend named.
- The questions of operations (the master password, a host key) are kept in `shared/lib/questions.ts` and shown by `src/app/QuestionDialogs.vue`, one at a time, over any other window. Windows lie on each other as `<dialog>`, and only the top one gets Escape. `ModalDialog` catches Escape on `keydown`: WebKit does not let the second `cancel` in a row be prevented. A window with typed text or a question is `sticky`: a click outside does not close it.
- The help lives in `features/help/`: one article is one file per language in `articles/ru/` and `articles/en/`, and every section has one (`Articles` in `article.ts` does not compile without it). An article about a section answers five questions: what is shown, what changes on the server, when root is needed, what can go wrong, how to undo it. A change of what a section does changes its article in the same commit. Write only what the specs or the code confirm, and name the spec in the first line of the file. Names of sections and buttons are insertions (`{@firewall}`, `{=firewall.add}`), never retyped; `articles.test.ts` checks them and that both languages have the same parts. The articles are the only interface texts outside the dictionaries; they are loaded when the help is first opened.
- `:deep()` nested inside a rule (`.row { :deep(.icon) }`) looks for the element under yet another scoped one and usually matches nothing. Write `.row :deep(.icon)`, and for the root of a child component just its class: it carries the scope of the parent.
- A `<fieldset>` cannot shrink or scroll in a flex column: put the scrolling on a wrapper.
- A database schema change is a new step at the end of `STEPS` in `migrations.rs`. Never edit a step that has shipped.
- `npm run lint` guards the borders above (`eslint-rules/layers.js`). Do not silence it; move the code instead.
- Backend response types in TypeScript must match the models in `models.rs`. Change one, change the other in the same commit.

## Security and working with servers

The app runs commands on other people's servers, often as root. A mistake here costs access to a server or the data on it.

- Any value that ends up in a shell command goes through `quote_shell` from `ssh.rs`. Building a command by concatenating raw strings is forbidden.
- A path on a server is a `ServerPath`, never a `std::path::Path`: on Windows `/etc` is not absolute there and `join` puts a backslash. The SFTP library turns `\` into `/` on Windows and panics on a name that is not UTF-8, so such a name is refused (`UnsupportedName`) or skipped with a count, never sent changed. A name that is not UTF-8 is counted, not listed, on every system: the interface knows a path only as text. A name from the server becomes a local file only through `local_name`, so the interface passes the folder and never joins a local path itself.
- A check of the access goes to the address of the open connection (`connect_again`), not to the name: a rule that closed IPv6 alone would pass a check over IPv4. A rejected login never leads to the next address.
- Files on a server are replaced only through `remote_write.rs`: upload to a temporary file, then check and swap in a single script. A file only root may change goes through `replace_as_root` there: the same check and swap, the content comes through stdin. The "delete, then rename" scheme is forbidden.
- An action that can cut off access or erase data (firewall, `authorized_keys`, users, `sshd_config`, cron, deletion) requires confirmation and a check of preconditions before it runs.
- Open ports and connections are read from `/proc/net` without root (`scripts/socket_list.sh`): it is the same on every Linux, while `ss` may be missing or old and `netstat` cuts long addresses. `ss` only adds the units and `v6only`. The programs of other users are read as root, and only when a port appears that was not asked about or when the user refreshes: every sudo stays in the log of the server. A port is never called open to the internet, and a container is named only when the server shows it: the command line of `docker-proxy` counts only for a process of root, since anyone can take the name. The session manager `user@N.service` is never named as the service of a port.
- What cron skips differs between Debian cron, cronie and BusyBox. The rules in `cron_jobs/system_files.rs` were taken from the running programs, not from their documentation; check a new one the same way, and claim nothing about a program that was not recognized.
- Whether sshd accepts a key is decided in `authorized_keys/verdict.rs` by rules checked against running servers; check a new rule the same way. A key is called unusable only when that follows from known facts: a working key that is called useless gets deleted. Never test a key by logging in with it: new OpenSSH blocks an address for a while after failed attempts.
- Whether an account can log in is decided in `accounts/login.rs` from the password field, the expiry date and whether sshd uses PAM; the rules were checked with real logins (`scripts/accounts/login-scenarios.sh`), check a new one the same way. Locking the password alone leaves the SSH key working where sshd uses PAM, so a lock also sets the expiry date. An unlock never leaves the password field empty. After every change the state is read again, and the outcome is named by it. A password hash never leaves the server.
- A change to the groups or the shell of the account the app is connected with is checked by a new connection and by root on it, and is undone through the open one when either is lost (`accounts/own.rs`): the open connection keeps the old rights and proves nothing. A group the user of the connection belongs to is not deleted; they leave it first. After a change of the own password the state is not read as root: the stored sudo password may be the old one.
- A private key never leaves the form: the interface recognises it before any command is called, and no error repeats what was typed.
- A firewall change that can narrow access (a deny, the removal of an allow rule, enabling) runs under a rollback armed on the server (`scripts/firewall_change.sh`) and stays only if two new SSH connections in a row get through, each from a random local port (`verify` in `firewall/enable.rs`): the kernel remembers a connection that ended while the firewall was off, and one from the same port passes a closed port. Where the kernel shows its connection table, the script also refuses a confirmation that came over a connection it knew before the change (`known`). Whether it narrows access is decided by the kind of the change, not by the port. UFW and firewalld answer 0 to commands that did nothing, so success is announced only when the change is found in the state read again. The same reading settles a lost answer: a rollback directory that is gone means either undone or confirmed. While a rollback may still fire, no other change starts, and a state that could not be read is unknown, never "off". What a rule does is checked with real connections (`scripts/firewall/real-connections.sh`), not by the answer of the firewall.
- A tunnel is called running only when it accepts connections and is logged in. Its connections are channels of shared sessions (`tunnels/sessions.rs`, at most eight a tunnel): libssh2 opens one channel at a time in a session, so a silent target would hold the others back. A tunnel restores a lost connection itself, but never after a rejected login or a question about the host key; an extra session is opened by the same rule. Where a remote tunnel really listens is read from the server (`scripts/tunnel_listens.sh`), since sshd narrows or widens the address without a word; a port wider than asked is closed at once, also when one address was asked for and all are open. The state comes with the `tunnel-changed` event and a revision number: an older one never replaces a newer one.
- A saved command runs through `scripts/command_run.sh`: in a process group of its own, with empty input and with its errors merged into its output. Cancelling the operation sends the word `stop`, and the script ends the whole group; the command is never called stopped before the script says so. The end of the input without that word means the connection is lost: the command goes on, its output goes nowhere, the outcome is unknown, and it is never sent again. The outcome is read from the lines with the mark of the run, never from the output of the command. The mark, the script and the text travel through stdin: `ps` would print a mark from the arguments. A text that did not arrive whole is not run. A command marked `ask` asks before a terminal too, and a finished one is not run again from there.
- `journalctl` answers 0 and shows only the user's own entries when the journal is closed to them. Whether the journal is whole is decided before the reading (`scripts/journal_access.sh`), never by its output: it is read as root when root is available without a question, and otherwise it is called partial. An empty partial journal is never called empty. A journal in the details of a service is not read as root by the schedule.
- A log is followed through `scripts/log_follow.sh`: in a process group of its own, which ends together with its input, so a closed tab or a lost connection leaves nothing on the server, even when the log is silent. As root the whole script runs, not the command alone: otherwise nothing could stop it. This is the opposite of a saved command on purpose: a log changes nothing. Lost lines are always named: what did not fit is counted, a pause stops the showing and not the reading, and after a lost connection the log goes on only at a click, with a mark where lines may be missing.
- The problem center (`problems.rs`, `src/features/problems/`) watches only the servers that are connected and runs nothing as root: it goes by the schedule, and every sudo stays in the log of the server. What needs root, did not answer or was not told is “not checked”, never fine, and a failed reading ends no problem. A problem ends only at a distance from its limit, and the lack of memory is told after three readings in a row; the rules are in `rules.ts`. The answers about fixes and the reboot are the same as in their sections. A new sign gets into one of the three parts of `read_problem_signals`, each with a short time limit, since they share the connection of the screens.
- The severity is asked from the journal itself (`journalctl -p`), never looked for in the text.
- The output of a terminal is confirmed by the interface (`terminal_seen`); with more than 512 KB unconfirmed the reading stops and the program on the server waits. A tab that is not shown must confirm too. Before a terminal closes, `scripts/terminal_job.sh` names the program that closing would interrupt (in the foreground, stopped, or in the background when the shell passes its hangup on: `bash` does, `ash` and `dash` do not) over a second channel; no answer within two seconds is “unknown”, and unknown asks as well. Several lines pasted into a program that does not know a paste are shown first.
- Processes are read from `/proc` (`scripts/process_list.sh`), never from `ps`: it may be missing, and its load is the average of the whole life. A process is known by its number and its start time, and a signal goes only to that one (`scripts/signal_process.sh`): the number may have passed to another. PID 1 and kernel threads get no signals, and the processes the connection goes through get one only with consent. The process is called ended only after the server showed that it is gone; the letter `Z` with other threads alive is not the end. A connection lost while the signal was being sent leaves the outcome unknown, it is never a refusal. A script that prints command lines of others gets its mark in its text, not in its arguments, and a command line with a forged header is not shown.
- Disks are read through `scripts/file_systems.sh` in every section: one line per file system by its device number, no layers of containers and no images, and a network file system is asked with a time limit, because `df` that meets a silent one prints nothing about the healthy ones either. A folder is measured only when the user asks, by one `du -axk` over the second connection, as root when root is available without a question; the end of the input stops it. A file name can hold a line break and forge a line, so the folder is spelled in a random way (`/.` and `//.`) that `du` repeats, and a line without it is never an entry. Size is the space taken, not the length. What was not read, not finished or not explained is said in words. The disk screen deletes nothing.
- A delay of a reboot is kept by the server, through logind over D-Bus (`scripts/power_change.sh`), never by the `shutdown` program: without D-Bus that one answers 0 and reboots at once. The shortest delay is ten minutes, because five minutes before the time systemd stops letting ordinary users in. A plan is never replaced, only cancelled as it was shown, and success is the plan read again. Before a reboot the settings of sshd are tested and the autostart of the service of the connection is read; a known risk needs a consent of its own, and a working package manager forbids the reboot. New systemd (257) refuses root too while a program holds the shutdown, and that cannot be overridden. A server is called back only when its boot has another sign (`boot_id` or the start time of PID 1), not when it answers; a rejected login is repeated twice at most while waiting.
- The service of the connection is restarted or reloaded only after `sshd -t` accepts the settings it runs with; the refusal cannot be overridden, since such a restart cannot end well.
- That no reboot is needed is said only when the server says so itself; without a sign the answer is unknown. A newer kernel counts only when it is of the same kind (`-amd64`, `-cloud-amd64`), and kernel files inside a container say nothing.
- An upgrade is a security fix when a version from a `-security` source stands between the installed and the offered one (the offered included, a newer one that is pinned away is not) in `apt-cache policy` (`fixes` in `scripts/package_common.sh`): `apt list` names only the source of the newest version and loses the mark when an ordinary version came out over the fix. “No fixes” is said only when the lists are loaded and a source of fixes is among them, and its last change is compared with the day of the lists, not with today. The app has no table of support dates: only what the server knows is shown. Automatic updates are called working only by the effective settings, the program, the sources it is allowed to use (`security/allowed.rs`, compared as the program itself does) and the schedule together, and a change of them is judged by the state read again. A program works with old files when an executable mapping from a system folder is `(deleted)`; processes of others are read as root only when the screen opens or the user asks. The section changes no packages and restarts nothing.
- A cleanup deletes only what the program of the server deletes by its own rules, and its result is the size read again. The journal is cleaned without `--rotate`: it goes in whole files, and rotation would put the newest records up for deletion too. `apk cache purge` is forbidden: an Alpine that runs from memory boots from that cache. Containers, volumes, networks and named images are never deleted by a cleanup.
- firewalld is never reloaded for a rule of the app: `--reload` erases rules others added without `--permanent`. The rule is written to the running and to the permanent settings separately.
- A Compose command is given the name, the folder and every file the project was started with (`compose_target.rs`), by the program that belongs to the shown runtime (`scripts/compose_program.sh`). Compose tells projects apart by the name alone, so a new project whose name is taken is refused (`occupied`). With one file missing it silently recreates services without the settings of that file. An action that would recreate services the user was not shown is refused (`changed`).
- Packages change only by a plan the user agreed to (`scripts/package_plan.sh`): the server builds it again right before the change and refuses when it differs (`changed`). A plan that removes the SSH server, sudo, a login shell, the package manager or an essential package is refused, also when such a package goes along with another one. The managers answer 0 to a removal that did nothing, and a broken package of others spoils the exit code, so the outcome is named by comparing the state read again with the plan. APT and apk go on after the connection is lost: a lost answer is `continues` or is settled by the state (`check_package_change`), and the command is never sent again. `apk fix` clears the mark of a broken package without repeating its failed script, so that outcome is never called finished. How a manager behaves is taken from the running program (`scripts/packages/`), not from its documentation.
- A command that changes something runs at most once. Find out beforehand, with a probe that changes nothing, whether it needs root (`sudo.rs`, `container_runtime.rs`); never repeat it as root because of its output. Only reads may be repeated.
- Do not ignore the exit code and stderr. Report success only after checking the result.
- Server scripts are written in POSIX `sh` and must work on BusyBox (Alpine) and GNU coreutils (Debian).
- `~/.ssh/known_hosts` belongs to the user and to OpenSSH: only `known_hosts.rs` reads or edits it, and tests use a temporary file (`Store::with_known_hosts`).
- A server and its secrets are saved as a whole (`servers.rs`): the profile is written in a transaction that ends only after the vault, and a failure of either leaves both as they were. The interface chooses the id of a new server, so a repeated save makes no second one. A secret in a draft is `keep`, `set` or `clear`, never an empty string with a meaning. Lock order: the database, then the vault.
- A summary of a server is kept only for the address it came from: a new host, port or jump host may be another machine, so `servers.rs` erases it in the same transaction, together with those of the servers that connect through it, and a summary that arrives late with the old address is not written.
- Which connections a saved change closes is decided in `servers.rs` (`affected`), and the interface asks about the losses before saving (`src/app/leaving.ts`). A name, notes, tags and the sudo password close nothing.
- A change that is checked by a new login (a firewall change that narrows access, the groups or the shell of the own account) asks first whether there is something to log in with (`ensure_login_secrets` in `ssh.rs`): the vault or the agent may have been locked while the connection stayed open.
- A login through ssh-agent offers the server one key, the one chosen in the server: trying all of them uses up `MaxAuthTries` and gets the address closed. The key is looked for before the server is called. The agent is asked through `ssh_agent.rs`, never through the `Agent` of `ssh2`: that one waits for a silent agent for ever, loses the flags of a FIDO signature and does not tell a refusal of the agent from one of the server. Without a signature nothing is repeated without the user (`ConnectionStep::needs_user`, repeated by `needsUser` in `connection-failure.ts`): sshd counts such a login as failed, and an agent that asks again and again teaches to agree blindly. A question about a change that new logins will check adds `checkWarning` of `shared/lib/agent-logins.ts`. Tests use agents and keys of their own, never those of the user.
- `unsafe` is forbidden in the crate (`#![deny(unsafe_code)]`) except for `agent_login.rs` and `quit_request.rs`. A callback called from C or Objective-C never lets a panic out: it would end the whole app.
- The vault locks itself when the app is not used (`expire` in `credentials.rs`). The delay is checked at every access by the wall clock, never by a timer of the interface: after a sleep an outdated secret goes to nobody. A running operation holds the locking back, because it may need the secret again, but not one that went through a sleep.
- The vault does not touch open connections: locking, a new master password and a reset only change the file and the memory. Deleting a server and a reset never ask for the master password; the secrets of a server deleted while the vault was locked are erased by the next unlock. The format of the vault file does not change: a test reads a file of the previous version.
- `~/.ssh/config` is read by the rules of OpenSSH without running anything: no `ssh -G`, and no `Match` conditions, because `Match exec` runs commands. What was not evaluated marks the entry as `partial`. A test compares the reader with the installed `ssh`.
- The content of a private key never leaves `private_keys.rs`; its answer advises and never forbids saving.
- The sudo password is passed only through stdin. Keep secrets in `Zeroizing`; do not write them to logs, errors or events.
- Server output is untrusted data: do not insert it into markup without escaping, and do not base control flow on its text. The typed `AppError` with its `kind` field exists for that. A failed connection carries its step as a code (`ConnectionFailure` in `ssh.rs`); where an error is kept as text, take it through `ssh::error_text`.
- Backend errors are returned as `AppError`, not as a string. `unwrap` and `expect` are allowed only in tests and where a comment proves that a panic is impossible.

## Verification

```bash
npm run check                                       # interface lint, unit tests and build, cargo check
npm run lint                                        # ESLint with the layer borders
npm test                                            # interface unit tests (Vitest)
cargo clippy --manifest-path src-tauri/Cargo.toml --all-targets -- -D warnings   # linter, no warnings, as in CI
cargo test --manifest-path src-tauri/Cargo.toml     # unit tests
cargo test --manifest-path src-tauri/Cargo.toml -- --ignored live   # against the SSH test servers
./scripts/test-remote-writes.sh                     # server write scripts, needs Docker
./scripts/test-firewall.sh                          # firewall scripts and what the rules do to real connections, needs Docker
./scripts/test-accounts.sh                          # account scripts and real logins after them, needs Docker
./scripts/test-access.sh                            # scripts that check rights beforehand or only read, needs Docker
./scripts/test-commands.sh                          # the script that runs saved commands, needs Docker
./scripts/test-packages.sh                          # package scripts with real APT and apk, needs Docker
npm run dev                                         # then open /scripts/ui-scenarios/ for the interface scenarios (#cron runs one framed set, #shared the rest; in separate tabs they can run at once)
npm run tauri dev                                   # run the app
```

- `sbx-debian-logind` (port 2228) is the test server that can be rebooted; `up` starts it. Never reboot another one: their containers would stop.
- Before calling a task done, run `npm run check`, `cargo clippy` and `cargo test`. If you changed `scripts/*.sh`, `remote_write.rs`, `file_transfer.rs`, `accounts.rs`, `firewall.rs`, `packages.rs`, `power.rs`, `cleanup.rs`, `security.rs`, `saved_commands.rs` or `sudo.rs`, run `test-remote-writes.sh`, `test-firewall.sh`, `test-accounts.sh`, `test-access.sh`, `test-commands.sh`, `test-packages.sh` and the live tests as well; the live tests need `./scripts/alpine-ssh-test-servers.sh up`, and the container ones also `up-docker` (a `--privileged` container; without it they are skipped with a message, so check the output for `SKIPPED`).
- The project has few tests. New backend logic (output parsing, command building, checks) comes with unit tests in the same file.
- A new server script gets scenarios in `scripts/remote-writes/`, `scripts/firewall/`, `scripts/accounts/`, `scripts/access/`, `scripts/commands/` or `scripts/packages/`.
- A change to a dialog or message in the interface gets a check in `scripts/ui-scenarios/scenarios.js`. Interface logic that needs no window (search, stores, dictionaries) gets a Vitest test next to the file.
- The scenarios run in Chromium, the app runs in the system WebView. After a change to the shell, start the built app as well; a window hidden behind other windows is not painted by WebKit, so look at it in front.
- If something was not checked on a real server or in the app window, say so plainly.

## Workflow

- Notable changes go through OpenSpec (`openspec/changes/`): the proposal and tasks first, then the code.
- The order of work is in section 6 of `docs/AUDIT.md`: urgent backend fixes → the Vue shell → the operations model (item 1.4) → screens one at a time → the server form, the password vault and the questions. All of it is done; what is left is listed there.
- When you fix an audit item, mark it in `docs/AUDIT.md`. When you change the structure, the stack or the commands, update that section in all three READMEs.
- The app version is set in `package.json`, `src-tauri/Cargo.toml` and `src-tauri/tauri.conf.json`, repeated in both lock files and in the first heading of `CHANGELOG.md`; `scripts/release/check-version.js` (part of `npm run check`) fails when they differ. A change the user will notice gets a line in `CHANGELOG.md`.
- Installers: `scripts/release/build-macos.sh`, `scripts/release/build-linux.sh` (in Docker), and the job `release-windows.yml`, which starts only by hand and costs double minutes. After a change of the dependencies run `node scripts/release/licenses.js`: the builds refuse an outdated list. What was never checked on a system is said in the README (`docs/WINDOWS-CHECK.md` is the list for a person).
- Commit and push only when the user asks.
- `dist/`, `release/`, `node_modules/`, `src-tauri/target/` and `src-tauri/gen/` are build output; do not edit or commit them.
