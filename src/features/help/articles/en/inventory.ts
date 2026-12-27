/** Статья «Опись серверов» на английском. Написана по спецификациям server-inventory, server-profiles. */
import { heading, list, text, warning, type Blocks } from "../../article";

export const inventory: Blocks = [
  text("The app remembers what every server has: the system, the sites, the containers, the services and the open ports. So you can find whose site or database is where without connecting."),
  heading("How to search"),
  list(
    "The field in the server list and the command palette look through the name, the address, the group, the tags, the card, the notes and the inventory. The keyboard layout does not matter.",
    "The words may be found in different places: `acme postgres` finds the servers of the group `acme` that have PostgreSQL.",
    "A number finds a whole port: `80` does not show a server where only 8080 is open.",
    "Under a server that was found it says what matched and as of what time.",
    "If nothing was found, the app says for how many servers the inventory was not read or is incomplete.",
  ),
  heading("When it is read"),
  text("Once after you connect to a server, a couple of seconds later and part by part. The reading changes nothing, and the app runs nothing as root on its own. If a part could not be read, what was known stays with its time, and the reason stands next to it."),
  text("The button with the letter “i” in the server list opens the whole inventory of a server. You do not need to connect for that."),
  heading("Updating all servers at once"),
  text("The button {=inventory.sweep.start} in the server list goes over all servers, four at a time at most: it connects, reads and disconnects. One server takes a minute at most. No tabs appear, the order of the list stays, and it never starts by itself. Meanwhile you can work in any section or stop it: what was read is kept."),
  list(
    "The master password is asked before the start and only if it is needed. There are no questions in the middle.",
    "An unknown or changed key of a server is not accepted: the server is skipped, and the decision is yours. A changed key stands first in the result.",
    "A server that rejected the login is not visited again until you connect to it yourself or save new login details. So the update does not get your address blocked.",
    "If a jump host did not let the app in, the servers behind it are skipped without an attempt.",
    "Servers that use the SSH agent are visited one at a time, and you are told how many there are before the start. If the agent refuses or stays silent, the rest of them are skipped.",
    "The result names every server that was not updated and the reason. Press the name to open the server.",
  ),
  heading("When root is needed"),
  text("Without root the containers, the programs of others behind the ports and closed settings files may not be visible. A connected server then has the button {=inventory.asRoot}: it reads only what is missing. The command run as root stays in the log of the server."),
  heading("What the app will not find"),
  list(
    "Sites are looked for in the active settings of nginx and Apache on the server itself and in the Traefik labels of containers. The app does not see Caddy, settings inside containers, or names given by an expression.",
    "Conditions in the settings of Apache are not evaluated: a name from a block that is switched off may get into the list.",
    "The app does not check whether a name leads to this server or whether the site works.",
    "Services are read only from systemd: those that run, have failed, or start with the server.",
    "Each part keeps 500 records at most. If there are more, it says so.",
  ),
  warning("The inventory and the cards are kept in the database of the app without encryption. There are no passwords, container variables or contents of settings in it, but it shows what your servers have. Turn on disk encryption."),
  text("If you change the address, the port or the jump host, the inventory is forgotten: there may be another machine behind the new address. The card stays."),
];
