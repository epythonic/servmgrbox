/** Статья «Процессы» на английском. Написана по спецификации processes. */
import { list, text, warning, type SectionArticle } from "../../article";

export const processes: SectionArticle = {
  shows: [
    text("The processes that the server shows to the user of the connection. They are read from `/proc`, the program `ps` is not needed."),
    list(
      "While the section is open and the window is visible, the list is refreshed every 5 seconds.",
      "The processor load is counted between the last two readings. 100% is one core.",
      "For the chosen process you see the command, the parent, the systemd service and, if available, the working folder and the program file. The app does not read environment variables.",
    ),
  ],
  changes: [
    list(
      "{=processes.actions.end} sends the TERM signal: the process can save its data, or it may not obey.",
      "{=processes.actions.kill} sends the KILL signal: the process stops at once.",
    ),
    text("The app first asks for consent, sends the signal once and checks what became of the process. If another process has taken the number, no signal is sent."),
  ],
  root: [text("Not needed to look. To end a process of another user, the app takes root through sudo. If the server hides the processes of others, the screen says so. More: {@root}.")],
  risks: [
    warning("If your connection goes through the process, the link may drop after the signal, and you may not be able to log in again. The app warns about this separately."),
    warning("After a forced end, the unsaved data of the process is lost."),
    list(
      "The app sends no signals to PID 1 or to kernel threads.",
      "If the connection dropped while sending, it is unknown whether the signal arrived. The app does not send it again.",
    ),
  ],
  undo: [text("An ended process cannot be brought back, it can only be started again. A systemd service is started in the section {@services}. It may also raise the ended process by itself.")],
};
