/** Статья «Пакеты» на английском. Написана по спецификации packages. */
import { list, steps, text, warning, type SectionArticle } from "../../article";

export const packages: SectionArticle = {
  shows: [
    text("Installed packages, upgrades and repository search. The server needs APT or `apk`."),
    text("Upgrades are known from the repository lists on the server. The screen refreshes on its own but does not download those lists."),
  ],
  changes: [
    list(
      "{=packages.summary.refresh}: the server downloads the repository lists again. The packages do not change.",
      "{=packages.plan.submit.install}, {=packages.plan.submit.remove}, {=packages.plan.submit.upgrade}: change the selected package and whatever comes with it.",
      "{=packages.summary.upgradeAll}: packages are upgraded and the new ones they need are installed. Installed packages are not removed.",
      "{=packages.work.finish}: an interrupted installation is completed.",
    ),
    text("Settings files that you have changed are not replaced by an upgrade. The services of upgraded packages may restart."),
  ],
  root: [
    text("The list, the search and the plan are read without root. Updating the lists and any change of packages need root: {@root}."),
  ],
  risks: [
    steps(
      "The app shows the plan of the server: installs, upgrades and removals.",
      "After you agree, the plan is built again. If it is different, nothing changes.",
      "Afterwards the app rereads the packages and says what is left undone.",
    ),
    text("The app refuses to remove the SSH server, the package manager, your login shell, `sudo` if root comes through it, and essential packages. If it could not find out which packages these are, the plan warns about it. It does not protect other services that matter to you."),
    warning("Read the list of removals: other packages may go together with one. A started change cannot be interrupted, even by losing the connection."),
  ],
  undo: [
    list(
      "There is no rollback, and the app cannot bring back the previous version after an upgrade.",
      "An installed package can be removed. Check the plan: what was installed along with it may stay.",
      "A removed package can be installed again, but the repository may already offer a different version.",
    ),
  ],
};
