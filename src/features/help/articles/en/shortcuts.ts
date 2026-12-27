/** Статья «Клавиши» на английском. Написана по спецификациям app-shell, terminal, file-browser и разбору клавиш в src/app/shortcuts.ts. */
import { heading, list, text, type Blocks } from "../../article";

export const shortcuts: Blocks = [
  text("On macOS press Cmd instead of Ctrl unless it is said otherwise."),
  heading("In the whole window"),
  list(
    "`Ctrl+K` — search for servers and sections. On Linux and Windows the shell owns it in a terminal, press `Ctrl+Shift+K` there.",
    "`F1` — help about the current section, once more to close it. In a terminal the program on the server gets the key.",
    "`Ctrl` and the key to the left of 1 — show or collapse the bottom panel of this server. On macOS it is Ctrl too.",
    "`Ctrl++`, `Ctrl+-`, `Ctrl+0` — the scale: larger, smaller, normal.",
    "`Esc` — close the top window or menu.",
  ),
  heading("Tabs of servers and of the bottom panel"),
  list(
    "The left and right arrows move the focus, `Enter` chooses a tab, `Delete` closes it.",
    "`Alt` with an arrow moves the tab of a server.",
    "On the edge of the bottom panel the up and down arrows change its height.",
  ),
  heading("The menu of sections"),
  list(
    "The up and down arrows, `Home` and `End` move the focus.",
    "The right and left arrows open and close a group, `Enter` opens a section.",
  ),
  heading("Terminal"),
  list(
    "Copy and paste: `Cmd+C` and `Cmd+V` on macOS, `Ctrl+Shift+C` and `Ctrl+Shift+V` on Linux and Windows.",
    "`Ctrl+C` always goes to the program on the server.",
  ),
  heading("The file editor"),
  list("`Ctrl+S` — save on the server."),
];
