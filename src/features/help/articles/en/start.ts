/** Статья «Начало работы» на английском. Написана по спецификациям server-profiles, server-connection, app-shell, credential-vault. */
import { heading, list, steps, text, type Blocks } from "../../article";

export const start: Blocks = [
  text("The app manages Linux servers over SSH. Nothing has to be installed on a server: the access that the `ssh` command uses is enough."),
  heading("How to add a server"),
  steps(
    "On the list of servers, press {=servers.add}.",
    "Enter the address, the SSH port and the user. If `~/.ssh/config` already describes the server, the form can be filled in from there.",
    "Choose to log in with a password, with a key file or through an agent. You can move from a password to a key later too: the button {=keys.switch.title} in the section {@ssh-keys}.",
    "If the user is not root and sudo asks for a password, fill in {=servers.form.sudo} too. What it is for is explained in {@root}.",
    "Press {=servers.form.saveConnect}.",
  ),
  text("On the first connection the app shows the fingerprint of the server key and asks whether to trust it. How to check it is explained in {@connection}. When you save the first password, the app asks you to think of a master password: see {@vault}."),
  heading("The card of a server"),
  text("In the form of a server you can write down what the server itself will not tell: who is responsible for it, where it is rented, where the backups are and when they were checked. Every field is optional, nothing is sent to the server, and open connections stay open. The search in the server list looks through these fields too, and through what the app has read on the servers themselves: see {@inventory}."),
  list(
    "{=servers.card.caution} is shown in the server list and over every section of the server, even when the terminal takes the whole place. It does not get in the way and forbids nothing.",
    "The app does not check whether the backups really exist: the card says what you wrote.",
    "The card is kept without encryption. Write passwords only into the fields for passwords.",
  ),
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
