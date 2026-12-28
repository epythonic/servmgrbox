# Developing servmgrbox

How the app works, why it was made this way, how to build and check it. What it does and how to install it is in the [README](../README.md).

The working documents of the project are in Russian: the comments in the code, the [audit report](AUDIT.md) with the known bugs and the work plan, and the specifications in `openspec/`.

## How it works

### Architecture

```mermaid
flowchart LR
    U([App window<br/>Vue 3, TypeScript, xterm.js]) -->|Tauri commands| B[Rust backend]
    B -->|events: terminal, logs, transfers| U
    B --> D[(SQLite<br/>profiles, tunnels, commands)]
    B --> V[(Secrets file<br/>Argon2id, AES-256-GCM)]
    B --> K[(~/.ssh/known_hosts)]
    B -->|SSH and SFTP| S([Linux server])
    B -->|SSH| J[Bastion host] -->|SSH| S
```

The interface never touches the network or files itself: everything goes through backend commands. Ordinary requests to a server share one connection, while terminals, live logs and tunnels open their own. Long work — file transfers, package operations, Compose, image pulls, quick commands — runs over a second connection and does not hold up the screens. Saved commands have a third one: they may run for as long as they like.

Every command sent to a server is an operation of its own. A read that is no longer needed is cancelled automatically; actions and file transfers wait in their server's queue and are not cancelled when you leave the screen. The list of operations shows what is running, what is waiting and how each one ended, and closing a tab or the window while work is running asks first.

### Connection and privileges

```mermaid
flowchart LR
    C([Connect]) --> H{Host key<br/>in known_hosts?}
    H -->|matches| A[Sign in with a password,<br/>a key or ssh-agent]
    H -->|new or different| Q[Show the fingerprint<br/>and ask]
    Q -->|accepted| A
    A --> P[Detect what<br/>the server has]
    P --> R{Root needed?}
    R -->|no| X([Run the command])
    R -->|yes| Z[root, passwordless sudo<br/>or the saved sudo password]
    Z --> X
```

The app finds out whether it needs root before it acts, so a command that changes something runs only once. The sudo password is first checked by a separate command; it goes over stdin, so it never shows in the server's process list. Command arguments are quoted, and the size of a reply is limited.

Saving files needs `sha256sum` and `stat` on the server: both come with GNU coreutils and with BusyBox. The user's login shell can be anything, csh included. Keys and cron need no extra programs.

## Decisions

| Decision | Why | Trade-off |
| --- | --- | --- |
| No agent on the server | Nothing to install, update or secure: SSH access is enough | Data comes from command output, which differs between distributions |
| Tauri 2 and Rust | A light app on the system webview; SSH and secrets stay in Rust | macOS, Windows and Linux have different webviews, so the interface needs checking on each |
| The whole interface is Vue 3 components, and every text lives in a dictionary | A change on one screen does not break another, and Russian and English stay equally complete | A new text has to be written in both languages at once |
| Its own SSH connection through libssh2 | Works the same on every system, whether or not `ssh` is installed | One function of libssh2 is called directly to sign in with ssh-agent, which takes one of the two `unsafe` modules of the project; the other asks the question before macOS ends the app. `~/.ssh/config` is read by the rules of OpenSSH, but `Match` conditions are not evaluated, and the form says so |
| `known_hosts` shared with OpenSSH | Servers you already know need no new approval | A mistake in that file affects plain `ssh` too |
| Secrets in an encrypted file of its own | Works the same everywhere, and the file is useless without the master password | A forgotten master password cannot be recovered: only deleting all saved passwords is left, and it does not need that password |

## Tech stack

| Layer | Technologies |
| --- | --- |
| Application | Tauri 2 |
| Backend | Rust 1.89+, `ssh2` (libssh2) |
| Interface | Vue 3.5, Pinia, vue-i18n, TypeScript 6.0, Vite 8, xterm.js, plain CSS |
| Storage | SQLite (`rusqlite`), secrets file: Argon2id and AES-256-GCM |
| Checks | `tsc`, `cargo check`, `cargo test`, Alpine and Debian containers in Docker |

