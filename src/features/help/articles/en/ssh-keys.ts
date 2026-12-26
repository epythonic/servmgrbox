/** Статья «SSH-ключи» на английском. Написана по спецификации authorized-keys. */
import { list, text, warning, type SectionArticle } from "../../article";

export const sshKeys: SectionArticle = {
  shows: [
    text("The keys from the `~/.ssh/authorized_keys` file of the user you connected with: kind, SHA-256 fingerprint, comment, restrictions and whether the key lets you in. Keys of other users are not here."),
    list(
      "The answer about each key follows from the rules of sshd and the settings of the server, the app makes no trial login.",
      "If the server does not run OpenSSH, the app does not say whether a key lets you in.",
      "Keys from other files and from `AuthorizedKeysCommand` are not shown.",
      "While the screen is open, the list is read again every 30 seconds.",
    ),
  ],
  changes: [
    list(
      "{=keys.add}: appends one line. If there is no file, creates it and the `~/.ssh` folder with access for the owner only. The same key is not added twice.",
      "{=keys.actions.remove}: after a question, takes out the line of this key. Identical lines are taken out together.",
    ),
    text("The other lines do not change. If the file changed on the server during the edit, nothing is written."),
  ],
  root: [text("Keys are read and changed without root. Only root sees the sshd settings: the app reads them through sudo when the section is first opened in a session and at your request. Without root they are called unknown.")],
  risks: [
    warning("By removing the last working key you can lose access to the server. The app checks this against the file on the server and asks separately."),
    list(
      "The key that the app logged in with is marked, and removing it needs your consent. The open connection does not break after that.",
      "If that key could not be identified, the question warns that the one being removed may be it.",
      "The app does not try to log in with a new key. Check the login yourself before you remove the old one.",
      "A private key pasted by mistake is taken out of the field by the form and is not sent anywhere.",
    ),
  ],
  undo: [
    list(
      "An added key can be removed.",
      "A removed key can be added again, but you need its public part, for example from the `.pub` file, and its former options. The app keeps no copy.",
      "If writing fails, the app puts the previous file back. If that does not work, it names the path of a copy on the server.",
    ),
  ],
};
