/** Статья «Пользователи» на английском. Написана по спецификации accounts. */
import { list, text, warning, type SectionArticle } from "../../article";

export const users: SectionArticle = {
  shows: [
    text("The users and groups of the server, network ones included: UID, folder, shell, groups, last login and whether the user can log in. The app does not get passwords or their hashes from the server."),
    text("While the screen is open, it is read again every 30 seconds. What the server did not report is shown as no data or unknown."),
  ],
  changes: [
    list(
      "{=accounts.newUser} and {=accounts.newGroup} add a record. An SSH key cannot be added for the new user here.",
      "{=accounts.details.groups}, {=accounts.details.password} and {=accounts.details.shell} change the chosen user. A new password does not lift a lock.",
      "{=accounts.details.lock}: closes the password and sets an expired account date, so that a key is refused too. Where there is no `usermod`, only the password may get closed, and the app says so.",
      "{=accounts.details.unlock}: gives the login back and removes the account expiry date, even one set before the lock. Without a password only the key login remains.",
      "{=accounts.details.remove}: removes a user or a group. The home folder is erased only with a separate tick.",
    ),
    text("For users from a network directory only the local groups change."),
  ],
  root: [text("The list is read without root. Only root sees whether a user can log in: while the screen is open, this is read through sudo, see {@root}. All changes need root.")],
  risks: [
    warning("A removed user and an erased folder cannot be brought back. The cron jobs stay and will pass to a new user with the same name."),
    list(
      "You cannot remove or lock root and the user of the connection, or remove a system account or a user with running processes.",
      "The app does not erase a folder of someone else, a shared, system or mounted one.",
      "A new SSH connection checks the groups and the shell of the user of the connection. If it does not get through or the agent did not sign the login, the app restores the previous value.",
      "If a change takes root rights away from the user of the connection, the app keeps it only with a separate consent.",
      "A new password for the user of the connection makes the one saved in the app invalid. The app asks about this separately.",
      "For other users the login after a change is not checked by a new connection.",
      "A lock does not end the open sessions.",
    ),
  ],
  undo: [
    list(
      "Unlocking lifts a lock, but the earlier account expiry date does not come back.",
      "Groups and the shell can be changed back with the same buttons.",
      "The app cannot restore the previous password: you can only set a new one.",
      "Removing a user or a group cannot be undone.",
    ),
  ],
};