## Building and test servers

You need Node.js, Rust 1.89 or newer and the [Tauri 2 system dependencies](https://v2.tauri.app/start/prerequisites/).

```bash
git clone git@github.com:epythonic/servmgrbox.git
cd servmgrbox
npm install
npm run tauri dev
```

The first run builds every Rust dependency and takes a few minutes.

To try things out, there are three disposable Alpine servers in Docker:

```bash
./scripts/alpine-ssh-test-servers.sh up
```

In the app, add the host `localhost` with port `2221`, `2222` or `2223`, user `root` and password `servmgrbox123`. The same command with `down` removes the servers.

A server with a real Docker inside is started separately, because it needs a container with full rights (`--privileged`): `./scripts/alpine-ssh-test-servers.sh up-docker`, port `2226`, the same user and password. `up` also starts a server with UFW (port `2224`), one with systemd and firewalld (port `2227`), and one that can be rebooted (port `2228`).

Scripts build the installers and put them into `release/`:

```bash
./scripts/release/build-macos.sh    # macOS, needs both Rust targets: aarch64- and x86_64-apple-darwin
./scripts/release/build-linux.sh    # Linux, in Docker on any system
```

The Windows installer is built by the `release-windows.yml` job in GitHub Actions, which starts only by hand.

The AppImage takes the graphics libraries (`libGLESv2`) and FUSE from the system; without FUSE it is started with `--appimage-extract-and-run`.

## Checks

```bash
npm run check                                            # interface lint, tests and build, Rust check
cargo clippy --manifest-path src-tauri/Cargo.toml --all-targets -- -D warnings   # Rust linter, as in CI
cargo test --manifest-path src-tauri/Cargo.toml          # Rust unit tests
cargo test --manifest-path src-tauri/Cargo.toml -- --ignored live   # tests against the SSH test servers
./scripts/test-remote-writes.sh                          # server-side write scripts, in Docker
./scripts/test-firewall.sh                               # the firewall scripts and the effect of rules, in Docker
./scripts/test-accounts.sh                               # the account scripts and real logins, in Docker
./scripts/test-access.sh                                 # the scripts that check rights beforehand, in Docker
./scripts/test-commands.sh                               # the script that runs saved commands, in Docker
./scripts/test-packages.sh                               # the package scripts with real APT and apk, in Docker
```

Automated tests cover only part of the code so far. `test-remote-writes.sh` runs the scripts that replace files on a server in throwaway Alpine and Debian containers; the first run downloads the images. The `--ignored live` tests need the test servers: `./scripts/alpine-ssh-test-servers.sh up`; without `up-docker` the container tests are skipped and say so.

The shell, the dialogs and the messages of the interface are checked in a browser against a fake backend: run `npm run dev` and open <http://127.0.0.1:1420/scripts/ui-scenarios/>. The result appears in the corner of the page. An address with `#cron` or the name of another section runs only its scenarios, and `#shared` runs those of the shell; in separate tabs they run at the same time. `npm test` checks the functions that need no window, and `npm run lint` checks the borders between the layers. Try everything else on the test servers.

Profiles and secrets live in the app's data folder, on macOS `~/Library/Application Support/io.github.epythonic.servmgrbox`.

Logos are in `docs/brand/`, the app icons in `src-tauri/icons/`, and the logo shown inside the window is `src/app-icon.svg`.

## Project structure

```text
servmgrbox/
├── src/                      # interface
│   ├── main.ts               # entry point
│   ├── app/                  # shell: header, server tabs, section tree, bottom panel, palette, operation bar
│   ├── features/             # sections: overview, files, services, containers, terminal, logs, server list and form, password vault, settings, help
│   ├── shared/               # backend commands and reply types, server sessions, the queue of operations, shared components, functions, ru and en dictionaries
│   └── styles/               # themes and base styles
├── src-tauri/
│   ├── src/
│   │   ├── lib.rs            # the start of the app: the window and the list of the commands
│   │   ├── commands/         # the commands the interface calls, one file per section
│   │   ├── app_state.rs      # the data and the open sessions the commands work with
│   │   ├── app_menu.rs       # the menu of macOS and the question before quitting
│   │   ├── app_error.rs      # the error type of the backend; its kind is set by the app, never read from text
│   │   ├── ssh.rs            # an open connection
│   │   ├── ssh/              # the way to a server, its key, the login, the pool, running commands
│   │   ├── command_guard.rs  # the border around the commands: a panic becomes an answer
│   │   ├── dial.rs           # the addresses of a server one by one, the local port, the memory of rejected logins
│   │   ├── server_call.rs    # whom a section addresses: the server and the operation that waits
│   │   ├── server_path.rs    # a path on the server: the same whatever system the app runs on
│   │   ├── server_files.rs   # SFTP: the only place where a server path goes to the library
│   │   ├── local_path.rs     # the home folder in a path of this computer
│   │   ├── ssh_agent.rs      # talking to ssh-agent: its keys and signatures
│   │   ├── agent_login.rs    # signing in with a signature of the agent
│   │   ├── quit_request.rs   # the question before macOS ends the app
│   │   ├── known_hosts.rs    # the host key file shared with OpenSSH
│   │   ├── sudo.rs           # running commands as root, checking the sudo password
│   │   ├── container_runtime.rs  # Docker or Podman and the rights they need
│   │   ├── remote_write.rs   # safe replacement of files on a server
│   │   ├── scripts/          # POSIX sh scripts that run on the server
│   │   ├── file_failure.rs   # the reason an action on a file was refused
│   │   ├── container_failure.rs  # the reason an action on a container was refused
│   │   ├── container_items.rs # reading and parsing containers, shared by containers and Compose
│   │   ├── compose_target.rs # what a Compose project is made of and which program runs it
│   │   ├── compose_failure.rs # the reason an action on a Compose project was refused
│   │   ├── unit_list.rs      # the list of systemd services, shared by the services and the inventory
│   │   ├── socket_items.rs   # open ports and connections of the kernel, shared by the ports and the inventory
│   │   ├── script_output.rs  # splitting the output of a server script into parts
│   │   ├── file_editor.rs    # file editor: reading and saving text files
│   │   ├── file_transfer.rs  # uploading and downloading files and folders: both start with a plan of the whole source
│   │   ├── cron_jobs.rs      # cron jobs: the list, editing the crontab, which files cron skips
│   │   ├── cron_failure.rs   # the reason reading or changing a crontab was refused
│   │   ├── cron_schedule.rs  # validating cron schedules, describing them, the next runs
│   │   ├── authorized_keys.rs # SSH keys: the list, whether a key is accepted, adding and removing
│   │   ├── key_failure.rs    # the reason reading or changing the SSH keys was refused
│   │   ├── key_login.rs      # moving a server from a password to an SSH key: the choice, the order of the steps, the undo
│   │   ├── key_login_failure.rs # the reason a server was not moved to a key
│   │   ├── overview.rs       # connecting and the overview
│   │   ├── problems.rs       # the facts for the problem center: disks, memory, load, services, containers, fixes; the messages about servers
│   │   ├── watch_pulse.rs    # the time for the checks while the window is not visible
│   │   ├── memory_load.rs    # memory and load; shared by the overview and the problem center
│   │   ├── processes.rs      # processes: their current load from /proc, details, ending one
│   │   ├── process_failure.rs # the reason a process got no signal
│   │   ├── process_group.rs  # whose process it is: a systemd unit or a container
│   │   ├── services.rs       # systemd services
│   │   ├── packages.rs       # APT and apk packages: the list, the plan, a change by the plan, its outcome
│   │   ├── package_failure.rs # the reason an action on packages was refused
│   │   ├── package_upgrades.rs # what can be updated and which updates fix vulnerabilities; shared with the security updates
│   │   ├── tunnel_failure.rs # the reason a tunnel cannot be used
│   │   ├── saved_commands.rs # saved commands: a run, its live output, a stop, the outcome
│   │   ├── command_failure.rs # the reason a command was not saved or not run
│   │   ├── utf8_stream.rs    # text from bytes that come in portions
│   │   ├── kernel_address.rs # addresses as the Linux kernel writes them
│   │   ├── containers.rs     # Docker and Podman containers, images, volumes, networks
│   │   ├── logs.rs           # where a log is read from and by which command, the log files
│   │   ├── journal_access.rs # whether the user of the connection sees the whole systemd journal; shared with services
│   │   ├── log_failure.rs    # why a log is not shown
│   │   ├── sockets.rs        # open ports, whose they are, and connections, from /proc/net
│   │   ├── file_browser.rs   # the file list and actions on files
│   │   ├── firewall.rs       # firewall: the state, rules, changes with a rollback
│   │   ├── firewall_failure.rs # the reason reading or changing the firewall was refused
│   │   ├── accounts.rs       # users and groups: who can log in, creation, changes, the own account
│   │   ├── account_failure.rs # the reason reading or changing the accounts was refused
│   │   ├── compose.rs        # Docker Compose projects
│   │   ├── power.rs          # reboot and shutdown: the plan, the access after it, the sign of a new boot
│   │   ├── cleanup.rs        # ready cleanups: the journal, package files, leftovers of images
│   │   ├── reboot_need.rs    # whether a reboot is needed and why; shared with the packages
│   │   ├── ssh_config_check.rs # whether sshd will start with its settings; shared with the services
│   │   ├── security.rs       # security updates: waiting fixes, automatic updates, programs with old files
│   │   ├── security_failure.rs # the reason the automatic updates were not changed
│   │   ├── disk.rs           # disk usage: measuring a folder, deleted files still held, containers
│   │   ├── file_systems.rs   # file systems, each told once; shared with the overview
│   │   ├── long_session.rs   # the open terminals and logs: their list, threads and connections
│   │   ├── terminal.rs       # terminals: input and output, what is running in one
│   │   ├── terminal_failure.rs # why a terminal did not open
│   │   ├── log_stream.rs     # following a log
│   │   ├── tunnels.rs        # tunnels and SOCKS5: shared SSH sessions, state, reconnecting
│   │   ├── servers.rs        # saved servers: saving, copying, deleting, which connections a change closes
│   │   ├── server_failure.rs # the reason a server was not saved
│   │   ├── ssh_config.rs     # ~/.ssh/config by the rules of OpenSSH
│   │   ├── private_keys.rs   # what a key file is, its public half, creating a key, checking a passphrase
│   │   ├── credential_failure.rs # the reason the password vault was not opened or changed
│   │   ├── sealed_file.rs    # a file encrypted with a password: the vault and the server list
│   │   ├── server_list_file.rs # the server list in a file: export, preview, import
│   │   ├── server_list_failure.rs # the reason the server list was not exported or imported
│   │   ├── credentials.rs    # encrypted secrets
│   │   ├── server_summaries.rs # the last known state of the servers, forgotten together with the address
│   │   ├── inventory.rs      # the inventory of the servers and the visits that update it: system, sites, containers, services, ports
│   │   ├── migrations.rs     # database schema upgrades, step by step
│   │   ├── workspace.rs      # open tabs and appearance settings
│   │   ├── storage.rs        # SQLite and the servers in it; other tables belong to the records.rs of their sections
│   │   └── models.rs         # the server and the types several layers need; the rest live with their sections
│   └── icons/                # app icons
├── scripts/                  # SSH test servers, write-script checks in Docker, interface scenarios, installer builds (`release/`)
└── docs/
    ├── AUDIT.md              # known bugs and the work plan (in Russian)
    ├── brand/                # logos, mark, social preview images
    └── readme/               # README banners in three languages
```
