<div align="center">

<img src="docs/readme/banner.en.svg" alt="servmgrbox: Linux servers over SSH, in one desktop app" width="100%">

**English** · [Română](README.ro.md) · [Русский](README.ru.md)

<br/>

**A desktop control panel for Linux servers over SSH.**

Terminal, files, services, containers, logs and tunnels in one window.<br/>
Nothing to install on the servers: SSH is enough.

<br/>

![Status](https://img.shields.io/badge/status-in%20development-1FB57A?style=flat-square)
![Platforms](https://img.shields.io/badge/platforms-macOS%20%7C%20Windows%20%7C%20Linux-0B1F1A?style=flat-square)
![License](https://img.shields.io/badge/license-MIT-FFC83D?style=flat-square)
![Rust](https://img.shields.io/badge/Rust-1.89%2B-B7410E?style=flat-square&logo=rust&logoColor=white)
![Tauri](https://img.shields.io/badge/Tauri-2-24C8DB?style=flat-square&logo=tauri&logoColor=white)
![TypeScript](https://img.shields.io/badge/TypeScript-6.0-3178C6?style=flat-square&logo=typescript&logoColor=white)
![Vite](https://img.shields.io/badge/Vite-8-646CFF?style=flat-square&logo=vite&logoColor=white)
![Vue](https://img.shields.io/badge/Vue-3.5-4FC08D?style=flat-square&logo=vuedotjs&logoColor=white)
![SQLite](https://img.shields.io/badge/SQLite-003B57?style=flat-square&logo=sqlite&logoColor=white)

[Features](#features) · [How it works](#how-it-works) · [Decisions](#decisions) · [Tech stack](#tech-stack) · [Installation](#installation) · [Quick start](#quick-start) · [Development](#development) · [Project structure](#project-structure) · [Roadmap](#roadmap) · [License](#license)

</div>

---

> [!WARNING]
> The project is young. The bugs from section 1 of the [audit report](docs/AUDIT.md) (in Russian) that could cost access or data are fixed, but the app was checked mostly on test servers in containers. Start with a server you can afford to lose, and keep another way in and a backup. What was checked on each system is said under [Installation](#installation).

## Features

<table>
  <tr>
    <td width="50%" valign="top">
      <h3>Connections</h3>
      Sign in with a password, a key or ssh-agent, go through a chain of bastion hosts, import hosts from <code>~/.ssh/config</code>. A new or changed host key is shown before the connection goes on.
    </td>
    <td width="50%" valign="top">
      <h3>Terminal</h3>
      In a panel at the bottom, beside any section of the same server. The terminals of other servers keep working, and their list opens at the bottom of the window. Before a tab closes the app finds out what is running in it and never interrupts a program silently; several pasted lines are shown first.
    </td>
  </tr>
  <tr>
    <td valign="top">
      <h3>Files and disks</h3>
      Browse and edit files over SFTP, upload and download folders, change permissions and owners. A separate screen shows every disk once and, when asked, measures what takes the space: folders of any depth, large files, deleted files a process still holds, Docker.
    </td>
    <td valign="top">
      <h3>Containers</h3>
      Docker and Podman: containers, images, volumes, networks, logs and a shell inside a container. Docker Compose projects are found automatically and managed as a whole or by service.
    </td>
  </tr>
  <tr>
    <td valign="top">
      <h3>Server state</h3>
      CPU, memory, disks, network and load on one screen that refreshes itself and draws its charts from measurements. Processes and systemd services. Open ports: which addresses each one waits on, the program, service or container behind it, and who is connected. A bell in the header gathers the problems of all connected servers, whatever is open: disks, memory, load, failed services, containers. What could not be checked is named, not taken for healthy. The server list shows memory, the fullest disk, load and uptime of the connected servers, and the last known values of the others with their time. Every server has a card: who is responsible, where the backups are, what to be careful about. The app remembers what a server has, and the search finds whose site, database or port is where without connecting. One button goes over all servers and updates this. The server list moves to another computer as one encrypted file, without the passwords.
    </td>
    <td valign="top">
      <h3>Logs</h3>
      The systemd or syslogd log, services, containers, Compose and files in the same panel, with live follow, pause, search and severity. When some entries are not visible or lines may be missing, it says so. Nothing is left on the server after a log is closed.
    </td>
  </tr>
  <tr>
    <td valign="top">
      <h3>Administration</h3>
      Cron jobs with their next runs and the reason a job will not run. SSH keys with an answer whether the server accepts each of them. APT and apk packages: the plan is shown before a change, a removal that would cut off access is refused, and the outcome is known even when the connection was lost halfway. A reboot now or later, with an answer whether SSH will come back after it, and a wait until the server has really booted again. Cleanup of the journal, downloaded packages and leftover images. Users and groups with an answer whether each user can log in; a change to your own account that would lock you out is undone. UFW and firewalld rules, where a change that would lock you out is undone, pending updates, saved commands with live output, a stop that ends them on the server, and an exact outcome.
    </td>
    <td valign="top">
      <h3>Tunnels and secrets</h3>
      Local and remote SSH tunnels and a SOCKS5 proxy: a tunnel is called running only when it works, says why a connection did not get through, and comes back by itself after the link is lost. Passwords stay on your computer, in an encrypted file behind a master password, and the file locks itself when the app is not used.
    </td>
  </tr>
  <tr>
    <td colspan="2" valign="top">
      <h3>Help inside the app</h3>
      An article about every section, in Russian and English: what is shown, what changes on the server, when root is needed, what can go wrong and how to undo it. It opens beside the section, has a search and works without the internet.
    </td>
  </tr>
</table>

The app detects what each server has and explains what is missing. It is meant for Debian and Ubuntu, Fedora and RHEL, openSUSE, Arch and Alpine; package management works with APT and apk.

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

## Installation

Ready files are in the [releases](https://github.com/epythonic/servmgrbox/releases): the installer for macOS and a trial `.deb` for Linux, installed with `sudo apt install ./<file>`. The `.rpm`, the AppImage and the installer for Windows are built from the sources, as described below. What changes between versions is in the [changelog](CHANGELOG.md) (in Russian).

| System | File | What was checked |
| --- | --- | --- |
| macOS 13 or newer, Intel and Apple Silicon | `servmgrbox_<version>_universal.dmg` | The window and work with servers on Apple Silicon; never started on Intel |
| Linux x86_64 with WebKitGTK 4.1: Debian 12 or newer, Ubuntu 22.04 or newer, Fedora | `.deb`, `.rpm`, `.AppImage` | Installation on clean systems and the window on a virtual X11 screen; not checked on a real desktop or on Wayland |
| Windows 10 and 11, x64 | `servmgrbox_<version>_x64-setup.exe` | Not checked: nobody has opened the window on Windows yet, the [checklist](docs/WINDOWS-CHECK.md) (in Russian) is waiting |

The app is not signed with paid certificates, so the system warns at the first start:

- **macOS** says it cannot verify the developer. Open System Settings → Privacy & Security and press “Open Anyway”.
- **Windows** shows SmartScreen: “More info”, then “Run anyway”.

The AppImage takes the graphics libraries (`libGLESv2`) and FUSE from the system; without FUSE start it with `--appimage-extract-and-run`.

Trust the file only if you trust where it came from. `SHA256SUMS` lies next to the installer: `shasum -a 256 --ignore-missing -c SHA256SUMS` on macOS, `sha256sum --ignore-missing -c SHA256SUMS` on Linux, `Get-FileHash` in PowerShell.

The app does not look for updates. A new version is installed over the old one, and the servers and passwords stay.

## Quick start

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

A server with a real Docker inside is started separately, because it needs a container with full rights (`--privileged`): `./scripts/alpine-ssh-test-servers.sh up-docker`, port `2226`, the same user and password. `up` also starts a server with UFW (port `2224`) one with systemd and firewalld (port `2227`), and one that can be rebooted (port `2228`).

Scripts build the installers and put them into `release/`:

```bash
./scripts/release/build-macos.sh    # macOS, needs both Rust targets: aarch64- and x86_64-apple-darwin
./scripts/release/build-linux.sh    # Linux, in Docker on any system
```

The Windows installer is built by the `release-windows.yml` job in GitHub Actions, which starts only by hand.

## Development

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

Profiles and secrets live in the app's data folder, on macOS `~/Library/Application Support/io.github.epythonic.servmgrbox`. The original Serverbox keeps its data in another folder, so the two apps do not affect each other.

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
│   │   ├── lib.rs            # Tauri commands, errors, window
│   │   ├── ssh.rs            # connections, checking the host key, running commands
│   │   ├── command_guard.rs  # the border around the commands: a panic becomes an answer
│   │   ├── dial.rs           # the addresses of a server one by one, the local port, the memory of rejected logins
│   │   ├── server_path.rs    # a path on the server: the same whatever system the app runs on
│   │   ├── server_files.rs   # SFTP: the only place where a server path goes to the library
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
│   │   ├── file_transfer.rs  # uploading and downloading files and folders
│   │   ├── cron_jobs.rs      # cron jobs: the list, editing the crontab, which files cron skips
│   │   ├── cron_failure.rs   # the reason reading or changing a crontab was refused
│   │   ├── cron_schedule.rs  # validating cron schedules, describing them, the next runs
│   │   ├── authorized_keys.rs # SSH keys: the list, whether a key is accepted, adding and removing
│   │   ├── key_failure.rs    # the reason reading or changing the SSH keys was refused
│   │   ├── overview.rs       # connecting and the overview
│   │   ├── problems.rs       # the facts for the problem center: disks, memory, load, services, containers, fixes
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
│   │   ├── long_session.rs   # the own SSH sessions of terminals and logs
│   │   ├── terminal.rs       # terminals: input and output, what is running in one
│   │   ├── terminal_failure.rs # why a terminal did not open
│   │   ├── log_stream.rs     # following a log
│   │   ├── tunnels.rs        # tunnels and SOCKS5: shared SSH sessions, state, reconnecting
│   │   ├── servers.rs        # saved servers: saving, copying, deleting, which connections a change closes
│   │   ├── server_failure.rs # the reason a server was not saved
│   │   ├── ssh_config.rs     # ~/.ssh/config by the rules of OpenSSH
│   │   ├── private_keys.rs   # what the chosen key file is and whether it needs a passphrase
│   │   ├── credential_failure.rs # the reason the password vault was not opened or changed
│   │   ├── sealed_file.rs    # a file encrypted with a password: the vault and the server list
│   │   ├── server_list_file.rs # the server list in a file: export, preview, import
│   │   ├── server_list_failure.rs # the reason the server list was not exported or imported
│   │   ├── credentials.rs    # encrypted secrets
│   │   ├── server_summaries.rs # the last known state of the servers, forgotten together with the address
│   │   ├── inventory.rs      # the inventory of the servers and the visits that update it: system, sites, containers, services, ports
│   │   ├── migrations.rs     # database schema upgrades, step by step
│   │   ├── workspace.rs      # open tabs and appearance settings
│   │   ├── storage.rs        # SQLite
│   │   └── models.rs         # data models
│   └── icons/                # app icons
├── scripts/                  # SSH test servers, write-script checks in Docker, interface scenarios, installer builds (`release/`)
└── docs/
    ├── AUDIT.md              # known bugs and the work plan (in Russian)
    ├── brand/                # logos, mark, social preview images
    └── readme/               # README banners in three languages
```

## Roadmap

- [x] Audit of the original code
- [x] Cleanup, a logo and a README of its own
- [x] Its own name and identifier
- [x] Update the dependencies with known vulnerabilities
- [x] Fix the bugs that can cost access or data
- [x] SOCKS5 on macOS
- [ ] Automated tests and CI
- [x] Split `providers.rs` into modules
- [x] Move the interface to Vue 3
- [x] Its own installer builds

Details and the order of work are in the [audit report](docs/AUDIT.md).

## License

[MIT](LICENSE). Based on Serverbox 1.0.7; the license file names the authors of the original code.
