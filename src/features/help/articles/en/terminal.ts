/** Статья «Терминал» на английском. Написана по спецификации terminal. */
import { list, text, warning, type SectionArticle } from "../../article";

export const terminal: SectionArticle = {
  shows: [
    text("The shell of the user of the connection, or a command that another section has opened. Each terminal is a separate tab of the bottom panel with its own SSH connection."),
    list(
      "The panel shows the terminals of one server, the one whose tab is chosen at the top. The name of the server is written above the terminal.",
      "A terminal keeps working when you go to another section or server or collapse the panel. The bottom of the window says how many terminals and logs are open on other servers: click it to see the list and go to one of them.",
      "Going to the tab of a server does not put the input into its terminal: click the terminal or its tab first.",
      "The scrollback keeps up to 10,000 lines.",
      "Ctrl+C always goes to the program. Copy and paste with Cmd on macOS (Cmd+C, Cmd+V), and with Ctrl+Shift on Linux and Windows.",
      "A right click opens a menu: {=terminal.menu.copy}, {=terminal.menu.paste}, {=terminal.menu.selectAll}, {=terminal.clear}.",
      "In a program that takes the mouse itself (`htop`, `tmux`, `vim`), select text with a key held down: Option on macOS, Shift on Linux and Windows. Such a program does not get the right click.",
    ),
  ],
  changes: [text("The terminal itself changes nothing. The commands that you run in it do: the app does not check them and asks for no confirmation.")],
  root: [text("Not needed: the shell is started as the user of the connection. If a command calls sudo, the server asks for the password right in the terminal. More: {@root}.")],
  risks: [
    text("Before closing, the app finds out what is running in the terminal. If a program is running or it could not find out, it asks for consent. The same happens on disconnecting and on closing the app, on macOS also from the Dock, on logging out and on shutting down: a refusal cancels them. What else the app asks about before it closes: {@operations}."),
    warning("Closing a terminal can cut a program off halfway. It also interrupts background jobs in `bash`, but not in `ash` and `dash`."),
    list(
      "If the program does not tell pasting from typing, the app first shows the pasted lines: each would run at once.",
      "If the connection is lost, what became of the program is unknown.",
    ),
  ],
  undo: [text("The app cannot undo what a command has done. A closed terminal is not restored. If the shell has ended, the button {=terminal.newShell} opens a new one in the same tab. The button {=terminal.clear} only removes the text from the screen.")],
};
