/** Статья «Файрвол» на английском. Написана по спецификации firewall. */
import { list, steps, text, warning, type SectionArticle } from "../../article";

export const firewall: SectionArticle = {
  shows: [
    text("The rules of UFW or firewalld: which port, for whom and what is done with it. Above the list it says whether the firewall is on, whether the port of your SSH connection is open and what happens to the ports that are not in the rules."),
    list(
      "For firewalld, the zone that your connection falls into is shown.",
      "A rule that the app could not parse is shown the way the firewall itself prints it.",
      "Rules set directly in nftables or iptables are not here.",
    ),
    warning("These rules do not close the ports published by Docker containers."),
  ],
  changes: [
    list(
      "{=firewall.enable}: if the port of your SSH connection is not open, the app first adds a rule for it.",
      "{=firewall.disable}: the rules are kept but stop closing ports.",
      "{=firewall.add}: a deny is placed so that earlier allow rules do not cancel it.",
      "Removing a rule. Rules for outgoing and forwarded connections are only shown.",
    ),
    text("A rule of firewalld is written both to the running and to the permanent settings. The app does not reload firewalld itself: that would erase temporary rules that others have added."),
  ],
  root: [text("Always, even to read the rules. Without root the app says that the state is unknown: it does not mean that the firewall is off.")],
  risks: [
    text("The main danger is to lock yourself out. So enabling, a deny and the removal of an allow rule are checked while the firewall is on:"),
    steps(
      "The server prepares the undo itself: it fires after 120 seconds even if the connection is lost.",
      "The app changes the rule and connects by SSH anew twice in a row.",
      "If both connections get through, the undo is called off and the rule stays. If not, everything goes back to what it was.",
    ),
    text("If the login goes through an agent, it may ask for a confirmation twice. Without an answer the app puts the earlier rules back."),
    warning("Only the login from your computer to the port of your SSH connection is checked. The app cannot know whether other people and services have lost access."),
  ],
  undo: [
    list(
      "An added rule can be removed and a removed one added again. The app keeps no history of rules.",
      "After disabling, the rules stay, and the firewall can be enabled again.",
      "If the app says that the outcome is unknown, wait two minutes and refresh the screen: the server undoes a change that was not confirmed.",
      "If you can no longer log in, only the console of the server at its provider will help.",
    ),
  ],
};
