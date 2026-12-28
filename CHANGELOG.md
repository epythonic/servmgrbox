# Changelog

The version number is the same as in the app and in the installer. Dates are year-month-day.

## 2.2.0 — unreleased

After this version has opened the data of the app, version 2.1.1 cannot open them. Keep a copy if you may want to go back.

### New

- Messages: what happened to the connected servers and how it ended, even while you were away. A service that failed at night and came up again, a disk that filled up, a lost connection. They stand next to the present problems under the same bell, which marks the new ones; a message opens its server. They are kept for 30 days and can be deleted all at once.
- Switching a server from a password to an SSH key with one button, in the SSH keys section and in the menu of the server. Choose a key of this computer or of ssh-agent, or let the app create one. The app puts the public half on the server, logs in with the key to check it, and only then changes the settings. If anything fails, it goes on using the password and takes the key back. The password on the server keeps working.

### Changed

- Connected servers are also checked while the window is not visible: every 5 minutes, without root and without questions. This can be switched off in the settings.
- A pop-up about a critical problem that appeared while the window was not visible waits until you are back.

## 2.1.1 — 2026-12-28

The oldest part of the code, the one that talks to servers, is written anew. The sections work as before; what you may notice is listed here.

### Changed

- The icons are drawn anew.
- Screens that open at the same moment share one login. A wrong password is counted by the server once, and ssh-agent asks once.
- A transfer is checked as a whole before the first file is written. What cannot be downloaded, such as a link that leads nowhere, is named at once, not halfway through a folder.
- The window may ask the system only for what the app really uses.

### Fixed

- Downloading a named pipe, a socket or a device no longer hangs: the refusal comes at once.
- Two folders whose names differ only in case are no longer mixed on a disk that ignores case. A file that appears at the destination during a download is not replaced.
- An action that waited for a connection, or was opening it, does not run after you disconnect the server.
- A connection that was lost without a word is closed at once. Before, closing it could take up to 35 seconds.
- Cancelling the first action on a server behind a jump host no longer breaks the connection, and a saved command there really stops.
- A server whose name contains “otp” is no longer taken for one that asks for a second factor.

## 2.1.0 — 2026-12-28

### New

- If a server rejects a login, the connect card says who tried to log in and how, what the server accepts and what to check. Its buttons open the form right at the field to correct, or with another way to log in. A way the server does not accept is no longer tried in vain.
- Server card: who is responsible, hosting and payment, where the backups are, when they were last checked, and a caution. The caution is shown in the server list and above every section, even when the terminal is maximized. The search in the list covers these fields too.
- Server inventory: the app remembers the system, the sites from nginx, Apache and Traefik, the containers, the services and the open ports of every server you have connected to. The server list and the command palette search it without connecting: whose site is where, where PostgreSQL runs, where a port is open. A button in the list shows the inventory; what needs root is read only when you ask.
- The “Update the inventory” button goes over all servers, at most four at a time: it connects, reads and disconnects. It asks nothing on the way and accepts no server keys. A server that rejected the login is left alone until you correct the login. The result names every server that was not updated, with the reason.
- The server list can be exported to a file and imported on another computer: the “⋯” menu next to “Add server”. The file is always encrypted with your password and holds no saved server passwords. An import first shows what is in the file and only adds new servers: the ones you have do not change.
- Problem center: the bell in the header gathers the problems of all connected servers: a full disk, low memory, high load, failed services, troubled containers, waiting security fixes and reboots. The tab and the section with a problem are marked, a new critical one brings a message, and what you do not need can be hidden.
- The state of the servers in their list: memory, the fullest disk, load, uptime and the number of problems for connected servers, and the last known values with their date and time for the others.
- Help inside the app: an article for every section and eight general ones, in Russian and English, with a search and without the internet. It opens at the bottom of the left menu, with F1 and from the command palette, and stands next to the section without getting in the way.
- Login through ssh-agent: the private key stays with the agent, a password manager or a hardware token, and the app gets only a signature. The key is chosen in the server form; the address of the agent is also taken from `~/.ssh/config`. Such a login needs no master password.
- A terminal menu on right click: copy, paste, select all and clear, with the keys next to them.
- The password vault locks itself when the app is not used for 30 minutes. The delay can be changed or turned off in the passwords window. Open connections stay, but a tunnel that loses its connection after the locking does not come back without the master password.

### Changed

- The bottom panel shows the terminals and logs only of the server whose tab is chosen. Before, a terminal of one server could stand under the tab of another, and it was easy to run a command in the wrong place. The terminals and logs of other servers go on working; their number and list are in the bottom line of the window. A log of one server can no longer be kept on the screen next to a section of another.
- Switching to a server tab no longer moves the input to its terminal: a terminal gets it when you choose or open it yourself.
- When you close the app, it also asks about connected servers, running tunnels and an inventory update in progress. Before, `Cmd+Q` or the window button cut them off silently. There is always one question for everything. If nothing is open, the app closes at once, and connections alone do not hold up a shutdown of the Mac.

### Fixed

- The “Settings” line in the command palette opens the settings: before, it did nothing.
- The question about stopping a container that is removed when it ends now says that the container will disappear: before, it promised that the container could be started again.
- On macOS, text in `htop`, `tmux` and `vim` with the mouse on can be selected while holding Option: before, it could not be selected or copied.
- On macOS, the app also asks about running programs and actions when it is quit from the Dock, on logout and on shutdown: before, it closed silently and cut them off.
- The terminal says when copying or pasting did not work.

## 2.0.0 — 2026-12-26

The first public version of servmgrbox.

### New

- The interface in Russian and English, a light and a dark theme, a tab for every server, a command palette.
- The terminal and the logs in a bottom panel: they are open beside any section.
- The “Maintenance” and “Security updates” sections: a delayed reboot, cleanup, automatic updates.
- Tunnels: local, remote and a SOCKS5 proxy, with the connection restored.
- Saved commands with live output and a stop.
- A server form with an import from `~/.ssh/config` and a check of the key before connecting.
- The password vault can be locked, reset and given a new master password without closing the connections.

### Safer

- Files on a server are replaced as a whole: a lost connection does not leave half a file.
- A firewall change that can cut off access is undone by itself if the server stops letting you in.
- Packages change only by the plan you were shown, and dangerous actions name their consequences beforehand.
- The key of a server is compared with `~/.ssh/known_hosts`, shared with OpenSSH.

### Connecting

- All addresses of a server are tried: a broken IPv6 no longer gets in the way of connecting over IPv4.
- A server that refuses connections for a while after wrong passwords is explained.
- A failure inside the app is called an error and does not stop the rest of the work.

### Files

- An entry whose name is not in UTF-8 is counted instead of being shown under a wrong name.

### macOS

- The window has the system frame: rounded corners and real window buttons. The green button opens the window in full screen instead of enlarging it; a double click on the header enlarges it.

### Linux

- The window opens at its own size in the middle of the screen.

### Windows

- Files on a server are saved and uploaded, and a name with a backslash does not lead to another file.
- A folder with names that are not in UTF-8 does not close the app.
