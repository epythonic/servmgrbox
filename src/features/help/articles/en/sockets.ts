/** Статья «Порты и соединения» на английском. Написана по спецификации sockets. */
import { list, text, type SectionArticle } from "../../article";

export const sockets: SectionArticle = {
  shows: [
    text("The open TCP and UDP ports of the server, the addresses they wait on, the programs, the owners and the connections. A separate list shows where the server itself connects to. Everything comes from `/proc/net`."),
    list(
      "The port that the app is connected through is marked.",
      "A port of a container is marked only if the server shows it.",
      "If a port has many remote addresses, not all are named, but the totals are complete.",
      "While you are looking at the screen, it reads the list again every 10 seconds.",
    ),
    text("The screen does not know whether a request from the network reaches a port: the firewall decides that too, see {@firewall}."),
  ],
  changes: [
    text("This section changes nothing on the server."),
    list(
      "{=sockets.details.openService} and {=sockets.details.openContainer} only open another section.",
      "{=sockets.details.openTunnel}: opens the form in the {@tunnels} section with the target filled in. Without your consent no tunnel is created or started.",
    ),
  ],
  root: [
    text("The list of ports and connections is read without root. Only root sees the names of the programs of other users: without it the screen says why they are missing."),
    text("The app does not read the names through sudo at every refresh. It does so when a port appears whose program has not been asked about, or when you refresh the screen yourself. After sudo refuses, the schedule does not try again."),
  ],
  risks: [
    list(
      "The address “all” does not mean that the port is open to the internet. The app does not check that and does not call a port so.",
      "If a reading fails, the screen keeps the previous list with the time when it was read.",
      "The name of a program of another user may be older than the list itself: the details of the port give the time of reading.",
    ),
  ],
  undo: [text("There is nothing to undo: the section only reads. A port is closed where its program or its rules are managed: {@services}, {@containers}, {@firewall}.")],
};
