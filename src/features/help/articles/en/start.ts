/** Статья «Начало работы» на английском. Написана по спецификациям server-profiles, server-connection, app-shell, credential-vault. */
import { heading, list, steps, text, type Blocks } from "../../article";

export const start: Blocks = [
  text("The app manages Linux servers over SSH. Nothing has to be installed on a server: the access that the `ssh` command uses is enough."),
  heading("How to add a server"),
  steps(
    "On the list of servers, press {=servers.add}.",
    "Enter the address, the SSH port and the user. If `~/.ssh/config` already describes the server, the form can be filled in from there.",
    "Choose to log in with a password, with a key file or through an agent.",
    "If the user is not root and sudo asks for a password, fill in {=servers.form.sudo} too. What it is for is explained in {@root}.",
    "Press {=servers.form.saveConnect}.",
  ),
  text("On the first connection the app shows the fingerprint of the server key and asks whether to trust it. How to check it is explained in {@connection}. When you save the first password, the app asks you to think of a master password: see {@vault}."),
  heading("What is in the window"),
  list(
    "At the top are the tabs of the servers. A server has one tab, and the “+” button returns to the list.",
    "On the left are the sections of the server. If a section is not available, what the server lacks is written next to it.",
    "Terminals and logs of the server whose tab is chosen open at the bottom. The last line of the window says how many are open on other servers.",
    "The very last line is the operation bar: what the app is doing on the servers now. See {@operations}.",
    "The bell at the top gathers the problems of the connected servers. See {@problems}.",
  ),
  heading("What the app does not do on its own"),
  list(
    "It does not connect to servers when it starts: the tabs of the last time are opened, but you start the connection.",
    "It does not watch the servers while it is closed: nothing is installed on them.",
    "It changes nothing on a server unless you press a button.",
  ),
];
