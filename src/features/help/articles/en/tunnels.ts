/** Статья «Туннели» на английском. Написана по спецификации tunnels. */
import { list, text, warning, type SectionArticle } from "../../article";

export const tunnels: SectionArticle = {
  shows: [
    text("The tunnels of this server saved in the app: the kind, where it leads from and to, the state, the number of connections and the last refusal. There are three kinds:"),
    list(
      "{=tunnels.kinds.local.name}: a port of this computer leads to a service that the server sees.",
      "{=tunnels.kinds.socks.name}: programs on this computer reach the network through the server.",
      "{=tunnels.kinds.remote.name}: a port of the server leads to a service on this computer or next to it.",
    ),
    text("The states change on the screen by themselves. Tunnels work only while the app is open and the server is connected."),
  ],
  changes: [
    list(
      "{=tunnels.add} and {=tunnels.details.edit}: the settings are saved in the app. A running tunnel restarts after an edit, and its connections break.",
      "{=tunnels.details.start}: the tunnel begins to accept connections. A remote tunnel takes a port on the server.",
      "{=tunnels.details.stop}: the connections break and the port is freed.",
      "{=tunnels.details.remove}: after a confirmation the tunnel stops, and its settings are erased.",
    ),
    text("Tunnels do not change the files or the settings of the server."),
  ],
  root: [text("Root is not needed. Whether forwarding is allowed is decided by the sshd settings of the server.")],
  risks: [
    warning("If a tunnel accepts not only from this computer or server, anyone who can reach it over the network can connect. The app asks for a separate consent."),
    list(
      "A SOCKS5 proxy accepts only from this computer and asks for no password.",
      "The app checks a remote tunnel against the server. If the port opened wider than asked, the tunnel stops. If narrower, the screen says so.",
      "If the addresses on the server could not be learned, the width is not checked, and the screen says so.",
      "After a lost connection the tunnel reconnects by itself, but not after a rejected login, a question about the server key or a login the agent did not sign.",
      "Disconnecting from the server and closing its tab stop the tunnels. The app asks first and names the running ones.",
    ),
  ],
  undo: [text("The {=tunnels.details.stop} button stops a running tunnel. A removed tunnel cannot be brought back: you have to set it up again. Stopping does not undo what programs have already done through the tunnel.")],
};
