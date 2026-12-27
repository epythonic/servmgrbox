/** Статья «Данные приложения» на английском. Написана по спецификациям workspace-state, credential-vault, host-keys, server-summary, remote-files. */
import { heading, list, text, type Blocks } from "../../article";

export const appData: Blocks = [
  heading("On your computer"),
  list(
    "`servmgrbox.sqlite3` — servers with their cards and notes, tunnels, saved commands, open tabs, settings, hidden problems, what was last known about the servers and their inventory. There are no passwords in it, but it is not encrypted.",
    "`servmgrbox.credentials` — passwords, passphrases of keys and sudo passwords, encrypted with the master password.",
    "`~/.ssh/known_hosts` — the keys of servers. It is a file of OpenSSH, and the app adds to it when you agree.",
  ),
  text("The first two files are in the data folder of the app, `io.github.epythonic.servmgrbox`: on macOS in `~/Library/Application Support`, on Linux usually in `~/.local/share`, on Windows in `%LOCALAPPDATA%`. To move the app to another computer, close it and copy both. Key files are moved separately."),
  heading("On servers"),
  list(
    "The app installs no permanent programs or services on a server.",
    "When it changes a file, it puts a temporary folder next to it, with a name that begins with `.servmgrbox-`, and removes it after the replacement. If the earlier content could not be put back, the folder with the copy stays, and the app names the path to it.",
    "Commands run through sudo usually stay in the log of the server.",
  ),
  heading("On the internet"),
  text("The app sends nothing about you or your servers anywhere. Over the network it connects to your servers by SSH and, through tunnels, to what you have named yourself. The help is inside the app and works without a network."),
];
