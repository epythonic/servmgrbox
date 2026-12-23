/** Проверки черновиков форм: набранное переживает перерисовку и не попадает в чужую форму. */
import { beforeEach, describe, expect, it } from "vitest";
import { applyDrafts, captureDrafts, captureFocus, restoreFocus } from "./form-drafts";

/** Разметка формы пользователя так, как её рисует экран: с исходными значениями. */
const userForm = (name = "", shell = "/bin/sh", admin = false) => `
  <form data-form="user">
    <input name="name" value="${name}">
    <select name="shell"><option value="/bin/sh"${shell === "/bin/sh" ? " selected" : ""}>sh</option><option value="/bin/bash"${shell === "/bin/bash" ? " selected" : ""}>bash</option></select>
    <input type="checkbox" name="admin"${admin ? " checked" : ""}>
    <textarea name="note"></textarea>
  </form>`;

/** Перерисовывает экран, как это делает старый код: разметка заменяется целиком. */
function redraw(html: string): void {
  document.body.innerHTML = html;
}

/** Поле формы по имени. */
function field<T extends HTMLElement>(name: string): T {
  const found = document.querySelector<T>(`[name="${name}"]`);
  if (!found) throw new Error(`no field ${name}`);
  return found;
}

/** Пользователь заполняет форму. */
function fillIn(): void {
  field<HTMLInputElement>("name").value = "deploy";
  field<HTMLSelectElement>("shell").value = "/bin/bash";
  field<HTMLInputElement>("admin").checked = true;
  field<HTMLTextAreaElement>("note").value = "for CI";
}

describe("form drafts", () => {
  beforeEach(() => redraw(userForm()));

  it("give back what was typed when the same form is drawn again", () => {
    fillIn();
    const drafts = captureDrafts(document.body, new Set(["user"]));
    redraw(userForm());
    expect([...applyDrafts(document.body, drafts)]).toEqual(["user"]);
    expect(field<HTMLInputElement>("name").value).toBe("deploy");
    expect(field<HTMLSelectElement>("shell").value).toBe("/bin/bash");
    expect(field<HTMLInputElement>("admin").checked).toBe(true);
    expect(field<HTMLTextAreaElement>("note").value).toBe("for CI");
  });

  it("leave alone a form the user did not touch", () => {
    fillIn();
    expect(captureDrafts(document.body, new Set(["server"]))).toEqual([]);
  });

  it("do not put a draft into a form opened for another record", () => {
    fillIn();
    const drafts = captureDrafts(document.body, new Set(["user"]));
    redraw(userForm("backup", "/bin/bash", true));
    expect(applyDrafts(document.body, drafts).size).toBe(0);
    expect(field<HTMLInputElement>("name").value).toBe("backup");
    expect(field<HTMLTextAreaElement>("note").value).toBe("");
  });

  it("do nothing when the form is gone", () => {
    fillIn();
    const drafts = captureDrafts(document.body, new Set(["user"]));
    redraw("<p>list</p>");
    expect(applyDrafts(document.body, drafts).size).toBe(0);
  });

  it("tell apart fields that share a name", () => {
    redraw('<form data-form="firewall"><input type="radio" name="effect" value="allow" checked><input type="radio" name="effect" value="deny"></form>');
    const [, deny] = [...document.querySelectorAll<HTMLInputElement>('[name="effect"]')];
    if (deny) deny.checked = true;
    const drafts = captureDrafts(document.body, new Set(["firewall"]));
    redraw('<form data-form="firewall"><input type="radio" name="effect" value="allow" checked><input type="radio" name="effect" value="deny"></form>');
    applyDrafts(document.body, drafts);
    expect([...document.querySelectorAll<HTMLInputElement>('[name="effect"]')].map((item) => item.checked)).toEqual([false, true]);
  });

  it("put the cursor back where it was", () => {
    const note = field<HTMLTextAreaElement>("note");
    note.value = "for CI";
    note.focus();
    note.setSelectionRange(2, 4);
    const focus = captureFocus(document.body);
    const drafts = captureDrafts(document.body, new Set(["user"]));
    redraw(userForm());
    applyDrafts(document.body, drafts);
    restoreFocus(document.body, focus);
    const redrawn = field<HTMLTextAreaElement>("note");
    expect(document.activeElement).toBe(redrawn);
    expect([redrawn.selectionStart, redrawn.selectionEnd]).toEqual([2, 4]);
  });

  it("remember no cursor outside a form", () => {
    redraw('<input name="search"><form data-form="user"><input name="name"></form>');
    field<HTMLInputElement>("search").focus();
    expect(captureFocus(document.body)).toBeNull();
  });
});
