/** Проверки разбора строк статьи: вставки, непонятные вставки и текст, похожий на разметку. */
import { describe, expect, it } from "vitest";
import { isArticleId, piecesOf } from "./article";

describe("a line of an article", () => {
  it("is divided into text, code, links and labels", () => {
    expect(piecesOf("Откройте {@firewall}, нажмите {=firewall.add} и прочитайте `/etc/ufw`.")).toEqual([
      { kind: "plain", text: "Откройте " },
      { kind: "article", id: "firewall" },
      { kind: "plain", text: ", нажмите " },
      { kind: "label", key: "firewall.add" },
      { kind: "plain", text: " и прочитайте " },
      { kind: "code", text: "/etc/ufw" },
      { kind: "plain", text: "." },
    ]);
  });

  it("keeps an unknown or unfinished insertion as text for the test of articles to find", () => {
    for (const line of ["{@nowhere} дальше", "{=firewall.add", "`ufw", "{count}"]) expect(piecesOf(line)).toEqual([{ kind: "plain", text: line }]);
  });

  it("keeps what looks like markup as text", () => {
    expect(piecesOf("<b>текст</b>")).toEqual([{ kind: "plain", text: "<b>текст</b>" }]);
  });

  it("knows the names of sections and of general articles", () => {
    expect(["ssh-keys", "app-data", "start"].every(isArticleId)).toBe(true);
    expect(isArticleId("toString")).toBe(false);
  });
});
