<div align="center">

<img src="docs/readme/banner.en.svg" alt="servmgrbox: Linux servers over SSH, in one desktop app" width="100%">

**English** · [Română](README.ro.md) · [Русский](README.ru.md)

**A desktop control panel for macOS and Linux servers over SSH.**

The app runs on macOS and Linux and manages Linux servers.<br/>
Nothing to install on the servers: SSH is enough.

[![Download](https://img.shields.io/badge/download-releases-1FB57A?style=flat-square)](https://github.com/epythonic/servmgrbox/releases)
![macOS | Linux](https://img.shields.io/badge/platforms-macOS%20%7C%20Linux-0B1F1A?style=flat-square)
[![MIT](https://img.shields.io/badge/license-MIT-FFC83D?style=flat-square)](LICENSE)

</div>

![Overview of a server with a terminal below it](docs/readme/screenshot-overview.png)

> [!WARNING]
> The project is young and was checked mostly on test servers in containers. Start with a server you can afford to lose, and keep a backup and another way in.

## Features

- **Connections.** A password, a key or ssh-agent, one button to move a server from a password to a key, a chain of bastion hosts, import from `~/.ssh/config`. A new or changed host key is shown before the connection goes on.
- **Terminal and logs.** In a panel below any section. The app asks before it closes a terminal with a running program.
- **Server state.** CPU, memory, disks, processes, services and open ports. One bell gathers the problems of all connected servers and tells what happened while you were away.
- **Server list.** Groups, notes and cautions. The search finds whose site, database or port is where, even without connecting.
- **Files and disks.** Browse, edit, upload and download over SFTP; find out what takes the space.
- **Containers.** Docker, Podman and Docker Compose projects.
- **Administration.** Packages, cron, users, SSH keys, UFW and firewalld, security updates, reboots, saved commands. A firewall change that would lock you out is undone.
- **Tunnels.** Local, remote and SOCKS5, restored after the link is lost.
- **Passwords.** On your computer only, in a file encrypted with a master password.

It is meant for Debian, Ubuntu, Fedora, RHEL, openSUSE, Arch and Alpine; packages are managed with APT and apk. The interface and the built-in help are in English and Russian.

| Servers | Containers |
| --- | --- |
| ![The server list with memory, disk and load](docs/readme/screenshot-servers.png) | ![The containers of a server](docs/readme/screenshot-containers.png) |

## Installation

Download the file from the [releases](https://github.com/epythonic/servmgrbox/releases).

| System | File | What was checked |
| --- | --- | --- |
| macOS 13 or newer | `.dmg` | Works on Apple Silicon; never started on Intel |
| Debian 12, Ubuntu 22.04 or newer, x86_64 | `.deb`, trial build | Installs and opens on a virtual screen; not checked on a real desktop |

- **macOS:** the app is not signed with an Apple certificate, so the system stops the first start. Open System Settings → Privacy & Security and press “Open Anyway”.
- **Linux:** run `sudo apt install ./servmgrbox_<version>_amd64.deb` in the folder with the file.

There is no installer for Windows: nobody has opened the app there yet. The app does not look for updates; a new version is installed over the old one, and the servers and passwords stay. What changes between versions is in the [changelog](CHANGELOG.md).

## Build from source

You need Node.js, Rust 1.89 or newer and the [Tauri 2 system dependencies](https://v2.tauri.app/start/prerequisites/).

```bash
git clone https://github.com/epythonic/servmgrbox.git
cd servmgrbox
npm install
npm run tauri dev
```

The architecture, the test servers, the checks and the installer builds are described in the [development guide](docs/DEVELOPMENT.md).

## License

Free to use, change and share, also commercially. The only condition: keep the [license file](LICENSE) (MIT) with its link to this project in every copy.
