/** Статья «Проблемы и сводка серверов» на английском. Написана по спецификациям server-problems, server-messages и server-summary. */
import { heading, list, text, type Blocks } from "../../article";

export const problems: Blocks = [
  text("The bell at the top shows how many problems were found on the connected servers. Press it to see the list, and press a problem to open the section where it is solved. The tab of the server and the section in the menu are marked too."),
  heading("What the app watches"),
  list(
    "Space and inodes on the disks: attention when more than 90% is used, critical when more than 95% is.",
    "Memory: less than 10% or less than 5% is available in three checks in a row. Used swap alone is not a problem.",
    "The 5-minute load average: more than two for one core.",
    "Services of systemd that have failed, and containers that are unhealthy or keep restarting.",
    "Security fixes and a needed reboot: these are notices and are not counted by the bell.",
  ),
  heading("When it checks"),
  text("Right after the connection, then once a minute, and updates and the reboot every 30 minutes. After your actions on a server the check runs at once. The app does not connect to the other servers."),
  text("While the window is not visible, the disks, the memory, the load, the services and the containers are checked every 5 minutes. The app asks nothing then: if the connection is lost and the login needs the master password or ssh-agent, the server waits until you are back. You can switch these checks off in the settings. When the app is closed, there are no checks."),
  heading("Messages"),
  text("The {=messages.tab.messages} tab shows what happened and how it ended, also while you were away. A dot on the bell means that there are new ones. Press a message to open its server: the app does not connect to it by itself."),
  list(
    "What repeats within an hour is counted in one message.",
    "“What happened next is unknown” means that the server is disconnected or does not answer: the app does not know whether the problem is over.",
    "A lost connection is told after two failed checks in a row. The reason may be the network of this computer: when no server answers, there is one message.",
    "There are no messages about fixes and reboots.",
  ),
  text("Messages are kept for 30 days, a thousand at most. They are erased together with the server and when its address changes, and all at once with {=messages.clear.button}. Nothing changes on the servers."),
  heading("Why a problem does not go at once"),
  text("To keep a warning from flickering, it stays until the value moves away from the limit: a disk that is 91% full stops being a problem below 85%."),
  heading("What “not checked” means"),
  text("The server did not answer, or root is needed, and the app runs nothing as root on a schedule. It does not mean that all is well: the list says what was not checked and why."),
  heading("How to hide one"),
  text("A problem that is known and not important can be hidden. It comes back if it gets worse, and if it ends and happens again, it is shown as a new one."),
  heading("The state in the list of servers"),
  text("Connected servers show their memory, the fullest disk, the load and the uptime of now. The others show what was last known, and the row begins with the time it was received. If you change the address of a server, what was known about it is erased: another machine may stand behind the new address."),
];
