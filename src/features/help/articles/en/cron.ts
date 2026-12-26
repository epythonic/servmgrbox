/** Статья «Cron» на английском. Написана по спецификации cron-jobs. */
import { list, text, warning, type SectionArticle } from "../../article";

export const cron: SectionArticle = {
  shows: [
    text("Scheduled jobs; the server needs cron. The app keeps rereading the user crontab, `/etc/crontab` and `/etc/cron.d`."),
    list(
      "The next run is calculated by the clock of the server.",
      "A job that the cron of this server will skip stays in the list with the reason.",
      "The crontabs of other users and systemd timers are not shown here.",
    ),
  ],
  changes: [
    text("Only the crontab of the connection user changes. The app only shows the system jobs."),
    list(
      "{=cron.add} and {=cron.actions.edit}: one line is written, the other lines stay as they were.",
      "{=cron.actions.disable}: the line stays in the file behind the mark `# SERVMGRBOX_DISABLED`.",
      "{=cron.actions.enable}: the mark is removed.",
      "{=cron.actions.delete}: the line disappears from the crontab. The app asks first.",
    ),
  ],
  root: [
    text("Not needed. If the user cannot see some system file, the screen names it. About the rights, see {@root}."),
  ],
  risks: [
    text("The app checks the schedule and that the command takes one line. It does not check whether the command itself will work."),
    list(
      "If the crontab was changed on the server while you were editing a job, nothing is written.",
      "If the cron of this server cuts a command at `%`, the form warns you before saving.",
      "If the connection was lost during the write, check the list before you try again.",
      "If installing fails, the app restores the old crontab or names the path of its copy.",
    ),
  ],
  undo: [
    list(
      "A disabled job can be enabled again.",
      "An added job can be deleted.",
      "The app keeps no history: after an edit or removal, type the old line again.",
    ),
    warning("Deleting a job cannot be undone. If you may need the job later, disable it."),
  ],
};
