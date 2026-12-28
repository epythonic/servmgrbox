/** Статья «Данные приложения» на английском. Написана по спецификациям workspace-state, credential-vault, host-keys, server-summary, server-messages, remote-files, server-list-file. */
import { heading, list, text, type Blocks } from "../../article";

export const appData: Blocks = [
  heading("On your computer"),
  list(
    "`servmgrbox.sqlite3` — servers with their cards and notes, tunnels, saved commands, open tabs, settings, hidden problems, messages about the servers, what was last known about the servers and their inventory. There are no passwords in it, but it is not encrypted.",
    "`servmgrbox.credentials` — passwords, passphrases of keys and sudo passwords, encrypted with the master password.",
    "`~/.ssh/known_hosts` — the keys of servers. It is a file of OpenSSH, and the app adds to it when you agree.",
  ),
  text("The first two files are in the data folder of the app, `io.github.epythonic.servmgrbox`: on macOS in `~/Library/Application Support`, on Linux usually in `~/.local/share`, on Windows in `%LOCALAPPDATA%`. To move the app to another computer, close it and copy both. Key files are moved separately."),
  heading("The server list in a file"),
  text("The list can be saved to one file: in case the disk fails, or to move it to another computer or pass it to a colleague. The “⋯” menu on the server list offers {=servers.file.export} and {=servers.file.import}"),
  list(
    "The file holds the name, address, port, user, way to log in, jump host, group, tags, notes and card of every server. The path to a key in the home folder is written with `~`.",
    "There are no server passwords, key passphrases or sudo passwords in it, and no key files, tunnels, saved commands, inventory or server keys either. A password written in the notes or in a card does go with them.",
    "The file is always encrypted with a password you make up. The app does not remember it, and a forgotten one cannot be recovered: the list has to be exported again. Do not pass the password together with the file.",
  ),
  text("An import first shows what is in the file, and it only adds. It does not change a server that is already here, even if the file describes it differently. A server counts as already here if it was imported from the same list, was exported from here, or has the same address, port, user and jump host. New servers appear all at once or not at all, and the app does not connect to them. An import cannot be undone as a whole: servers you do not need are deleted one by one."),
  text("After an import, enter the passwords in the settings of the servers and check that the key files are on this computer. Server keys are not in the file: if a server is not in `~/.ssh/known_hosts` on this computer, the app shows its key on the first connection and asks whether to trust it."),
  heading("On servers"),
  list(
    "The app installs no permanent programs or services on a server.",
    "When it changes a file, it puts a temporary folder next to it, with a name that begins with `.servmgrbox-`, and removes it after the replacement. If the earlier content could not be put back, the folder with the copy stays, and the app names the path to it.",
    "Commands run through sudo usually stay in the log of the server.",
  ),
  heading("On the internet"),
  text("The app sends nothing about you or your servers anywhere. Over the network it connects to your servers by SSH and, through tunnels, to what you have named yourself. The help is inside the app and works without a network."),
];
