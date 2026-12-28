/**
 * Сценарии интерфейса: нажимают кнопки настоящего интерфейса и сверяют, что
 * показано на экране. Бэкенд подставной (fake-backend.js), поэтому здесь
 * проверяются диалоги, сообщения и аргументы команд, а не работа с сервером.
 *
 * Итог: панель в углу страницы и window.__uiScenarios
 *   { done: boolean, failed: number, results: string[], unmocked: string[] }
 */
(() => {
  const fake = window.__fake;
  const results = [];
  const report = { done: false, failed: 0, results, unmocked: [] };
  window.__uiScenarios = report;

  const $ = (selector) => document.querySelector(selector);
  const count = (selector) => document.querySelectorAll(selector).length;
  const text = (selector) => $(selector)?.textContent ?? "";
  const pause = (ms = 80) => new Promise((resolve) => setTimeout(resolve, ms));

  /** Записывает результат одной проверки. */
  const check = (name, ok, detail = "") => {
    results.push(`${ok ? "ok  " : "FAIL"} ${name}${ok || !detail ? "" : ` :: ${detail}`}`);
  };

  /** Ждёт, пока условие станет истинным; иначе сценарий останавливается с объяснением. */
  const until = async (condition, what, timeout = 3000) => {
    const started = Date.now();
    for (;;) {
      const value = condition();
      if (value) return value;
      if (Date.now() - started > timeout) throw new Error(`timed out waiting for ${what}`);
      await pause(20);
    }
  };

  const click = async (selector) => {
    const element = await until(() => $(selector), selector);
    element.click();
    await pause();
  };
  const fill = async (selector, value) => {
    const element = await until(() => $(selector), selector);
    element.value = value;
    element.dispatchEvent(new Event("input", { bubbles: true }));
    await pause(20);
  };
  const submit = async (selector) => {
    const form = await until(() => $(selector), selector);
    form.requestSubmit();
    await pause();
  };
  const pressEscape = async () => {
    window.dispatchEvent(new KeyboardEvent("keydown", { key: "Escape", bubbles: true }));
    await pause();
  };
  /** Кнопки вопроса операции: о ключе сервера и о мастер-пароле. */
  const agree = '[data-question="agree"]';
  const refuse = '[data-question="refuse"]';

  const editorArea = '[data-files="editor-text"]';
  const editorNotice = '[data-files="editor-notice"]';
  const editorConflict = '[data-files="editor-conflict"]';
  const editorText = () => $(editorArea)?.value;
  /** Строка записи в списке файлов. */
  const fileRow = (name) => `[data-files-entry="${name}"]`;
  /** Открывает файл в редакторе двойным щелчком по имени. */
  const openEditor = async (name = "app.conf") => {
    const button = await until(() => $(`${fileRow(name)} [data-files="name"]`), `the file ${name}`);
    button.dispatchEvent(new MouseEvent("dblclick", { bubbles: true }));
    await until(() => $(editorArea), "the editor");
  };
  const saveEditor = () => click('[data-files="editor-save"]');
  /** Ответ на вопрос каркаса. */
  const confirmYes = () => click('[data-shell="confirm-yes"]');
  const confirmNo = () => click('[data-shell="confirm-no"]');
  /** Выбирает запись списка файлов или снимает с неё выбор. */
  const pickFile = (name) => click(`${fileRow(name)} input[type="checkbox"]`);
  /** Сообщение экрана «Файлы» о том, чем кончилось действие. */
  const filesNotice = () => text('[data-files="notice"]');
  const tab = (id) => `[data-tab="${id}"]`;
  /** Интерфейс дождался всех ответов. Задержанные сценарием команды не считаются: они и должны ждать. */
  const idle = () => fake.busy() === 0;
  /** Итоги в списке операций каркаса: по строке на итог, с именем сервера. */
  const outcomes = () => [...document.querySelectorAll("[data-result]")].map((row) => row.textContent.replace(/\s+/g, " ").trim()).join("\n");
  /** Открывает список операций, если он закрыт и есть что показать. */
  const showOperations = async () => {
    if ($('[data-shell="operation-list"]') || !$('[data-shell="operations"]')) return;
    await click('[data-shell="operations"]');
  };
  /** Ждёт итога с таким текстом в списке операций и возвращает все итоги. */
  const outcomeWith = async (part) => {
    await until(() => { if (!$('[data-shell="operation-list"]')) $('[data-shell="operations"]')?.click(); return outcomes().includes(part); }, `the result "${part}" in the list of operations`);
    return outcomes();
  };
  /** Убирает итоги и закрывает список: следующая проверка начинает с чистого. */
  const clearOutcomes = async () => {
    await showOperations();
    $('[data-shell="clear-results"]')?.click();
    await pause(30);
    $('[data-shell="close-operations"]')?.click();
    await pause(30);
  };
  /** Открывает раздел в дереве каркаса. */
  const openSection = (id) => click(`[data-section="${id}"]`);
  /** Открывает сервер из списка и ждёт, пока он подключится. */
  const openServer = async (id) => {
    if (!$(`[data-server-open="${id}"]`)) await click('[data-shell="server-list"]');
    await click(`[data-server-open="${id}"]`);
    await until(() => $(`${tab(id)}.active .status-dot.connected`) && idle(), `server ${id} to connect`, 10000);
    await pause();
  };
  /** Список файлов прочитан: показаны записи, пустая папка или причина, по которой её не прочитать. */
  const folderShown = () => ($('[data-files="table"]') || $('[data-files="empty"]') || $('[data-files="problem"]')) && idle();
  /** Открывает папку списка файлов по её имени. */
  const openFolder = async (name) => {
    await click(`${fileRow(name)} [data-files="name"]`);
    await until(folderShown, `the folder ${name}`);
  };
  /** Открывает «Файлы» в папке /etc, где лежит файл сценариев. */
  const showFiles = async () => {
    await openSection("files");
    await until(folderShown, "the folder");
    if ($('[data-files-part="/etc"]')) return;
    if (!$(fileRow("etc"))) { await click('[data-files-part="/"]'); await until(() => $(fileRow("etc")) && idle(), "the root folder"); }
    await openFolder("etc");
  };
  /** Закрывает редактор, соглашаясь бросить несохранённый текст, если спросят. */
  const closeEditor = async () => {
    if (!$(editorArea)) return;
    await click('[data-files="editor-close"]');
    if ($('[data-shell="confirm"]')) await confirmYes();
    await until(() => !$(editorArea), "the editor to close");
  };
  const setFile = (content, sha, lineEnding = "lf") => { fake.files["/etc/app.conf"] = { content, sha, lineEnding }; };
  const lastWrite = () => fake.argsOf("write_remote_file").at(-1);

  async function editorScenarios() {
    setFile("\nport=80\n", "sha-a", "crlf");
    await showFiles();
    await openEditor();
    check("editor: empty first line is kept in the textarea", editorText() === "\nport=80\n", JSON.stringify(editorText()));
    check("editor: the status names the line ending and that nothing changed", text('[data-files="editor-status"]').includes("CRLF") && text('[data-files="editor-status"]').includes("saved") && $('[data-files="editor-save"]').disabled, text('[data-files="editor-status"]'));
    check("editor: the path is shown as it is", text('[data-files="editor-path"]') === "/etc/app.conf", text('[data-files="editor-path"]'));

    await fill(editorArea, "\nport=8080\n");
    check("editor: typing marks the text as changed", text('[data-files="editor-status"]').includes("changed") && !$('[data-files="editor-save"]').disabled, text('[data-files="editor-status"]'));
    setFile("port=81\n", "sha-ext");
    // Ctrl+S сохраняет так же, как кнопка.
    $(editorArea).dispatchEvent(new KeyboardEvent("keydown", { key: "s", code: "KeyS", ctrlKey: true, bubbles: true }));
    await until(() => $(editorConflict), "the conflict");
    check("editor: conflict banner appears", text(editorConflict).includes("changed on the server"), text(editorConflict));
    check("editor: typed text stays after the conflict", editorText() === "\nport=8080\n", JSON.stringify(editorText()));
    check("editor: server file untouched by the refused save", fake.files["/etc/app.conf"].content === "port=81\n");
    check("editor: save sent the line ending it was opened with", lastWrite().lineEnding === "crlf");
    check("editor: both choices offered", count('[data-files="editor-reload"]') === 1 && count('[data-files="editor-overwrite"]') === 1);

    await click('[data-files="editor-overwrite"]');
    await until(() => !$(editorArea), "the editor to close after the overwrite");
    check("editor: overwrite sends the conflict's sha", lastWrite().expectedSha256 === "sha-ext");
    check("editor: overwrite saved my text and closed the editor", fake.files["/etc/app.conf"].content === "\nport=8080\n" && !$(editorArea));

    await openEditor();
    await fill(editorArea, "mine\n");
    setFile("theirs\n", "sha-ext2");
    await saveEditor();
    await click('[data-files="editor-reload"]');
    check("editor: reload asks before discarding what was typed", text('[data-shell="confirm"] h2').includes("Discard your changes?"), text('[data-shell="confirm"] h2'));
    await confirmNo();
    check("editor: declining keeps the typed text", editorText() === "mine\n" && count(editorConflict) === 1, JSON.stringify(editorText()));
    await click('[data-files="editor-reload"]');
    await confirmYes();
    await until(() => editorText() === "theirs\n", "the version of the server");
    check("editor: reload shows the server version and clears the conflict", editorText() === "theirs\n" && count(editorConflict) === 0, JSON.stringify(editorText()));

    await fill(editorArea, "again\n");
    delete fake.files["/etc/app.conf"];
    await saveEditor();
    check("editor: deleted file -> 'Create the file again', no reload", text(editorConflict).includes("deleted on the server") && count('[data-files="editor-reload"]') === 0 && text('[data-files="editor-overwrite"]').includes("Create the file again"), text(editorConflict));
    await click('[data-files="editor-overwrite"]');
    await until(() => !$(editorArea), "the editor to close after the file was created again");
    check("editor: create again sends 'must not exist'", lastWrite().expectedSha256 === null);
    check("editor: file recreated", fake.files["/etc/app.conf"]?.content === "again\n");

    const copy = "/etc/.servmgrbox-1/backup.servmgrbox";
    const outcomes = [
      [{ status: "refused", reason: "notWritten", message: "disk full" }, "The server refused to write this file. Message of the server: disk full"],
      [{ status: "restored", backup: copy }, copy],
      [{ status: "damaged", backup: copy }, `survives only in the copy ${copy}`],
      [{ status: "unknown", message: `closed. If the file was being rewritten in place, a copy of its previous content may be at ${copy}` }, `may be at ${copy}`],
    ];
    for (const [outcome, expected] of outcomes) {
      await showFiles();
      await openEditor();
      await fill(editorArea, `typed for ${outcome.status}\n`);
      fake.next.write_remote_file = () => outcome;
      await saveEditor();
      const notice = [...document.querySelectorAll(`${editorNotice} p`)].map((line) => line.textContent).join(" ");
      check(`editor: '${outcome.status}' is reported and the text stays`, notice.includes(expected) && editorText() === `typed for ${outcome.status}\n`, notice);
      await closeEditor();
    }

    // Пока идёт сохранение, редактор не закрывается, и результат виден.
    await showFiles();
    await openEditor();
    await fill(editorArea, "slow save\n");
    fake.hold("write_remote_file");
    fake.next.write_remote_file = () => ({ status: "damaged", backup: copy });
    await saveEditor();
    check("editor: the button shows that saving is under way", text('[data-files="editor-save"]').includes("Saving"), text('[data-files="editor-save"]'));
    check("editor: the text cannot be changed while it is being saved", $(editorArea)?.readOnly === true);
    $(editorArea).dispatchEvent(new KeyboardEvent("keydown", { key: "Escape", bubbles: true }));
    await pause();
    check("editor: Escape during the save does not close the editor", Boolean($(editorArea)) && !$('[data-shell="confirm"]'));
    $('[data-files="editor-close"]')?.click();
    await pause();
    check("editor: Close during the save does not close the editor", Boolean($(editorArea)));
    fake.release("write_remote_file");
    await until(() => text(editorNotice), "the result of the slow save");
    check("editor: the result of the save is shown with the path to the copy", text(editorNotice).includes(copy) && editorText() === "slow save\n", text(editorNotice));
    await closeEditor();

    // Отмена, когда замена на сервере уже идёт: результат всё равно показан.
    setFile("before\n", "sha-c1");
    await showFiles();
    await openEditor();
    await fill(editorArea, "cancelled late\n");
    fake.hold("write_remote_file");
    await saveEditor();
    const cancelButton = $('[data-shell="cancel-operation"]');
    check("editor: the operation offers Cancel while saving", Boolean(cancelButton));
    cancelButton?.click();
    await until(() => $('[data-shell="confirm"]'), "the question before interrupting a running action");
    check("editor: interrupting a save asks first", fake.argsOf("cancel_operation").every((args) => args.operationId !== lastWrite().operationId));
    await confirmYes();
    check("editor: Cancel asked the backend to stop", fake.argsOf("cancel_operation").some((args) => args.operationId === lastWrite().operationId));
    fake.release("write_remote_file");
    await until(() => !$(editorArea), "the editor to close after the late cancel");
    check("editor: a save that finished after Cancel is treated as saved", fake.files["/etc/app.conf"].content === "cancelled late\n");
    await until(folderShown, "the folder after the save");
    await openEditor();
    await fill(editorArea, "next edit\n");
    await saveEditor();
    await until(() => !$(editorArea), "the next save");
    check("editor: the save after that does not report a foreign change", fake.files["/etc/app.conf"].content === "next edit\n" && !filesNotice(), filesNotice());

    // Бэкенд сам ответил «отменено»: ничего не записано, редактор остаётся как был.
    await until(folderShown, "the folder after the save");
    await openEditor();
    await fill(editorArea, "cancelled early\n");
    fake.next.write_remote_file = () => { throw { kind: "cancelled", message: "Operation cancelled" }; };
    await saveEditor();
    check("editor: a save cancelled before the swap keeps the editor and the text", editorText() === "cancelled early\n" && count(editorNotice) === 0);
    check("editor: the file is untouched by the cancelled save", fake.files["/etc/app.conf"].content === "next edit\n");
    check("editor: the text can be edited again after the save", $(editorArea)?.readOnly === false);

    // Ошибка записи, в тексте которой сервер написал «operation cancelled», отменой не считается.
    fake.next.write_remote_file = () => { throw { kind: "message", message: "/etc/app.conf was not written: the server said: operation cancelled by quota daemon" }; };
    await saveEditor();
    check("editor: a failure whose text mentions cancellation is still shown", text(editorNotice).includes("quota daemon"), text(editorNotice));

    // Файл сохранён, но папку перечитать не удалось: это не ошибка сохранения.
    fake.next.list_remote_folder = () => { throw { kind: "message", message: "connection reset" }; };
    await saveEditor();
    await until(() => !$(editorArea), "the editor to close");
    await until(() => $('[data-files="problem"]'), "the reason the folder was not read");
    check("editor: a failed folder refresh is reported as such, not as a failed save", text('[data-files="problem"]').includes("The folder could not be read") && text('[data-files="problem-detail"]') === "connection reset" && fake.files["/etc/app.conf"].content === "cancelled early\n", text('[data-files="problem"]'));
    await click('[data-files="retry"]');
    await until(() => $(fileRow("app.conf")), "the folder after the retry");

    // Файл, который редактор не сохранил бы без потерь, не открывается, и причина названа.
    fake.next.read_remote_file = () => { throw fake.fileFailure("notUtf8", "/etc/app.conf"); };
    $(`${fileRow("app.conf")} [data-files="name"]`).dispatchEvent(new MouseEvent("dblclick", { bubbles: true }));
    await until(() => filesNotice(), "the reason the file was not opened");
    check("editor: a file that is not UTF-8 is not opened, and the reason is named", !$(editorArea) && filesNotice().includes("not UTF-8"), filesNotice());
    await click('[data-files="dismiss-notice"]');
  }

  const sampleKeys = () => [fake.key("alice"), fake.key("bob")];
  /** Строка ключа на общей странице. */
  const keyRow = (comment) => `[data-keys-row="${comment}"]`;
  /** Открывает «SSH-ключи» и ждёт, пока список прочитан заново. */
  const showKeys = async () => {
    await openSection("ssh-keys");
    await until(() => $('[data-keys="refresh"]') && idle(), "the keys screen");
    await click('[data-keys="refresh"]');
    await until(() => count("[data-keys-row]") === fake.keys.length && idle(), "the keys");
  };
  /** Выбирает ключ и просит его удалить: дальше идёт вопрос. */
  const removeKey = async (comment) => {
    if (text('[data-keys="selected"]') !== comment) await click(keyRow(comment));
    await click('[data-keys="remove"]');
    await until(() => $('[data-shell="confirm"]'), "the question before removing");
  };
  const keyRemovals = () => fake.argsOf("remove_authorized_key");
  const keysNotice = () => text('[data-keys="notice"]');
  const questionTitle = () => text('[data-shell="confirm"] h2');

  /** Ключи на общей странице: чем кончается удаление и добавление. */
  async function keyScenarios() {
    fake.keys = sampleKeys();
    const [first, second] = fake.keys.map((key) => key.id);
    await showKeys();
    check("keys: two keys listed", count("[data-keys-row]") === 2);

    await removeKey("alice");
    check("keys: first confirmation shown", questionTitle().includes("Remove the key?") && keyRemovals().length === 0, questionTitle());
    await confirmYes();
    await until(() => count("[data-keys-row]") === 1 && idle(), "the key to go");
    check("keys: removed after one confirmation", !$('[data-shell="confirm"]') && fake.keys.length === 1);
    check("keys: the key is named by the id of its line, not by its text", keyRemovals().at(-1).id === first && keyRemovals().at(-1).key === undefined, JSON.stringify(keyRemovals().at(-1)));

    await removeKey("bob");
    check("keys: the last key has a question of its own", questionTitle().includes("last key"), questionTitle());
    const removals = keyRemovals().length;
    await confirmNo();
    check("keys: declining keeps the key and sends nothing", fake.keys.length === 1 && count("[data-keys-row]") === 1 && keyRemovals().length === removals);

    await removeKey("bob");
    await confirmYes();
    await until(() => count("[data-keys-row]") === 0 && idle(), "the last key to go");
    check("keys: the last key is removed with the consent named", fake.keys.length === 0 && keyRemovals().at(-1).accepted.join() === "last" && keyRemovals().at(-1).id === second);

    fake.keys = sampleKeys();
    await showKeys();
    fake.keys = fake.keys.filter((key) => key.id !== first);
    await removeKey("alice");
    await confirmYes();
    await until(() => keysNotice(), "the notice");
    check("keys: 'no longer in the key file' is reported", keysNotice().includes("no longer in the file"), keysNotice());
    check("keys: list refreshed to what the server has", count("[data-keys-row]") === 1);

    fake.keys = sampleKeys();
    await showKeys();
    fake.next.remove_authorized_key = () => ({ status: "changed" });
    await removeKey("bob");
    await confirmYes();
    await until(() => keysNotice().includes("changed"), "the notice");
    check("keys: 'key file changed' is reported", keysNotice().includes("Nothing was written"), keysNotice());

    await click('[data-keys="add"]');
    await fill('[data-keys="form-text"]', "ssh-ed25519 bob other-name");
    await until(() => $('[data-keys="preview"]') && idle(), "the parsed key");
    await click('[data-keys="submit"]');
    await until(() => !$('[data-keys="form-text"]') && idle(), "the form to close");
    check("keys: duplicate key is reported, not added", keysNotice().includes("already in the file") && fake.keys.length === 2 && text('[data-keys="selected"]') === "bob", keysNotice());
    check("keys: adding sends the text of the key", fake.argsOf("add_authorized_key").at(-1).key === "ssh-ed25519 bob other-name");
    await click('[data-keys="dismiss-notice"]');
  }

  /** Строка задачи cron в таблице и её действия на общей странице. */
  const cronRow = (command) => `[data-cron-row="${command}"]`;
  /** Открывает «Cron» с двумя включёнными задачами. */
  const showCron = async () => {
    fake.cron.jobs = [fake.cronJob("/usr/bin/backup"), fake.cronJob("/usr/bin/rotate", "0 3 * * *")];
    await openSection("cron");
    await until(() => $('[data-cron="refresh"]') && idle(), "the cron screen");
    await click('[data-cron="refresh"]');
    await until(() => count("[data-cron-row]") === 2 && idle(), "the cron list");
  };
  /** Выбирает задачу и нажимает действие. */
  const cronAct = async (command, action) => {
    if (text('[data-cron="selected"]') !== command) await click(cronRow(command));
    await click(`[data-cron-action="${action}"]`);
  };

  /** Открывает «Файрвол» с выключенным UFW и начинает включение; ответ сервера придержан. */
  const startEnabling = async () => {
    fake.firewall.enabled = false;
    await openSection("firewall");
    await until(() => $('[data-firewall="refresh"]') && idle(), "the firewall screen");
    await click('[data-firewall="refresh"]');
    await until(() => text('[data-firewall="power"]') === "Enable" && idle(), "the firewall that is off");
    await click('[data-firewall="power"]');
    await until(() => $('[data-shell="confirm"]'), "the enable plan");
    fake.hold("enable_firewall");
    await click('[data-shell="confirm-yes"]');
  };

  /** Исход включения файрвола, который пришёл, когда открыт другой раздел или другой сервер. */
  async function awayScenarios() {
    fake.firewall.sshPort = 2222;
    fake.firewall.rules = [];
    await switchTo("s1");

    // Другой раздел того же сервера: файрвол не перечитывается, и загрузка,
    // начатая в новом разделе, не обрывается.
    await startEnabling();
    await showCron();
    const firewallReads = fake.argsOf("read_firewall").length;
    const neighbourReads = fake.argsOf("list_cron_jobs").length;
    fake.hold("list_cron_jobs");
    await click('[data-cron="refresh"]');
    fake.release("enable_firewall");
    await pause(200);
    const reading = fake.argsOf("list_cron_jobs").at(-1);
    fake.release("list_cron_jobs");
    await pause(200);
    check("firewall: a result that arrives in another section does not reload the firewall", fake.argsOf("read_firewall").length === firewallReads, String(fake.argsOf("read_firewall").length - firewallReads));
    check("firewall: and does not break what was being loaded there", fake.argsOf("list_cron_jobs").length === neighbourReads + 1 && fake.argsOf("cancel_operation").every((args) => args.operationId !== reading.operationId) && !notice().includes("cancel"), notice());
    check("firewall: and is kept in the list of operations", (await outcomeWith("a new connection confirmed SSH access")).includes("Test"), outcomes());
    await clearOutcomes();

    // То же для cron: исход действия не перечитывает раздел, из которого ушли.
    await showCron();
    fake.hold("run_cron_action");
    await cronAct("/usr/bin/backup", "disable");
    await showFiles();
    const cronReads = fake.argsOf("list_cron_jobs").length;
    fake.release("run_cron_action");
    await pause(200);
    check("cron: a result that arrives in another section does not reload cron", fake.argsOf("list_cron_jobs").length === cronReads && Boolean($(fileRow("app.conf"))));

    // Исход включения, пришедший на другом сервере, называет сервер.
    await startEnabling();
    fake.next.enable_firewall = () => ({ status: "rolledBack", reason: "no route" });
    await switchTo("s2");
    fake.release("enable_firewall");
    await pause(200);
    const firewallOutcome = await outcomeWith("turned off again");
    check("firewall: an outcome on another server names the server", firewallOutcome.includes("Test") && !notice().includes("turned off again"), firewallOutcome);
    await clearOutcomes();
    await switchTo("s1");
  }

  /**
   * Пути в файловом разделе: пробел на краю имени виден в вопросе и доходит
   * до бэкенда, а папка при совпадении имён называет файл внутри своего
   * подкаталога.
   */
  async function pathScenarios() {
    await switchTo("s1");
    await showFiles();
    fake.files["/etc/data "] = { content: "", sha: "0", lineEnding: "lf" };
    fake.files["/etc/data"] = { content: "", sha: "0", lineEnding: "lf" };
    await click('[data-files="refresh"]');
    await until(() => $(fileRow("data ")) && idle(), "the file with a trailing space");
    await pickFile("data ");
    await click('[data-files-action="delete"]');
    await until(() => $('[data-shell="confirm"]'), "the delete question");
    check("files: the delete question shows the name in quotes, with its trailing space", text('[data-shell="confirm"]').includes('To be deleted: "data ".'), text('[data-shell="confirm"]'));
    await confirmYes();
    await until(() => fake.argsOf("delete_remote_paths").length > 0, "the delete call");
    const deleted = fake.argsOf("delete_remote_paths").at(-1);
    check("files: the path is sent with its trailing space", deleted.paths.length === 1 && deleted.paths[0] === "/etc/data ", JSON.stringify(deleted));
    await until(() => !$(fileRow("data ")) && idle(), "the list to be read again");
    check("files: the neighbour without the space is still listed", Boolean($(fileRow("data"))));
    delete fake.files["/etc/data"];

    fake.next.upload_path = () => { throw { kind: "uploadConflict", message: "1 remote file already exists", paths: ["/site/index.html"], count: 1 }; };
    await drop("/local/site");
    await until(() => $('[data-shell="confirm"]'), "the replace question for a folder");
    check("upload: a folder conflict names the file inside the folder's own subfolder", text('[data-shell="confirm"]').includes("/site/index.html"), text('[data-shell="confirm"]'));
    await confirmNo();
    await click('[data-files="refresh"]');
    await until(folderShown, "the folder after the refresh");
  }

  /** Отказ в вопросе о ключе отключает сервер; подключает его снова, если так вышло. */
  const connectAgain = async () => {
    await until(idle, "the refused read");
    await pause(150);
    if ($('[data-shell="connect"]')) await click('[data-shell="connect"]');
    await until(() => !$('[data-shell="connect"]') && idle(), "the server to be connected again");
  };

  /** Вопросы о ключе сервера: новый, изменившийся и отозванный. */
  async function hostKeyScenarios() {
    /** Кнопка согласия, если вопрос о ключе открыт. */
    const asked = () => $(agree);
    /** Открывает раздел, чтение которого завершится этой ошибкой. */
    const open = async (error) => {
      fake.next.list_file_systems = () => { throw error; };
      await openSection("disk");
    };
    await switchTo("s1");
    await open({ kind: "message", message: "The host key of web is marked as revoked in ~/.ssh/known_hosts" });
    await until(() => notice().includes("marked as revoked"), "the revoked key error");
    check("host keys: a revoked key cannot be trusted", !asked(), notice());

    await openSection("files");
    await open({ kind: "hostKeyMismatch", host: "web", port: 2222, keyType: "Ed25519", oldFingerprints: ["ssh-ed25519 SHA256:OLD", "ssh-rsa SHA256:OLDRSA"], newFingerprint: "SHA256:NEW" });
    await until(asked, "the changed key question");
    const comparison = text('[data-question="host-key"]');
    check("host keys: a changed key shows the old keys with their types", ["ssh-ed25519 SHA256:OLD", "ssh-rsa SHA256:OLDRSA", "SHA256:NEW"].every((part) => comparison.includes(part)), comparison);
    await click(refuse);
    check("host keys: refusing changes nothing", fake.argsOf("replace_host_key").length === 0);
    await connectAgain();

    // Сначала неизвестен ключ промежуточного сервера, затем ключ цели.
    await openSection("files");
    const question = (host, fingerprint) => ({ kind: "hostKeyUnknown", host, port: 22, keyType: "Ed25519", fingerprint });
    await open(question("gate", "SHA256:GATE"));
    await until(asked, "the bastion question");
    fake.next.list_file_systems = () => { throw question("web", "SHA256:WEB"); };
    await click(agree);
    await until(() => text('[data-question="host-key"]').includes("SHA256:WEB"), "the target question");
    await click(agree);
    await until(() => $('[data-disk="body"]') && idle(), "the disks");
    const accepted = fake.argsOf("accept_host_key").map((args) => `${args.expectedHost}:${args.expectedPort} ${args.expectedFingerprint}`).join();
    check("host keys: the bastion and the target are asked about in turn", accepted === "gate:22 SHA256:GATE,web:22 SHA256:WEB", accepted);

    // Согласие не помогло: тот же вопрос не задаётся бесконечно.
    await openSection("files");
    await open(question("web", "SHA256:WEB"));
    await until(asked, "the question");
    fake.next.list_file_systems = () => { throw question("web", "SHA256:WEB"); };
    await click(agree);
    await until(() => notice().includes("still not trusted"), "the explanation");
    check("host keys: the same question is not repeated", !asked());
    await connectAgain();
  }

  /** Переходит на вкладку сервера (или открывает её) и ждёт, пока экран загрузится. */
  const switchTo = async (id) => {
    if (!$(tab(id))) return openServer(id);
    await click(tab(id));
    await until(() => $(`${tab(id)}.active`) && idle(), `server ${id} to open`);
    await pause();
  };
  const drop = async (path) => { fake.emit("tauri://drag-drop", { paths: [path] }); await pause(); };
  const uploads = () => fake.argsOf("upload_path");
  const conflict = () => { throw { kind: "uploadConflict", message: "1 remote file already exists", paths: ["/etc/app.conf"], count: 1 }; };
  const notice = () => `${text(".failure-reason")}${text('[data-shell="connect-failure"]')}${filesNotice()}`;

  /**
   * Действие начато на одном сервере, а ответ пришёл, когда открыт другой:
   * вопросы и перечитывание списков не должны попадать на чужой сервер, а
   * исход должен называть сервер, к которому относится.
   */
  async function otherServerScenarios() {
    // Загрузка: вопрос о замене относится к серверу, на который шла загрузка.
    await switchTo("s1");
    await showFiles();
    let before = uploads().length;
    fake.next.upload_path = conflict;
    await drop("/local/app.conf");
    await until(() => $('[data-shell="confirm"]'), "the replace question");
    check("upload: an existing file asks before replacing and names it", text('[data-shell="confirm"] h2').includes("Replace files on the server?") && text('[data-shell="confirm"]').includes("/etc/app.conf"), text('[data-shell="confirm"]'));
    await confirmYes();
    await until(() => uploads().length === before + 2, "the second upload");
    const [first, second] = uploads().slice(-2);
    check("upload: the retry goes to the same server and folder with overwrite", second.serverId === first.serverId && second.remotePath === first.remotePath && second.overwrite === true && first.overwrite === false, JSON.stringify(second));

    before = uploads().length;
    fake.hold("upload_path");
    fake.next.upload_path = conflict;
    await drop("/local/app.conf");
    await switchTo("s2");
    fake.release("upload_path");
    await pause(200);
    check("upload: the replace question is not asked on another server", !$('[data-shell="confirm"]'), text('[data-shell="confirm"] h2'));
    check("upload: nothing is uploaded again after the server changed", uploads().length === before + 1, String(uploads().length - before));
    const uploadOutcome = await outcomeWith("nothing was uploaded");
    check("upload: the outcome names the server it belongs to", uploadOutcome.includes("Test") && uploadOutcome.includes("app.conf") && !notice().includes("nothing was uploaded"), uploadOutcome);
    await clearOutcomes();

    // Отмена загрузки: часть файлов могла быть записана, поэтому список перечитывается.
    await switchTo("s1");
    await showFiles();
    const listed = fake.argsOf("list_remote_folder").length;
    fake.next.upload_path = () => { throw { kind: "cancelled", message: "Operation cancelled" }; };
    await drop("/local/folder");
    await until(() => filesNotice().includes("upload was cancelled"), "the cancellation notice");
    check("upload: a cancelled upload says that uploaded files stay", filesNotice().includes("already transferred stay on the server"), filesNotice());
    await until(() => fake.argsOf("list_remote_folder").length > listed && idle(), "the folder to be read again");
    await click('[data-files="dismiss-notice"]');
    check("upload: the folder is read again after a cancelled upload", true);

    // Редактор: пока файл сохраняется, уйти на другой сервер нельзя, и отказ виден там, где набран текст.
    await openEditor();
    await fill(editorArea, "typed on the first server\n");
    fake.hold("write_remote_file");
    fake.next.write_remote_file = () => ({ status: "refused", reason: "notWritten", message: "the disk is full" });
    await saveEditor();
    $(tab("s2")).click();
    await pause();
    check("editor: the server cannot be changed while the file is being saved", Boolean($(`${tab("s1")}.active`)) && Boolean($(editorArea)));
    fake.release("write_remote_file");
    await until(() => text(editorNotice).includes("the disk is full"), "the refusal");
    check("editor: a refused save keeps the typed text", editorText() === "typed on the first server\n", editorText());
    await closeEditor();

    // Cron: исход действия на одном сервере не показывается как событие другого.
    await showCron();
    fake.hold("run_cron_action");
    fake.next.run_cron_action = () => ({ status: "gone" });
    await cronAct("/usr/bin/backup", "disable");
    await switchTo("s2");
    const cronReads = fake.argsOf("list_cron_jobs").length;
    fake.release("run_cron_action");
    await pause(200);
    const cronOutcome = await outcomeWith("no longer on the server");
    check("cron: the outcome on another server names the server", cronOutcome.includes("Test") && text('[data-cron="notice"]') === "", cronOutcome);
    await clearOutcomes();
    check("cron: the other server's view is not reloaded for it", fake.argsOf("list_cron_jobs").length === cronReads);

    // Ключи: вопрос о последнем ключе не задаётся на другом сервере.
    await switchTo("s1");
    fake.keys = sampleKeys();
    await showKeys();
    const keyCalls = keyRemovals().length;
    fake.hold("remove_authorized_key");
    await removeKey("alice");
    // Пока спрашивали, второй ключ удалили на сервере: оставшийся стал последним.
    fake.keys = fake.keys.slice(0, 1);
    await confirmYes();
    await switchTo("s2");
    fake.release("remove_authorized_key");
    await pause(200);
    check("keys: the last-key question is not asked on another server", !$('[data-shell="confirm"]'), questionTitle());
    check("keys: no confirmed removal is sent after the server changed", keyRemovals().length === keyCalls + 1 && fake.keys.length === 1);
    const keptOutcome = await outcomeWith("riskier than the list showed");
    check("keys: the key that was not removed is told about, with its server", keptOutcome.includes("Test"), keptOutcome);
    await clearOutcomes();

    await switchTo("s1");
    fake.keys = sampleKeys();
    await showKeys();
    fake.hold("remove_authorized_key");
    fake.next.remove_authorized_key = () => ({ status: "changed" });
    await removeKey("alice");
    await confirmYes();
    await switchTo("s2");
    fake.release("remove_authorized_key");
    await pause(200);
    const keyOutcome = await outcomeWith("key file changed on the server");
    check("keys: 'key file changed' on another server names the server", keyOutcome.includes("Test") && keysNotice() === "", keyOutcome);
    await clearOutcomes();
  }

  /** Открывает интерфейс в отдельном кадре с заданным начальным состоянием. */
  /** Мышь в терминале кадра: выделение слова, правый щелчок и пункты меню. */
  const terminalMouse = (page) => {
    const item = (id) => `[data-terminal="menu"] [data-menu-item="${id}"]`;
    /** Строка терминала и точка на её первых буквах. */
    const aim = (line) => {
      const row = [...page.find(".xterm-rows").children].find((one) => one.textContent.startsWith(line));
      const { left, top, height } = row.getBoundingClientRect();
      return { row, at: { bubbles: true, cancelable: true, clientX: left + 12, clientY: top + height / 2, view: page.window } };
    };
    return {
      item,
      /** Причина, по которой пункт недоступен; пусто у доступного. */
      reason: (id) => page.text(`${item(id)} small`),
      /** Сколько частей выделения нарисовано. */
      selected: () => page.count(".xterm-selection > div"),
      /** Выделяет первое слово строки двойным щелчком. */
      select: async (line, init = {}) => {
        const { row, at } = aim(line);
        row.dispatchEvent(new page.window.MouseEvent("mousedown", { ...at, detail: 2, buttons: 1, ...init }));
        row.dispatchEvent(new page.window.MouseEvent("mouseup", { ...at, detail: 2, ...init }));
        await pause();
      },
      /** Правый щелчок, как его присылает система; `init` меняет нажатие. */
      rightClick: async (line, init = { button: 2, buttons: 2 }) => {
        const { row, at } = aim(line);
        row.dispatchEvent(new page.window.PointerEvent("pointerdown", { ...at, ...init }));
        row.dispatchEvent(new page.window.MouseEvent("mousedown", { ...at, ...init }));
        row.dispatchEvent(new page.window.MouseEvent("contextmenu", { ...at, ...init }));
        await pause();
      },
    };
  };
  const openFrame = async (seed, readySelector) => {
    const frame = document.createElement("iframe");
    frame.src = `${location.pathname}?seed=${seed}`;
    frame.style.cssText = "position:fixed;inset:0;width:1100px;height:700px;z-index:9999;border:0;opacity:0.01";
    document.body.append(frame);
    await until(() => frame.contentDocument?.querySelector(readySelector), `${readySelector} in the ${seed} frame`, 10000);
    const page = frame.contentDocument;
    return {
      fake: frame.contentWindow.__fake,
      count: (selector) => page.querySelectorAll(selector).length,
      text: (selector) => page.querySelector(selector)?.textContent ?? "",
      /** Тексты всех найденных элементов без пробелов по краям. */
      texts: (selector) => [...page.querySelectorAll(selector)].map((element) => element.textContent.replace(/\s+/g, " ").trim()),
      attr: (selector, name) => page.querySelector(selector)?.getAttribute(name) ?? null,
      attrs: (selector, name) => [...page.querySelectorAll(selector)].map((element) => element.getAttribute(name)),
      click: async (selector) => { (await until(() => page.querySelector(selector), selector)).click(); await pause(); },
      /** Двойной щелчок, как его присылает браузер: два щелчка и `dblclick`. */
      dblclick: async (selector) => {
        const element = await until(() => page.querySelector(selector), selector);
        element.click();
        element.click();
        element.dispatchEvent(new MouseEvent("dblclick", { bubbles: true }));
        await pause();
      },
      /** Окно кадра снова видно: экран, который обновляется сам, читает сразу. */
      wake: async () => { page.dispatchEvent(new Event("visibilitychange")); await pause(100); },
      /** Окно кадра: клавиши каркаса приходят ему. */
      window: frame.contentWindow,
      /** Сам элемент. */
      find: (selector) => page.querySelector(selector),
      /** Место элемента в окне кадра. */
      rect: (selector) => page.querySelector(selector).getBoundingClientRect(),
      /** Значение поля; `undefined`, если поля нет. */
      value: (selector) => page.querySelector(selector)?.value,
      /** Вводит текст в поле так, как это сделал бы пользователь. */
      fill: async (selector, value) => {
        const element = await until(() => page.querySelector(selector), selector);
        element.value = value;
        element.dispatchEvent(new Event("input", { bubbles: true }));
        await pause(20);
      },
      /** Нажимает клавишу в элементе. */
      key: async (selector, key) => { page.querySelector(selector)?.dispatchEvent(new KeyboardEvent("keydown", { key, bubbles: true, cancelable: true })); await pause(); },
      /** Отправляет форму вокруг элемента так, как это делает Enter в её поле. */
      enter: async (selector) => { page.querySelector(selector).form.requestSubmit(); await pause(); },
      close: () => frame.remove(),
    };
  };
  const press = async (target, init) => { target.dispatchEvent(new KeyboardEvent("keydown", { bubbles: true, cancelable: true, ...init })); await pause(); };
  const section = () => $("[data-section][aria-selected=true]")?.dataset.section;

  /** Каркас: вкладки, дерево, палитра и то, что бывает только при запуске. */
  async function shellScenarios() {
    // Раздел у каждой вкладки свой, вторая вкладка того же сервера не появляется.
    await switchTo("s1");
    await openSection("cron");
    await switchTo("s2");
    await showFiles();
    await switchTo("s1");
    check("shell: each tab keeps its own section", section() === "cron", section());
    await openServer("s2");
    check("shell: a server that is open gets no second tab", count("[data-tab]") === 2 && Boolean($(`${tab("s2")}.active`)), String(count("[data-tab]")));
    await until(() => fake.workspace.activeServerId === "s2", "the workspace to be saved");
    check("shell: the open tabs are saved", JSON.stringify(fake.workspace.tabs) === JSON.stringify([{ serverId: "s1", section: "cron" }, { serverId: "s2", section: "files" }]), JSON.stringify(fake.workspace.tabs));

    // Опоздавший ответ: список файлов одного сервера не должен появиться под другим.
    await switchTo("s1");
    fake.hold("list_remote_folder");
    fake.next.list_remote_folder = () => ({ items: [{ name: "only-on-the-first", path: "/etc/only-on-the-first", kind: "file", sizeBytes: 1, modifiedAt: null, mode: 0o644, uid: 0, gid: 0, owner: "root", group: "root", hidden: false, link: null }], hasMore: false, total: 1, hiddenCount: 0, truncated: false });
    await openSection("files");
    await click(tab("s2"));
    fake.release("list_remote_folder");
    await until(idle, "the second server to load");
    await pause(200);
    check("shell: a late answer of one server is not shown on another", !document.body.textContent.includes("only-on-the-first"));

    // Открытый редактор: уйти нельзя, набранное цело.
    await showFiles();
    await openEditor();
    await fill(editorArea, "unsaved\n");
    await openSection("cron");
    await click(tab("s1"));
    check("shell: navigation waits while the editor is open", section() === "files" && Boolean($(`${tab("s2")}.active`)) && editorText() === "unsaved\n", section());
    await press(window, { key: "k", code: "KeyK", ctrlKey: true, shiftKey: true });
    check("shell: the palette does not open over a dialog", !$("dialog[open]"));
    check("shell: the window can still be moved and closed", !$(".window-controls").closest("[inert]"));
    await closeEditor();

    // Палитра: неверная раскладка, выбор с клавиатуры.
    await press(window, { key: "K", code: "KeyK", ctrlKey: true, shiftKey: true });
    await fill("dialog[open] input", "ашкуцфдд");
    check("shell: the palette understands the wrong keyboard layout", text("dialog[open] [aria-selected=true] .label") === "Firewall", text("dialog[open] [role=listbox]"));
    await fill("dialog[open] input", "cron");
    await press($("dialog[open] input"), { key: "Enter" });
    check("shell: Enter in the palette opens the section", !$("dialog[open]") && section() === "cron", section());

    // Терминал: на Linux и Windows Ctrl+K остаётся оболочке.
    await openSection("terminal");
    const screen = await until(() => $(".xterm textarea"), "the terminal");
    const shortcut = new KeyboardEvent("keydown", { key: "k", code: "KeyK", ctrlKey: true, bubbles: true, cancelable: true });
    screen.dispatchEvent(shortcut);
    await pause();
    check("shell: Ctrl+K in the terminal does not open the palette", !$("dialog[open]"));
    await press(screen, { key: "K", code: "KeyK", ctrlKey: true, shiftKey: true });
    check("shell: Ctrl+Shift+K opens the palette from the terminal", Boolean($("dialog[open]")));
    check("shell: the terminal keeps the section on its place", section() === "cron", section());
    await click('dialog[open] [data-palette="section:files"]');

    // Настройки применяются сразу и сохраняются.
    await click('[data-shell="settings"]');
    await click('dialog[open] input[name="language"][value="ru"]');
    await click('dialog[open] input[name="theme"][value="dark"]');
    check("shell: the language changes without a restart", text('[data-section="files"]').includes("Обозреватель"), text('[data-section="files"]'));
    check("shell: the theme changes at once", document.documentElement.dataset.theme === "dark");
    await until(() => fake.settings.language === "ru" && fake.settings.theme === "dark", "the settings to be saved");
    check("shell: the connection survives a language change", Boolean($(`${tab("s2")} .status-dot.connected`)));
    check("shell: the Quit item of the app menu is renamed with the language", fake.argsOf("set_quit_label").at(-1)?.label === "Завершить servmgrbox", JSON.stringify(fake.argsOf("set_quit_label").at(-1)));
    await click('dialog[open] input[name="language"][value="en"]');
    await click('dialog[open] input[name="theme"][value="light"]');
    await click('[data-shell="close-settings"]');

    // Сбой сохранения: одно сообщение, работа продолжается.
    fake.next.save_workspace = () => { throw { kind: "message", message: "disk is full" }; };
    await openSection("cron");
    await until(() => text(".notice").includes("disk is full"), "the save failure notice");
    check("shell: a failed save is reported and does not stop the work", section() === "cron");
    await click(".notice button");

    // Вопрос операции важнее палитры: она закрывается, и на экране он один.
    fake.hold("list_file_systems");
    fake.next.list_file_systems = () => { throw { kind: "hostKeyUnknown", host: "web", port: 22, keyType: "Ed25519", fingerprint: "SHA256:LATE" }; };
    await openSection("disk");
    await press(window, { key: "K", code: "KeyK", ctrlKey: true, shiftKey: true });
    const paletteWasOpen = Boolean($("dialog[open]"));
    fake.release("list_file_systems");
    await until(() => $(agree), "the question that arrives later");
    check("shell: a question that arrives later closes the palette", paletteWasOpen && count("dialog[open]") === 1);
    await click(refuse);
    await connectAgain();

    // Папка, открытая на одном сервере, не переходит на другой.
    fake.entries["/srv"] = { kind: "directory" };
    await showFiles();
    await click('[data-files-part="/"]');
    await until(() => $(fileRow("srv")) && idle(), "the root folder");
    await openFolder("srv");
    await switchTo("s1");
    await openSection("files");
    await until(folderShown, "the folder of the first server");
    const ownFolder = fake.argsOf("list_remote_folder").at(-1);
    check("shell: a folder opened on one server is not opened on another", ownFolder.serverId === "s1" && ownFolder.request.path !== "/srv" && !$('[data-files-part="/srv"]'), ownFolder.request.path);
    await switchTo("s2");

    // Кнопку отпустили за пределами полосы вкладок: `pointerup` до неё не дошёл.
    const order = () => [...document.querySelectorAll("[data-tab]")].map((element) => element.dataset.tab).join();
    const strip = $(".server-tabs");
    const edge = $(tab("s2")).getBoundingClientRect().right - 2;
    $(tab("s1")).dispatchEvent(new PointerEvent("pointerdown", { bubbles: true, button: 0, buttons: 1, clientX: $(tab("s1")).getBoundingClientRect().left + 4, pointerId: 1 }));
    for (const clientX of [edge - 1, edge]) strip.dispatchEvent(new PointerEvent("pointermove", { bubbles: true, buttons: 0, clientX, pointerId: 1 }));
    await pause();
    check("shell: tabs do not move under a pointer whose button is up", order() === "s1,s2", order());

    // Закрытие вкладки закрывает подключение.
    const disconnects = fake.argsOf("disconnect_server").length;
    await click(`${tab("s2")} .close`);
    check("shell: closing a tab disconnects its server", fake.argsOf("disconnect_server").slice(disconnects).some((args) => args.serverId === "s2") && !$(tab("s2")));
    await switchTo("s1");

    const restored = await openFrame("restored", '[data-shell="connect"]');
    check("start: the tabs, their order and the section are back", restored.count("[data-tab]") === 2 && restored.text(".tab.active .name") === "Other" && restored.text("[aria-selected=true][data-section]").includes("Обозреватель"), restored.text(".server-tabs"));
    await restored.click('[data-tab="s1"]');
    check("start: nothing is connected until the user asks", restored.fake.argsOf("connect_server").length === 0 && restored.count(".status-dot.connected") === 0);
    // Подключение не состоялось: снова карточка сервера, а не пустой экран.
    restored.fake.next.connect_server = () => { throw { kind: "hostKeyUnknown", host: "localhost", port: 2221, keyType: "Ed25519", fingerprint: "SHA256:FIRST" }; };
    await restored.click('[data-shell="connect"]');
    await restored.click(refuse);
    await until(() => restored.count('[data-shell="connect"]') === 1, "the connect card after a refusal");
    check("start: refusing the host key returns to the connect card", restored.count(".status-dot.connected") === 0 && restored.fake.argsOf("accept_host_key").length === 0);
    restored.fake.next.connect_server = () => { throw { kind: "message", message: "No password is stored for Test." }; };
    await restored.click('[data-shell="connect"]');
    await until(() => restored.text('[data-shell="connect-failure"]').includes("No password is stored"), "the connection error");
    check("start: a failed connection says why and offers to connect again", restored.count('[data-shell="connect"]') === 1 && restored.text('[data-shell="connect-failure"] strong') === "Подключиться не удалось", restored.text('[data-shell="connect-failure"]'));
    await restored.click('[data-shell="connect"]');
    await until(() => restored.fake.argsOf("list_services").length === 1, "the restored section to load");
    check("start: connecting opens the restored section", restored.fake.argsOf("connect_server")[0]?.serverId === "s1");
    restored.close();

    check("shell: on Linux the app draws the window buttons on the right", count(".window-controls [data-window]") === 3 && $(".app-header").lastElementChild === $(".window-controls") && !$('[data-shell="system-buttons"]'));
    // На macOS кнопки рисует система, и полоса оставляет под них место: на весь экран оно не нужно.
    const macos = await openFrame("macos", '[data-shell="server-list"]');
    const space = '[data-shell="system-buttons"]';
    check("shell: on macOS the system draws the window buttons", macos.count("[data-window]") === 0 && macos.count(space) === 1);
    check("shell: the space for them does not grow with the interface", Math.round(macos.rect(space).width) === 50 && macos.rect(space).left === 0 && macos.rect(".brand").left === macos.rect(space).right, String(macos.rect(space).width));
    macos.fake.fullscreen = true;
    macos.fake.emit("tauri://resize", { width: 1920, height: 1080 });
    await until(() => macos.count(space) === 0, "the full screen window");
    check("shell: a full screen window leaves no empty space", macos.rect(".brand").left === 0);
    macos.fake.fullscreen = false;
    macos.fake.emit("tauri://resize", { width: 1100, height: 700 });
    await until(() => macos.count(space) === 1, "the usual window");
    check("shell: the space comes back with the window buttons", macos.rect(".brand").left > 0);
    macos.close();

    const tooNew = await openFrame("tooNew", ".startup-error");
    check("start: a newer database is explained with its location", tooNew.text(".startup-error").includes("/data/servmgrbox.sqlite3") && tooNew.text("h1").includes("newer version"), tooNew.text(".startup-error"));
    check("start: nothing else is asked of the backend after that", tooNew.fake.calls.every((call) => ["get_startup_error", "set_quit_label"].includes(call.command) || call.command.startsWith("plugin:")), tooNew.fake.calls.map((call) => call.command).join());
    tooNew.close();

    const bare = await openFrame("bare", '[data-server-open="s1"]');
    await bare.click('[data-server-open="s1"]');
    await until(() => bare.text('[data-section="services"]').includes("systemd"), "the capabilities");
    await bare.click('[data-section="services"]');
    check("shell: a section the server cannot offer says why and stays closed", bare.count('[data-section="services"][aria-disabled=true]') === 1 && bare.fake.argsOf("list_services").length === 0);
    bare.close();
  }

  /** Операции: очередь, отмена, долгая работа и то, что остаётся в списке. */
  async function operationScenarios() {
    /** Строки списка операций в этом состоянии. */
    const rows = (state) => [...document.querySelectorAll(`[data-operation][data-state="${state}"]`)];
    const rowOf = (name) => [...document.querySelectorAll("[data-operation]")].find((row) => row.textContent.includes(name));
    const listText = () => text('[data-shell="operation-list"]');
    const cancelRequests = (operationId) => fake.argsOf("cancel_operation").filter((args) => args.operationId === operationId).length;
    await switchTo("s1");
    await clearOutcomes();
    await showFiles();

    // Пять файлов: загружаются все, один за другим.
    const before = uploads().length;
    fake.hold("upload_path");
    for (const name of ["a", "b", "c", "d", "e"]) await drop(`/local/${name}.bin`);
    await showOperations();
    check("operations: one upload runs and the rest wait their turn", uploads().length === before + 1 && rows("running").length === 1 && rows("queued").length === 4, `${uploads().length - before} sent, ${rows("queued").length} waiting`);
    check("operations: the bar counts what runs and what waits", text('[data-shell="operation-summary"]') === "Running: 1, waiting: 4", text('[data-shell="operation-summary"]'));
    check("operations: every transfer is named after its file and its server", ["a.bin", "c.bin", "e.bin", "Test"].every((part) => listText().includes(part)), listText());
    const firstUpload = uploads().at(-1);
    fake.emit("transfer-progress", { transferId: firstUpload.operationId, completedBytes: 512, totalBytes: 2048, completedFiles: 0, totalFiles: 1 });
    await pause(40);
    check("operations: the progress of a transfer is shown on its own row", rowOf("a.bin").textContent.includes("512 B of 2 KB") && !rowOf("b.bin").textContent.includes("512 B") && text(".operation-bar .detail").includes("25%"), rowOf("a.bin").textContent);

    rowOf("c.bin").querySelector('[data-shell="cancel-one"]').click();
    await pause();
    check("operations: a waiting upload is cancelled at once and never reaches the server", !$('[data-shell="confirm"]') && rows("queued").length === 3 && !rowOf("c.bin") && uploads().length === before + 1);

    // Уход с сервера передачу не останавливает, а экраны того же сервера её не ждут.
    await switchTo("s2");
    check("operations: leaving the server does not cancel its transfers", rows("running").length === 1 && cancelRequests(firstUpload.operationId) === 0);
    await switchTo("s1");
    await showCron();
    check("operations: a list is read while a transfer runs on the same server", rows("running").length === 1 && rows("queued").length === 3);

    // Два действия подряд на одном сервере, и уход с экрана посреди первого.
    const actions = fake.argsOf("run_cron_action").length;
    fake.hold("run_cron_action");
    await cronAct("/usr/bin/backup", "disable");
    await cronAct("/usr/bin/rotate", "disable");
    check("operations: the second action waits for the first", fake.argsOf("run_cron_action").length === actions + 1 && rows("queued").some((row) => row.dataset.operation === "run_cron_action"), `${fake.argsOf("run_cron_action").length - actions} sent`);
    const firstAction = fake.argsOf("run_cron_action").at(-1);
    await showFiles();
    await switchTo("s2");
    check("operations: leaving the screen and the server cancels no action", cancelRequests(firstAction.operationId) === 0 && rows("running").some((row) => row.dataset.operation === "run_cron_action"));
    fake.release("run_cron_action");
    await until(() => fake.argsOf("run_cron_action").length === actions + 2, "the second action");
    check("operations: the second action starts when the first is answered", true);

    fake.release("upload_path");
    await until(() => uploads().length === before + 4 && idle(), "the remaining uploads");
    check("operations: the uploads go in the order they were dropped, without the cancelled one", uploads().slice(before).map((args) => args.localPath).join() === "/local/a.bin,/local/b.bin,/local/d.bin,/local/e.bin", uploads().slice(before).map((args) => args.localPath).join());
    const finished = await outcomeWith("e.bin");
    check("operations: what finished on another server is in the list with its server", finished.includes("Test") && finished.includes("Done"), finished);
    check("operations: finished work needs no attention", text('[data-shell="operations"]').trim() === "List of operations", text('[data-shell="operations"]'));
    await clearOutcomes();

    // Неудача, пока список закрыт: отметка в строке и причина в списке.
    await switchTo("s1");
    await showCron();
    fake.next.run_cron_action = () => { throw { kind: "message", message: "crontab: permission denied" }; };
    await cronAct("/usr/bin/backup", "disable");
    await until(() => text('[data-shell="operations"]').includes("Need attention: 1"), "the mark of a failure nobody has seen");
    check("operations: a failure is marked on the bar while the list is closed", !$('[data-shell="operation-list"]'));
    await showOperations();
    check("operations: the failure is in the list with its reason and its server", outcomes().includes("permission denied") && outcomes().includes("Test") && outcomes().includes("Failed"), outcomes());
    await pause();
    check("operations: the mark goes away once the list was opened", text('[data-shell="operations"]').trim() === "List of operations", text('[data-shell="operations"]'));
    await click('[data-shell="close-operations"]');
    await showOperations();
    check("operations: a result stays after the list was closed and opened again", outcomes().includes("permission denied"));
    await clearOutcomes();

    // Отмена идущего действия спрашивает, и итог назван честно.
    await showCron();
    fake.hold("run_cron_action");
    fake.next.run_cron_action = () => { throw { kind: "cancelled", message: "Operation cancelled" }; };
    await cronAct("/usr/bin/backup", "disable");
    await pause();
    const interruptedAction = fake.argsOf("run_cron_action").at(-1);
    await click('[data-shell="cancel-operation"]');
    await until(() => $('[data-shell="confirm"]'), "the question before interrupting an action");
    check("operations: interrupting a running action warns about the state of the server", text('[data-shell="confirm"]').includes("intermediate state") && text('[data-shell="confirm"]').includes("Test"), text('[data-shell="confirm"]'));
    await click('[data-shell="confirm-no"]');
    check("operations: declining keeps the action running", cancelRequests(interruptedAction.operationId) === 0 && Boolean($('[data-shell="cancel-operation"]')));
    await click('[data-shell="cancel-operation"]');
    await click('[data-shell="confirm-yes"]');
    check("operations: agreeing asks the backend to stop that action", cancelRequests(interruptedAction.operationId) === 1);
    fake.release("run_cron_action");
    const unwritten = await outcomeWith("Cancelled");
    check("operations: a change the server never started is called cancelled", unwritten.includes("nothing changed on the server") && text('[data-shell="operations"]').trim() === "List of operations", unwritten);
    await clearOutcomes();

    // Действие, о котором сервер не говорит, началось ли оно: итог «прервано», и список перечитывается.
    await showFiles();
    fake.hold("rename_remote_path");
    fake.next.rename_remote_path = () => { throw { kind: "cancelled", message: "Operation cancelled" }; };
    await pickFile("app.conf");
    await click('[data-files-action="rename"]');
    await fill('[data-files="name-input"]', "renamed.conf");
    await click('[data-files="name-submit"]');
    // Пока действие окна идёт, окно скрыто, чтобы строка операций была доступна, а список недоступен: второе действие не начать.
    check("files: while the action of a dialog runs the list cannot start another", !$("dialog[open]") && $(".files-screen .list").inert && Boolean($('[data-shell="cancel-operation"]')), `${Boolean($("dialog[open]"))} ${$(".files-screen .list").inert}`);
    const listings = fake.argsOf("list_remote_folder").length;
    await click('[data-shell="cancel-operation"]');
    await confirmYes();
    fake.release("rename_remote_path");
    const interrupted = await outcomeWith("Interrupted");
    check("operations: an interrupted action says it may have run", interrupted.includes("may have run") && text('[data-shell="operations"]').trim() !== "", interrupted);
    await until(() => fake.argsOf("list_remote_folder").length > listings && idle(), "the folder to be read again");
    check("files: the dialog comes back after an interrupted action with what was typed", $('[data-files="name-input"]')?.value === "renamed.conf");
    await click('[data-files="name-cancel"]');
    check("files: the selection survives the reread of the folder", $(`${fileRow("app.conf")} input`).checked && text('[data-files="selected"]').includes("app.conf"), text('[data-files="selected"]'));
    await click('[data-files-action="clear"]');
    check("operations: the screen reads its data again after an interruption", true);
    await clearOutcomes();

    // Двум операциям нужен мастер-пароль: вопрос один.
    await showFiles();
    const unlocks = fake.argsOf("unlock_credentials").length;
    const lockedUploads = uploads().length;
    fake.locked = true;
    fake.emit("tauri://drag-drop", { paths: ["/local/locked.bin"] });
    $('[data-section="cron"]').click();
    await until(() => $('[data-question="unlock"]'), "the master password question");
    await pause(150);
    check("operations: two operations ask for the master password once", count('[data-question="unlock"]') === 1);
    await fill('[data-question="password"]', "master-password");
    await submit('[data-question="unlock"] form');
    await until(() => !$('[data-question="unlock"]') && idle() && count("[data-cron-row]") === 2, "both operations to go on");
    check("operations: after one answer both operations go on", fake.argsOf("unlock_credentials").length === unlocks + 1 && uploads().length === lockedUploads + 2 && !$("dialog[open]"), `${fake.argsOf("unlock_credentials").length - unlocks} unlocks, ${uploads().length - lockedUploads} upload calls`);
    await clearOutcomes();

    // Вопрос каркаса ложится поверх списка операций, и после отказа список на месте.
    await showFiles();
    fake.hold("upload_path");
    await drop("/local/one.bin");
    await drop("/local/two.bin");
    await click('[data-shell="server-list"]');
    await until(() => $('[data-server="s2"] [data-server-action="delete"]'), "the list of servers");
    await showOperations();
    await click('[data-server="s2"] [data-server-action="delete"]');
    await until(() => $('[data-shell="confirm"]'), "the question before the removal");
    await confirmNo();
    check("operations: a refused question leaves the list and what waits in it", Boolean(rowOf("two.bin")?.querySelector('[data-shell="cancel-one"]')) && fake.argsOf("delete_server").length === 0);
    await switchTo("s1");

    // Закрытие вкладки при незавершённой работе.
    await click(`${tab("s1")} .close`);
    await until(() => $('[data-shell="confirm"]'), "the question before closing a busy tab");
    check("operations: closing a busy tab names the server and its unfinished work", ["Test", "one.bin", "two.bin"].every((part) => text('[data-shell="confirm"]').includes(part)), text('[data-shell="confirm"]'));
    await click('[data-shell="confirm-no"]');
    check("operations: staying keeps the tab and the queue", Boolean($(tab("s1"))) && (await showOperations(), rows("queued").length === 1));
    const runningUpload = uploads().at(-1);
    const sentBeforeClose = uploads().length;
    await click(`${tab("s1")} .close`);
    await click('[data-shell="confirm-yes"]');
    const dropped = await outcomeWith("Not started");
    check("operations: after agreeing the tab is closed and what waited does not start", !$(tab("s1")) && dropped.includes("two.bin") && uploads().length === sentBeforeClose, dropped);
    check("operations: what was running is not interrupted by closing the tab", cancelRequests(runningUpload.operationId) === 0 && Boolean(rowOf("one.bin")));
    fake.release("upload_path");
    const completed = await outcomeWith("one.bin");
    check("operations: it finishes and its result is in the list", completed.split("\n").some((line) => line.includes("one.bin") && line.includes("Done")), completed);
    await clearOutcomes();
    await openServer("s1");

    // Закрытие окна при идущем действии.
    const destroyed = () => fake.calls.filter((call) => call.command === "plugin:window|destroy").length;
    const refusals = () => fake.argsOf("refuse_quit").length;
    await showCron();
    fake.hold("run_cron_action");
    await cronAct("/usr/bin/backup", "disable");
    await pause();
    fake.emit("tauri://close-requested", null);
    await until(() => $('[data-shell="confirm"]'), "the question before closing the window");
    check("operations: closing the window during an action warns that its outcome will stay unknown", text('[data-shell="confirm"]').includes("stay unknown") && destroyed() === 0, text('[data-shell="confirm"]'));
    // Просят ещё раз, пока вопрос уже открыт: второго нет, а ответ один на обе просьбы.
    fake.emit("tauri://close-requested", null);
    await pause(150);
    check("operations: a repeated request to close asks no second question", count('[data-shell="confirm"]') === 1 && destroyed() === 0);
    const beforeRefusal = refusals();
    await click('[data-shell="confirm-no"]');
    await pause(150);
    check("operations: declining keeps the window and tells the system so", destroyed() === 0 && refusals() > beforeRefusal && !$('[data-shell="confirm"]'), String(refusals()));
    fake.release("run_cron_action");
    await until(() => idle() && !$('[data-shell="cancel-operation"]'), "the action to finish");
    fake.emit("tauri://close-requested", null);
    await until(() => $('[data-shell="confirm"]'), "the question about the connections");
    check("operations: without running work only the connections are asked about", text('[data-shell="confirm"]').includes("will close") && !text('[data-shell="confirm"]').includes("stay unknown"), text('[data-shell="confirm"]'));
    const refused = refusals();
    await click('[data-shell="confirm-yes"]');
    await pause(150);
    check("operations: the consent closes the window without a second question", !$('[data-shell="confirm"]') && destroyed() === 1 && refusals() === refused, String(destroyed()));
    await clearOutcomes();
  }

  /**
   * Операция кончается, когда пользователь уже занят другим: её исход, её
   * вопросы и перерисовка экрана не должны попадать на чужой сервер и стирать
   * то, что открыто и набрано.
   */
  async function backgroundScenarios() {
    const rows = (state) => [...document.querySelectorAll(`[data-operation][data-state="${state}"]`)];
    const cancelled = (operationId) => fake.argsOf("cancel_operation").some((args) => args.operationId === operationId);
    const quiet = async (what) => { await until(idle, what); await pause(150); };
    const screen = () => text(".content-area");
    const filesShown = () => until(folderShown, "the file list");
    const hostKey = (fingerprint) => ({ kind: "hostKeyUnknown", host: "web", port: 22, keyType: "Ed25519", fingerprint });
    const asked = () => $(agree);
    fake.commands = [fake.command("c1", "uptime", "uptime", { serverId: null })];
    /** Выбирает сохранённую команду и запускает её. */
    const runUptime = async () => { if (!$('[data-commands="run"]')) await click('[data-commands-row="uptime"]'); await click('[data-commands="run"]'); };
    await switchTo("s1");
    await clearOutcomes();
    await showFiles();
    await filesShown();

    // Несколько файлов из окна выбора: все встают в очередь сервера, для которого выбраны.
    const before = uploads().length;
    fake.picked = ["/local/p1.bin", "/local/p2.bin"];
    fake.hold("upload_path");
    await click('[data-files="upload"] > button');
    await click('[data-menu-item="files"]');
    await until(() => uploads().length === before + 1, "the first picked file to start");
    await showOperations();
    // Рядом может идти фоновое чтение: в списке операций видно и его.
    const picked = (state) => rows(state).filter((row) => row.textContent.includes(".bin")).length;
    check("background: every picked file is queued at once", picked("running") === 1 && picked("queued") === 1, `${picked("running")} running, ${picked("queued")} waiting`);
    await switchTo("s2");
    await showFiles();
    fake.release("upload_path");
    await until(() => uploads().length === before + 2 && idle(), "the second picked file");
    check("background: picked files go to the server they were picked for", uploads().slice(before).every((args) => args.serverId === "s1"), uploads().slice(before).map((args) => args.serverId).join());
    fake.picked = null;
    await clearOutcomes();

    // Вывод и ошибка команды, начатой на одном сервере, не показываются на экране другого.
    const runOnFirst = async () => {
      await switchTo("s1");
      await openSection("commands");
      await until(() => $('[data-commands-row="uptime"]') && idle(), "the saved commands of the first server");
      fake.hold("run_saved_command");
      await runUptime();
      await switchTo("s2");
      await openSection("commands");
      await until(() => $('[data-commands-row="uptime"]') && idle(), "the saved commands of the second server");
      fake.release("run_saved_command");
      await quiet("the command to finish");
    };
    await runOnFirst();
    check("background: the output of a command does not appear on another server", !screen().includes("on s1"), screen().slice(0, 300));
    fake.next.run_saved_command = () => { throw { kind: "message", message: "boom on the first server" }; };
    await runOnFirst();
    check("background: a failed action is not shown as an error of another server", !`${notice()}${screen()}`.includes("boom on the first server"), notice());
    const failure = await outcomeWith("boom on the first server");
    check("background: the failure stays in the list under its own server", failure.split("\n").some((line) => line.includes("boom on the first server") && line.includes("Test")), failure);
    await clearOutcomes();

    // Два файла, и оба уже есть на сервере: спросить нужно про каждый.
    await switchTo("s1");
    await showFiles();
    await filesShown();
    const overwrites = () => uploads().filter((args) => args.overwrite).length;
    const overwritesBefore = overwrites();
    fake.next.upload_path = () => { fake.next.upload_path = conflict; conflict(); };
    await drop("/local/x.conf");
    await drop("/local/y.conf");
    await until(() => $('[data-shell="confirm"]') && idle(), "the first replace question");
    await confirmYes();
    await pause(250);
    const askedAgain = Boolean($('[data-shell="confirm"]'));
    check("background: every file that already exists gets its own question", askedAgain);
    if (askedAgain) await confirmYes();
    await quiet("the replaced uploads");
    check("background: both files are replaced after two agreements", overwrites() === overwritesBefore + 2, `${overwrites() - overwritesBefore} replaced`);
    await clearOutcomes();

    // Набранное в форме переживает конец фоновой операции.
    const folderName = '[data-files="name-input"]';
    fake.hold("upload_path");
    await drop("/local/slow.bin");
    await click('[data-files="create"] > button');
    await click('[data-menu-item="folder"]');
    await fill(folderName, "typed-name");
    $(folderName).focus();
    $(folderName).setSelectionRange(2, 4);
    fake.release("upload_path");
    await quiet("the background upload");
    check("background: what is typed in a form survives the end of another operation", $(folderName)?.value === "typed-name", JSON.stringify($(folderName)?.value));
    check("background: the cursor stays where it was in that form", document.activeElement === $(folderName) && $(folderName)?.selectionStart === 2 && $(folderName)?.selectionEnd === 4, `${document.activeElement?.tagName} ${$(folderName)?.selectionStart}-${$(folderName)?.selectionEnd}`);
    await click('[data-files="name-cancel"]');

    // Действие, которое кончилось, не закрывает вопрос другой операции.
    fake.files["/etc/tmp.txt"] = { content: "", sha: "0", lineEnding: "lf" };
    await click('[data-files="refresh"]');
    await until(() => $(fileRow("tmp.txt")) && idle(), "the file to delete");
    fake.hold("delete_remote_paths");
    await pickFile("tmp.txt");
    await click('[data-files-action="delete"]');
    await confirmYes();
    fake.next.list_file_systems = () => { throw hostKey("SHA256:BACKGROUND"); };
    await openSection("disk");
    await until(asked, "the host key question of another operation");
    fake.release("delete_remote_paths");
    await pause(250);
    const stillAsked = Boolean(asked());
    check("background: an action that ends does not close a question it did not ask", stillAsked && !("/etc/tmp.txt" in fake.files));
    if (stillAsked) await click(agree);
    await quiet("the answer to be used");
    check("background: the answer reaches the operation that asked", fake.argsOf("accept_host_key").some((args) => JSON.stringify(args).includes("SHA256:BACKGROUND")));

    // Вопрос фоновой операции не уносит с собой открытый редактор.
    await showFiles();
    await filesShown();
    fake.hold("upload_path");
    fake.next.upload_path = () => { throw hostKey("SHA256:EDITOR"); };
    await drop("/local/z.bin");
    await openEditor();
    await fill(editorArea, "unsaved text\n");
    // Под редактором папка не видна: перетаскивание в него ничего не загружает.
    const droppedBefore = uploads().length;
    await drop("/local/blind.bin");
    check("files: a drop over the open editor uploads nothing", uploads().length === droppedBefore);
    fake.release("upload_path");
    await until(asked, "the host key question over the editor");
    await click(agree);
    await quiet("the upload after the answer");
    check("background: the editor comes back with its text after a question of another operation", editorText() === "unsaved text\n", JSON.stringify(editorText()));

    // Escape в вопросе каркаса не закрывает редактор под ним.
    await closeEditor();
    await openSection("commands");
    await until(() => $('[data-commands-row="uptime"]') && idle(), "the saved commands");
    fake.hold("run_saved_command");
    await runUptime();
    await showFiles();
    await filesShown();
    await openEditor();
    await fill(editorArea, "unsaved text\n");
    await click('[data-shell="operations"]');
    await click('[data-operation="run_saved_command"][data-state="running"] [data-shell="cancel-one"]');
    await until(() => $('[data-shell="confirm"]'), "the question before cancelling");
    await pressEscape();
    check("background: Escape in a question of the shell leaves the editor under it open", editorText() === "unsaved text\n", JSON.stringify(editorText()));
    if ($('[data-shell="confirm"]')) await click('[data-shell="confirm-no"]');
    fake.release("run_saved_command");
    await quiet("the command to finish");
    await closeEditor();
    await clearOutcomes();

    // Конец загрузки не обрывает чтение другого раздела того же сервера.
    await filesShown();
    fake.hold("upload_path");
    await drop("/local/r.bin");
    const servicesBefore = fake.argsOf("list_services").length;
    fake.hold("list_services");
    await openSection("services");
    await until(() => fake.argsOf("list_services").length > servicesBefore, "the services to be read");
    const reading = fake.argsOf("list_services").at(-1);
    fake.release("upload_path");
    await pause(300);
    check("background: the end of an upload does not cancel what another section reads", !cancelled(reading.operationId), JSON.stringify(fake.argsOf("cancel_operation").slice(-2)));
    fake.release("list_services");
    await quiet("the services");
    await clearOutcomes();

    // Работа, которая кончилась после отключения, не делает сервер снова «подключённым».
    await showFiles();
    await filesShown();
    fake.hold("upload_path");
    await drop("/local/last.bin");
    await until(() => uploads().at(-1)?.localPath === "/local/last.bin", "the last upload to start");
    await click(`${tab("s1")} .close`);
    await click('[data-shell="confirm-yes"]');
    await until(() => !$(tab("s1")), "the tab to close");
    fake.release("upload_path");
    await outcomeWith("last.bin");
    await quiet("the last upload");
    if (!$('[data-server-open="s1"]')) await click('[data-shell="server-list"]');
    check("background: work that ends after the disconnect does not mark the server as connected", Boolean($('[data-server-open="s1"]')) && !$('[data-server-open="s1"] .connected'), $('[data-server-open="s1"]')?.outerHTML.slice(0, 300));
    await clearOutcomes();
    await openServer("s1");
  }

  /**
   * Отклонённый вход: карточка говорит, чем входили и что проверить, а кнопки
   * открывают форму того сервера, который отказал. У `s1` сохранён вход по
   * паролю, у `s2` — по ключу.
   */
  async function loginScenarios() {
    const page = await openFrame("keyLogin", '[data-shell="connect"]');
    const quiet = async (frame) => { await until(() => frame.fake.busy() === 0, "the frame to finish"); await pause(150); };
    const flat = (selector) => page.text(selector).replace(/\s+/g, " ").trim();
    const card = () => flat(".connect-card");
    const checks = () => [...page.window.document.querySelectorAll("[data-login-check]")].map((item) => item.dataset.loginCheck).join();
    const fixes = () => [...page.window.document.querySelectorAll("[data-login-fix]")].map((item) => item.dataset.loginFix).join();
    const focused = () => page.window.document.activeElement;
    const dialog = '[data-server-form="dialog"]';
    const reject = async (shown, login, detail = "denied", serverId = shown, target = null) => {
      await page.click(tab(shown));
      page.fake.next.connect_server = () => { throw page.fake.connectionFailure("authentication", serverId, detail, target, login); };
      await page.click('[data-shell="connect"]');
      await quiet(page);
    };
    const shut = async () => { await page.click('[data-server-form="cancel"]'); await quiet(page); };

    await reject("s2", { username: "anna", method: "privateKey", key: "~/.ssh/work", offers: ["publicKey", "password"] });
    check("rejected login: the user, the key and both ways are named", card().includes("Входили как «anna» по ключу ~/.ssh/work") && card().includes("принимает и пароль, и ключ") && card().includes("сервер не говорит"), card());
    check("rejected login: the username and the key on the server are to be checked", checks() === "username,keyAdded" && fixes() === "username,key,byPassword" && page.count('[data-shell="edit-server"]') === 0, `${checks()} | ${fixes()}`);
    const frame = page.window.frameElement;
    const before = { width: frame.style.width, height: frame.style.height };
    Object.assign(frame.style, { width: "640px", height: "480px" });
    await pause(200);
    const last = [...page.window.document.querySelectorAll("[data-login-fix]")].at(-1);
    last.scrollIntoView({ block: "end" });
    await pause();
    const place = last.getBoundingClientRect();
    check("rejected login: in the smallest window every button is within reach", place.top >= 0 && place.bottom <= 480 && place.right <= 640 && page.window.document.documentElement.scrollWidth <= 640, `${place.top}..${place.bottom}, ${place.right}`);
    Object.assign(frame.style, before);
    await page.click('[data-shell="settings"]');
    await page.click('dialog[open] input[name="language"][value="en"]');
    check("rejected login: the advice follows the language", card().includes("tried to log in as “anna” with the key ~/.ssh/work") && !/[а-яё]/i.test(flat('[data-shell="login-advice"]')), card());
    await page.click('dialog[open] input[name="language"][value="ru"]');
    await page.click('[data-shell="close-settings"]');

    await page.click('[data-login-fix="username"]');
    await quiet(page);
    check("rejected login: 'Change the username' opens the form at the username", page.count(dialog) === 1 && focused().dataset.serverField === "username", focused().outerHTML.slice(0, 120));
    await shut();
    check("rejected login: a form where nothing was changed closes without a question", page.count("dialog[open]") === 0);

    // Другой способ живёт только в форме.
    const saves = page.fake.argsOf("save_server").length;
    await page.click('[data-login-fix="byPassword"]');
    await quiet(page);
    check("rejected login: 'Log in with a password' opens the form at the password", page.find('[data-server-auth="password"]').checked && focused().type === "password" && Boolean(focused().closest('[data-server-secret="password"]')), focused().outerHTML.slice(0, 120));
    check("rejected login: the saved server stays as it was", page.fake.argsOf("save_server").length === saves);

    // Пароль: сам он нигде не показан, root назван отдельно.
    await shutChanged();
    await reject("s1", { username: "root", offers: null });
    check("rejected login: a password and root have advice of their own", card().includes("Входили как «root» по паролю") && checks() === "username,root,password", `${checks()} | ${card()}`);
    check("rejected login: silence of the server is not taken for an answer", card().includes("он не сообщил") && fixes() === "username,password", fixes());
    await page.click('[data-login-fix="password"]');
    await quiet(page);
    check("rejected login: 'Type another password' shows the field at once", focused().type === "password" && focused().value === "", focused().outerHTML.slice(0, 120));
    await shut();
    check("rejected login: an empty field of a new password is not a change", page.count("dialog[open]") === 0);

    // Способ не подходит: об этом сказано раньше всего, а проверять нечего.
    await reject("s1", { username: "anna", offers: ["publicKey"] }, "");
    check("rejected login: a server that takes only keys says so first", flat('[data-shell="connect-failure"]').includes("Войти по одному паролю этот сервер не даёт, и пароль ему не отправлен") && checks() === "" && fixes() === "byKey" && page.count('[data-shell="edit-server"]') === 1, card());
    await page.click('[data-login-fix="byKey"]');
    await quiet(page);
    check("rejected login: 'Log in with a key' opens the form at the key file", page.find('[data-server-auth="privateKey"]').checked && focused().dataset.serverField === "keyPath", focused().outerHTML.slice(0, 120));
    await shutChanged();
    await reject("s2", { username: "anna", method: "privateKey", key: "~/.ssh/work", offers: ["password"] }, "");
    check("rejected login: a server that takes only passwords says so first", flat('[data-shell="connect-failure"]').includes("Войти по одному ключу этот сервер не даёт") && fixes() === "byPassword", card());
    await reject("s1", { username: "anna", offers: ["keyboardInteractive"], secondFactor: true }, "Verification code:");
    check("rejected login: a second factor is named as probable, and the password can still be corrected", card().includes("Вероятно, он просит второй фактор") && card().includes("такой вход приложение не поддерживает") && checks() === "username,password" && fixes() === "username,password", card());

    // Отказал промежуточный сервер: и слова, и форма — о нём.
    await reject("s2", { username: "gatekeeper", offers: ["password"] }, "denied", "s1", "Other");
    check("rejected login: on a bastion its own user is named", card().includes("Входили как «gatekeeper»") && card().includes("через «Test»"), card());
    await page.click('[data-login-fix="username"]');
    await quiet(page);
    check("rejected login: on a bastion its own form is opened", page.value('[data-server-field="name"]') === "Test" && focused().dataset.serverField === "username", page.value('[data-server-field="name"]'));
    await shut();
    page.close();

    /** Закрывает форму, в которой выбран другой способ: она обязана спросить. */
    async function shutChanged() {
      await page.click('[data-server-form="cancel"]');
      await until(() => page.count('[data-shell="confirm"]') === 1, "the question about the changes");
      check("rejected login: a form with another way to log in asks before closing", page.count(dialog) === 1 && page.fake.argsOf("save_server").length === saves);
      await page.click('[data-shell="confirm-yes"]');
      await quiet(page);
    }
  }

  /**
   * Карточка сервера: сохраняется с любым числом пустых полей, ошибка стоит у
   * своего поля, а предостережение видно в списке, в любом разделе и над
   * развёрнутым терминалом.
   */
  async function cardScenarios() {
    const page = await openFrame("restored", '[data-shell="connect"]');
    const quiet = async () => { await until(() => page.fake.busy() === 0, "the frame to finish"); await pause(150); };
    const field = (name) => `[data-server-field="${name}"]`;
    const strip = '[data-shell="caution"]';
    const flat = (selector) => page.text(selector).replace(/\s+/g, " ").trim();
    const edit = async (id) => { if (!page.count("[data-server]")) await page.click('[data-shell="server-list"]'); await page.click(`[data-server="${id}"] [data-server-action="edit"]`); await quiet(); };
    const save = async () => { await page.click('[data-server-form="save"]'); await quiet(); };
    const last = () => page.fake.argsOf("save_server").at(-1)?.draft.card;

    check("card: a server without a caution has no strip", page.count(strip) === 0);
    await edit("s2");
    check("card: the form says that the card is not encrypted", flat('[data-server-form="dialog"]').includes("без шифрования: паролей сюда не записывайте"));
    await page.fill(field("responsible"), "Анна");
    await save();
    check("card: one field is enough, the rest stay empty", page.count("dialog[open]") === 0 && JSON.stringify(last()) === JSON.stringify({ responsible: "Анна", hosting: "", backupPlace: "", backupCheckedOn: "", caution: "" }), JSON.stringify(last()));
    await page.fill('[data-shell="server-search"]', "анна");
    check("card: the server is found by who is responsible", page.count("[data-server]") === 1 && page.count('[data-server="s2"]') === 1);
    await page.fill('[data-shell="server-search"]', "");

    await edit("s2");
    check("card: the saved card is in the form", page.value(field("responsible")) === "Анна");
    check("card: a day that was never written looks empty", page.value(field("backupCheckedOn")) === "" && page.find(field("backupCheckedOn")).type === "text");
    await page.click('[data-server-form="checked-today"]');
    check("card: 'Today' writes the day of this computer", /^\d{4}-\d{2}-\d{2}$/u.test(page.value(field("backupCheckedOn"))) && new Date(`${page.value(field("backupCheckedOn"))}T00:00`).toDateString() === new Date().toDateString(), page.value(field("backupCheckedOn")));
    await page.fill(field("backupCheckedOn"), "2099-01-01");
    const saves = page.fake.argsOf("save_server").length;
    page.fake.next.get_server_change_effect = () => { throw { kind: "serverFailed", reason: "futureDate", field: "backupCheckedOn", detail: "" }; };
    await save();
    const day = page.find(field("backupCheckedOn"));
    check("card: a day that has not come is named at its field and nothing is saved", day.getAttribute("aria-invalid") === "true" && page.window.document.activeElement === day && flat('[data-server-form="dialog"]').includes("Этот день ещё не наступил") && page.fake.argsOf("save_server").length === saves);
    await page.fill(field("backupCheckedOn"), "2026-12-01");
    check("card: a corrected day is no longer called wrong", day.getAttribute("aria-invalid") === "false");
    await page.fill(field("caution"), "<b>Базу</b> не перезапускать");
    await save();
    check("card: the day travels as year, month and day", last().backupCheckedOn === "2026-12-01", JSON.stringify(last()));
    check("card: the caution is in the server list as text", flat('[data-server="s2"] [data-server-list="caution"]') === "<b>Базу</b> не перезапускать" && page.count('[data-server-list="caution"]') === 1);

    await page.click('[data-server-open="s2"]');
    await until(() => page.count(`${tab("s2")} .status-dot.connected`) === 1, "the server to connect");
    await quiet();
    check("card: the caution stands with the name of the server", flat(strip) === "Other: <b>Базу</b> не перезапускать" && page.count(`${strip} b`) === 0, flat(strip));
    check("card: a caution that fits has nothing to open", page.count('[data-shell="caution-toggle"]') === 0);
    await page.click('[data-section="overview"]');
    await quiet();
    check("card: the caution stays in another section", page.count(strip) === 1);
    await page.click('[data-section="terminal"]');
    await until(() => page.count(".xterm") === 1, "the terminal");
    await quiet();
    await page.click('[data-shell="dock-maximize"]');
    const [above, dock] = [strip, '[data-shell="dock"]'].map(page.rect);
    check("card: the caution stands over a terminal that took the whole place", above.height > 0 && above.bottom <= dock.top + 1 && dock.height > 300, `${above.top}..${above.bottom} / ${dock.top}`);
    await page.click('[data-shell="dock-maximize"]');
    await page.click(tab("s1"));
    check("card: the caution of one server is not shown on another", page.count(strip) === 0);

    // Длинный текст в самом маленьком окне: строка одна, раздел виден, текст открывается.
    await edit("s2");
    const long = `${"Базу перезапускать только после звонка владельцу. ".repeat(9)}\nКонец.`;
    await page.fill(field("caution"), long);
    await save();
    await page.click('[data-server-open="s2"]');
    await quiet();
    const frame = page.window.frameElement;
    const before = { width: frame.style.width, height: frame.style.height };
    Object.assign(frame.style, { width: "640px", height: "480px" });
    await pause(250);
    const small = page.rect(strip);
    check("card: a long caution takes one line", small.height <= 40 && page.count('[data-shell="caution-toggle"]') === 1 && page.window.document.documentElement.scrollWidth <= 640, `${small.height}`);
    await page.click('[data-shell="caution-toggle"]');
    await pause(100);
    const whole = page.find(`${strip} p`);
    check("card: the whole caution can be read, and the section stays in sight", page.rect(strip).height > small.height && page.rect(strip).height <= 120 && whole.scrollHeight >= whole.clientHeight && page.rect(".screen").height > 60 && whole.textContent.includes("Конец."), `${page.rect(strip).height} / ${page.rect(".screen").height}`);
    await page.click('[data-shell="caution-toggle"]');
    check("card: it closes back to one line", page.rect(strip).height <= 40);
    Object.assign(frame.style, before);

    // Копия берёт карточку с собой.
    await page.click('[data-shell="server-list"]');
    await page.click('[data-server="s2"] [data-server-action="duplicate"]');
    await quiet();
    check("card: a copy takes the card", page.value(field("responsible")) === "Анна" && page.value(field("caution")).includes("Конец."));
    page.close();
  }

  /**
   * Опись серверов: поиск по ней в списке и палитре, окно описи без подключения,
   * чтение после подключения и чтение от root по кнопке.
   */
  async function inventoryScenarios() {
    const page = await openFrame("described", '[data-shell="connect"]');
    const quiet = async () => { await until(() => page.fake.busy() === 0, "the frame to finish"); await pause(150); };
    const flat = (selector) => page.text(selector).replace(/\s+/g, " ").trim();
    const found = () => page.attrs("[data-server]", "data-server").sort().join();
    const search = async (query) => { await page.fill('[data-shell="server-search"]', query); await pause(60); };
    const hits = (id) => `[data-server="${id}"] [data-inventory="hits"]`;
    const part = (name) => `[data-inventory-part="${name}"]`;
    const describe = async (id) => { await page.click(`[data-server="${id}"] [data-server-action="inventory"]`); await until(() => page.count('[data-inventory="dialog"]') === 1, "the inventory"); };

    await page.click('[data-shell="server-list"]');
    await search("shop.example.ru");
    check("inventory: a site is found without a connection, with its source and time", found() === "s1" && flat(hits("s1")).includes("Сайт shop.example.ru · nginx") && flat(hits("s1")).includes("по сведениям на") && page.fake.argsOf("connect_server").length === 0, flat(hits("s1")));
    await search("postgres");
    check("inventory: a database is found as a service and as an image", found() === "s1,s2" && flat(hits("s1")).includes("Служба postgresql.service") && flat(hits("s2")).includes("Контейнер <b>db</b> · postgres:16 · billing") && page.count(`${hits("s2")} b`) === 0, `${flat(hits("s1"))} | ${flat(hits("s2"))}`);
    await search("acme postgres");
    check("inventory: the group and the service are looked for together", found() === "s1", found());
    await search("80");
    check("inventory: a number finds the whole port", found() === "s1" && flat(hits("s1")).includes("Порт 80/tcp · nginx"), found());
    await search("8080");
    check("inventory: and not a part of another one", found() === "s2", found());
    await search("80/tcp");
    check("inventory: a port is found the way it is shown", found() === "s1", found());
    await search("nginx");
    check("inventory: three matches are shown and the rest are counted", page.count(`${hits("s1")} [data-inventory-hit]`) === 3 && flat(`${hits("s1")} [data-inventory="more"]`) === "и ещё 2 совпадения", flat(hits("s1")));
    await search("Test");
    check("inventory: a server found by its name needs no explanation", found() === "s1" && page.count(hits("s1")) === 0, found());
    await search("mongodb");
    check("inventory: nothing found says that not everything is known", flat('[data-server-list="not-found"]').includes("ничего не нашлось") && flat('[data-server-list="not-found"]').includes("не обо всех серверах: у 2 опись не прочитана или неполна"), flat('[data-server-list="not-found"]'));
    await search("");

    await page.window.dispatchEvent(new KeyboardEvent("keydown", { key: "k", code: "KeyK", ctrlKey: true, bubbles: true, cancelable: true }));
    await until(() => page.count(".command-palette") === 1, "the palette");
    await page.fill(".command-palette input", "who.example");
    await pause(60);
    check("inventory: the palette finds a site of Traefik", page.count('[data-palette="server:s2"]') === 1 && flat('[data-palette="server:s2"]').includes("Сайт who.example · Traefik · web · по сведениям на"), flat(".command-palette .list"));
    page.window.dispatchEvent(new KeyboardEvent("keydown", { key: "Escape", bubbles: true, cancelable: true }));
    await pause();

    await describe("s2");
    check("inventory: it opens without a connection and says so", page.count('[data-inventory="past"]') === 1 && page.count('[data-inventory="as-root"]') === 0 && page.fake.argsOf("connect_server").length === 0);
    check("inventory: the name of a container is text", flat(part("containers")).includes("<b>db</b>") && page.count(`${part("containers")} b`) === 0, flat(part("containers")));
    check("inventory: unread settings are counted, and the sources are named", flat(part("sites")).includes("2 файла настроек не прочитаны") && flat(part("sites")).includes("who.example Traefik · web".replace(" Traefik", "Traefik")) && flat(part("sites")).includes("Caddy"), flat(part("sites")));
    check("inventory: a server without systemd is told from one without services", flat(part("services")).includes("нет systemd"), flat(part("services")));
    check("inventory: a port without a known owner says so", flat(part("ports")).includes("чей порт, видно только root"), flat(part("ports")));
    check("inventory: backups nobody wrote about are not set, not absent", flat('[data-inventory-card="backupPlace"]') === "не указано" && page.count('[data-inventory-card="responsible"]') === 0, flat('[data-inventory="card"]'));
    await page.click('[data-inventory="edit"]');
    await until(() => page.count('[data-server-form="dialog"]') === 1, "the form");
    check("inventory: the card is edited in the form of the server", page.count("dialog[open]") === 1 && page.value('[data-server-field="name"]') === "Other");
    await page.fill('[data-server-field="backupPlace"]', "S3 billing");
    await page.click('[data-server-form="save"]');
    await quiet();
    check("inventory: it comes back with the new card, and what was read stays", flat('[data-inventory-card="backupPlace"]') === "S3 billing" && flat(part("containers")).includes("postgres:16"), flat('[data-inventory="card"]'));
    await page.click('[data-inventory="close"]');

    await describe("s3");
    check("inventory: a server never read is not an empty one", page.count('[data-inventory="never"]') === 5 && page.count('[data-inventory="empty"]') === 0, String(page.count('[data-inventory="never"]')));
    const frame = page.window.frameElement;
    const before = { width: frame.style.width, height: frame.style.height };
    Object.assign(frame.style, { width: "640px", height: "480px" });
    await pause(150);
    const box = page.rect('[data-inventory="dialog"]');
    check("inventory: the window fits the smallest one", box.left >= 0 && box.right <= 640 && box.top >= 0 && box.bottom <= 480 && page.window.document.documentElement.scrollWidth <= 640, `${box.left}..${box.right}, ${box.top}..${box.bottom}`);
    Object.assign(frame.style, before);
    await page.click('[data-inventory="close"]');

    // Подключение само дочитывает опись, а неудача части оставляет прежнее.
    page.fake.inventoryAnswers.s2 = {
      containers: { gap: "needsRoot" },
      services: { content: { part: "services", items: null } },
      sites: { content: { part: "sites", items: [{ name: "new.example", server: "nginx" }], servers: ["nginx"], unreadFiles: 1 }, complete: false },
      ports: { gap: "failed", detail: "<i>timed out</i>" },
    };
    page.fake.inventoryAsRoot = {
      containers: { content: { part: "containers", items: [{ name: "secret", image: "vault:1", state: "exited", project: null, sites: [] }] } },
      ports: { content: { part: "ports", items: [{ port: 8080, protocol: "tcp", address: "0.0.0.0", program: "java", unit: null, engine: null, programReadAt: null }] } },
      sites: { content: { part: "sites", items: [{ name: "closed.example", server: "nginx" }, { name: "new.example", server: "nginx" }], servers: ["nginx"], unreadFiles: 0 } },
    };
    await page.click('[data-server-open="s2"]');
    await until(() => page.count(`${tab("s2")} .status-dot.connected`) === 1, "the server to connect");
    check("inventory: nothing is read before the section", page.fake.argsOf("read_inventory_part").length === 0);
    await until(() => page.fake.argsOf("read_inventory_part").length === 5, "the inventory to be read", 8000);
    await quiet();
    check("inventory: after a connection it is read by itself, never as root, and the operation bar stays calm", page.fake.argsOf("read_inventory_part").every(({ serverId, asRoot }) => serverId === "s2" && asRoot === false) && flat(".operation-bar").includes("Операций нет"), flat(".operation-bar"));
    await page.click('[data-shell="server-list"]');
    await search("new.example");
    check("inventory: what was just read is found", found() === "s2", found());
    await search("");
    await describe("s2");
    check("inventory: a part that was not read keeps the past and names the reason", flat(part("containers")).includes("postgres:16") && flat(`${part("containers")} [data-inventory="failure"]`).includes("нужен root"), flat(part("containers")));
    check("inventory: names from containers that were not read again keep their own time", /who\.example\s?Traefik · web · по сведениям на/.test(flat(part("sites"))) && !/new\.example\s?nginx · по/.test(flat(part("sites"))), flat(part("sites")));
    check("inventory: the words of the server are text", flat(`${part("ports")} [data-inventory="failure"]`).includes("<i>timed out</i>") && page.count(`${part("ports")} i`) === 0 && flat(part("ports")).includes("8080/tcp"), flat(part("ports")));
    await page.click('[data-inventory="as-root"]');
    await quiet();
    const asRoot = page.fake.argsOf("read_inventory_part").filter((args) => args.asRoot).map((args) => args.part).join();
    check("inventory: the button reads as root only what root can tell more about", asRoot === "sites,containers,ports", asRoot);
    check("inventory: what root has read is shown with its time", flat(part("containers")).includes("secret") && flat(`${part("containers")} [data-inventory="read-at"]`).startsWith("Прочитано от root") && flat(part("sites")).includes("closed.example") && flat(part("ports")).includes("java") && page.count(`${part("containers")} [data-inventory="failure"]`) === 0, flat(part("containers")));
    check("inventory: nothing more to read as root, and the button is gone", page.count('[data-inventory="as-root"]') === 0);
    await page.click('[data-inventory="close"]');

    // Без контейнеров не видно и имён из меток Traefik: «сайтов нет» было бы неправдой.
    page.fake.inventoryAnswers.s3 = { containers: { gap: "needsRoot" } };
    await page.click('[data-server-open="s3"]');
    await until(() => page.fake.argsOf("read_inventory_part").filter(({ serverId }) => serverId === "s3").length === 5, "the third server to be read", 8000);
    await quiet();
    await page.click('[data-shell="server-list"]');
    await describe("s3");
    check("inventory: no sites is not said while the containers are unread", flat(`${part("sites")} [data-inventory="empty"]`).startsWith("В настройках nginx и Apache") && flat(`${part("sites")} [data-inventory="gap"]`).includes("Контейнеры не прочитаны"), flat(part("sites")));
    await page.click('[data-inventory="close"]');

    // За новым адресом может быть другая машина: прочитанное забыто, карточка нет.
    await page.click('[data-server="s1"] [data-server-action="edit"]');
    await quiet();
    await page.fill('[data-server-field="responsible"]', "Анна");
    await page.fill('[data-server-field="host"]', "10.0.0.99");
    await page.click('[data-server-form="save"]');
    await quiet();
    await search("shop.example.ru");
    check("inventory: a new address forgets what was read", page.count("[data-server]") === 0, found());
    await search("анна");
    check("inventory: but not the card", found() === "s1", found());
    page.close();
  }

  /** Обход серверов: вопросы до начала, ход, итог, остановка. */
  async function sweepScenarios() {
    const page = await openFrame("sweep", '[data-sweep="start"]');
    const { fake } = page;
    const flat = (selector) => page.text(selector).replace(/\s+/g, " ").trim();
    const visits = () => fake.argsOf("visit_server").length;
    const at = (name) => `[data-sweep="${name}"]`;
    const done = () => until(() => page.count(at("summary")) === 1, "the sweep to end", 15000);
    const failure = (serverId, step, target = null) => ({ outcome: "failed", failure: { step, serverId, server: `web-${serverId.slice(1).padStart(2, "0")}`, host: "10.0.0.7", port: 22, detail: "", target, message: "", login: null } });
    const order = page.attrs("[data-server]", "data-server").join();

    await page.click('[data-server-open="s1"]');
    await until(() => fake.argsOf("read_inventory_part").length === 5, "the inventory of the open server", 8000);
    await page.click('[data-shell="server-list"]');
    fake.locked = true;
    await page.click(at("start"));
    await until(() => page.count('[data-question="unlock"]') === 1, "the master password question");
    check("sweep: the master password is asked before the first visit", visits() === 0 && page.find(at("start")).disabled);
    await page.click('[data-question="refuse"]');
    await until(() => !page.find(at("start")).disabled, "the button to come back");
    check("sweep: a refusal starts nothing and is not a failure", visits() === 0 && page.count(at("done")) === 0 && page.count(at("running")) === 0);

    fake.visitMs = 250;
    await page.click(at("start"));
    await page.fill('[data-question="password"]', "correct horse");
    await page.enter('[data-question="password"]');
    await until(() => page.count(at("progress")) === 1 && visits() > 4, "the sweep to go");
    check("sweep: the progress is shown and the operation bar stays calm", /Обновляем опись: \d+ из 50/.test(flat(at("progress"))) && flat(at("current")) !== "" && flat(".operation-bar").includes("Операций нет"), `${flat(at("progress"))} | ${flat(".operation-bar")}`);
    check("sweep: a second one cannot be started", page.find(at("start")).disabled);
    await page.click(tab("s1"));
    await until(() => page.count(at("running")) === 0, "another section");
    const before = visits();
    await until(() => visits() > before, "the sweep to go on in another section");
    await page.click('[data-shell="server-list"]');
    check("sweep: it goes on in another section and is seen again", page.count(at("running")) === 1, flat(at("progress")));
    fake.visitMs = 20;
    await done();
    check("sweep: every server is visited once, four at a time at most", visits() === 50 && new Set(fake.argsOf("visit_server").map(({ serverId }) => serverId)).size === 50 && fake.widestVisits === 4, `${visits()} visits, ${fake.widestVisits} at a time`);
    check("sweep: all of them are said to be read", flat(at("summary")) === "Опись обновлена: прочитаны все 50 серверов." && page.count("[data-sweep-row]") === 0, flat(at("summary")));
    check("sweep: it opens no tabs, connects nothing and moves nobody", page.count("[data-tab]") === 1 && fake.argsOf("connect_server").length === 1 && page.count("[data-server] .connected") === 1 && page.attrs("[data-server]", "data-server").join() === order);

    // Причины: изменившийся ключ стоит первым, а за упавшим промежуточным никого не тревожат.
    for (const id of ["s6", "s8"]) fake.servers.find((server) => server.id === id).jumpHostId = "s7";
    Object.assign(fake.visitAnswers, {
      s3: { outcome: "hostKey", serverId: "s3", changed: true },
      s4: failure("s4", "timeout"),
      s5: { outcome: "read", gaps: { containers: "needsRoot" } },
      s6: failure("s7", "refused", "web-06"),
      s9: { outcome: "hostKey", serverId: "s9", changed: false },
    });
    fake.rejectedVisits.s10 = true;
    await page.click(at("start"));
    await done();
    const row = (id) => flat(`[data-sweep-row="${id}"]`);
    check("sweep: the numbers are not called a success", flat(at("summary")) === "Обновлено полностью 42 из 50. Частично — 1 сервер. Не обновлены 7 серверов.", flat(at("summary")));
    check("sweep: a changed key stands first and apart", page.attr("[data-sweep-row]", "data-sweep-row") === "s3" && page.find('[data-sweep-row="s3"]').classList.contains("danger") && row("s3").includes("Ключ сервера изменился"), row("s3"));
    check("sweep: every reason is named", row("s4").includes("web-04") && row("s5").includes("Контейнеры: нужен root") && row("s9").includes("незнаком") && row("s10").includes("раньше отклонил вход"), [row("s4"), row("s5"), row("s9"), row("s10")].join(" | "));
    const tried = fake.argsOf("visit_server").slice(50).map(({ serverId }) => serverId);
    check("sweep: nobody is visited behind a jump host that failed, nor after a rejected login", !tried.includes("s8") && !tried.includes("s10") && row("s8").includes("промежуточный сервер «web-07»"), `${row("s8")} | ${tried.length}`);
    const frame = page.window.frameElement;
    const size = { width: frame.style.width, height: frame.style.height };
    Object.assign(frame.style, { width: "640px", height: "480px" });
    await pause(150);
    const box = page.rect(at("done"));
    check("sweep: the result fits the smallest window", box.left >= 0 && box.right <= 640 && page.window.document.documentElement.scrollWidth <= 640, `${box.left}..${box.right}`);
    Object.assign(frame.style, size);
    await page.click('[data-server="s4"] [data-server-action="inventory"]');
    check("sweep: the inventory says that the last visit failed", flat('[data-inventory="missed"]').includes("не обновил"), flat('[data-inventory="missed"]'));
    await page.click('[data-inventory="close"]');
    await page.click('[data-sweep-row="s4"] .name');
    await until(() => fake.argsOf("connect_server").some(({ serverId }) => serverId === "s4"), "the server to open");
    check("sweep: a server opens from the result", page.count("[data-tab]") === 2);
    await page.click('[data-shell="server-list"]');
    await page.click('[data-server="s4"] [data-server-action="inventory"]');
    check("sweep: a connection forgets the failed visit", page.count('[data-inventory="missed"]') === 0);
    await page.click('[data-inventory="close"]');
    await page.click(at("dismiss"));
    check("sweep: the result goes away when asked", page.count(at("done")) === 0);

    // Остановка: идущие прекращены, новые не начаты, прочитанное осталось.
    fake.visitAnswers = {};
    fake.rejectedVisits = {};
    fake.visitMs = 60;
    const earlier = visits();
    await page.click(at("start"));
    await until(() => visits() > earlier + 8, "some visits");
    await page.click(at("stop"));
    await done();
    const stoppedAt = visits();
    await pause(300);
    check("sweep: stopping starts no new visits and keeps what was read", visits() === stoppedAt && stoppedAt < earlier + 50 && flat(at("summary")).startsWith("Обход остановлен.") && row("s50").includes("обход остановлен"), flat(at("summary")));

    // Агент: сначала сказано, сколько серверов он откроет.
    for (const id of ["s11", "s12", "s13"]) fake.servers.find((server) => server.id === id).authMethod = "agent";
    fake.visitMs = 10;
    await page.click(at("start"));
    await until(() => page.count('[data-shell="confirm"]') === 1, "the question about the agent");
    check("sweep: the number of servers behind the agent is told first", flat('[data-shell="confirm"]').includes("Через агент входят 3 сервера") && visits() === stoppedAt, flat('[data-shell="confirm"]'));
    await page.click('[data-shell="confirm-no"]');
    await pause(100);
    check("sweep: a refusal of the agent starts nothing", visits() === stoppedAt);
    fake.visitAnswers.s11 = failure("s11", "agentRefused");
    await page.click(at("start"));
    await page.click('[data-shell="confirm-yes"]');
    await done();
    const asked = fake.argsOf("visit_server").slice(stoppedAt).map(({ serverId }) => serverId);
    check("sweep: after a refused signature the agent is left alone", asked.includes("s11") && !asked.includes("s12") && !asked.includes("s13") && row("s12").includes("SSH-агент отказал") && asked.length === 48, `${asked.length} | ${row("s12")}`);
    await page.click('[data-shell="settings"]');
    await page.click('dialog[open] input[name="language"][value="en"]');
    check("sweep: the result is told in English too", flat(at("summary")) === "Fully updated: 47 of 50. Not updated: 3 servers." && row("s12").includes("the SSH agent refused"), `${flat(at("summary"))} | ${row("s12")}`);
    page.close();
  }

  /** Закрытие приложения: о чём спрашивают пользователя и чем не задерживают систему. */
  async function quitScenarios() {
    /** Просит закрыть приложение и отвечает, что из этого вышло. */
    const quitter = (page) => {
      const destroyed = () => page.fake.calls.filter((call) => call.command === "plugin:window|destroy").length;
      return async (bySystem = false) => {
        const before = destroyed();
        page.fake.quitBySystem = bySystem;
        page.fake.emit("tauri://close-requested", null);
        await until(() => destroyed() > before || page.count('[data-shell="confirm"]') > 0, "the app to close or to ask");
        return destroyed() > before ? "closed" : page.text('[data-shell="confirm"]').replace(/\s+/g, " ").trim();
      };
    };
    const no = '[data-shell="confirm-no"]';

    const page = await openFrame("sweep", '[data-sweep="start"]');
    const quit = quitter(page);
    check("quit: with nothing open the app closes at once", await quit() === "closed");
    page.fake.next.connect_server = () => { throw { kind: "connectionFailed", step: "refused", serverId: "s1", server: "Test", host: "localhost", port: 2221, detail: "", target: null, message: "refused", login: null }; };
    await page.click('[data-server-open="s1"]');
    await until(() => page.count(".status-dot.connected") === 0 && page.fake.busy() === 0, "the connection to fail");
    check("quit: a failed connection is nothing to ask about", await quit() === "closed");

    await page.click('[data-shell="server-list"]');
    page.fake.visitMs = 1500;
    await page.click('[data-sweep="start"]');
    await until(() => page.count('[data-sweep="running"]') === 1, "the sweep");
    const sweeping = await quit();
    check("quit: a running update of the inventory is named", sweeping.includes("Обновляется опись"), sweeping);
    await page.click(no);
    check("quit: it does not hold the system", await quit(true) === "closed");
    await page.click('[data-sweep="stop"]');
    await until(() => page.count('[data-sweep="summary"]') === 1, "the sweep to stop");

    for (let number = 1; number <= 12; number += 1) {
      await page.click('[data-shell="server-list"]');
      await page.click(`[data-server-open="s${number}"]`);
      await until(() => page.count(`${tab(`s${number}`)} .status-dot.connected`) === 1, `server ${number} to connect`);
    }
    const frame = page.window.frameElement;
    const size = { width: frame.style.width, height: frame.style.height };
    Object.assign(frame.style, { width: "640px", height: "480px" });
    const connected = await quit();
    const box = page.rect('[data-shell="confirm"]');
    check("quit: five connected servers are named and the rest are counted", connected.includes("Test, Other, web-03, web-04, web-05 и ещё к 7"), connected);
    check("quit: the question fits the smallest window", box.top >= 0 && box.bottom <= 480 && box.left >= 0 && box.right <= 640, `${box.top}..${box.bottom}`);
    Object.assign(frame.style, size);
    await page.click(no);
    check("quit: a refusal keeps the connections", page.fake.argsOf("disconnect_server").length === 0 && page.count("[data-tab] .status-dot.connected") === 12);
    check("quit: connections do not hold the system", await quit(true) === "closed");
    // Вопрос забыли без ответа, а потом выключают компьютер.
    const closed = () => page.fake.calls.filter((call) => call.command === "plugin:window|destroy").length;
    const released = () => page.fake.argsOf("refuse_quit").length;
    const held = released();
    await quit();
    const forgotten = closed();
    check("quit: macOS does not wait for a question of the user, or it would not pass the next request on", released() === held + 1, String(released() - held));
    page.fake.emit("tauri://close-requested", null);
    page.fake.quitBySystem = false;
    await pause(300);
    check("quit: a second request of the user leaves the question alone", page.count('[data-shell="confirm"]') === 1 && closed() === forgotten);
    page.fake.quitBySystem = true;
    page.fake.emit("tauri://close-requested", null);
    const answered = released();
    await until(() => closed() > forgotten, "the forgotten question to give way");
    check("quit: a forgotten question about connections gives way to the system", page.count('[data-shell="confirm"]') === 0 && released() === answered);
    page.close();

    // Туннель важнее подключения: через него может работать другая программа.
    const second = await openFrame("tunnels", '[data-shell="connect"]');
    const quitSecond = quitter(second);
    await second.click('[data-shell="connect"]');
    await second.click('[data-tunnels-row="Database"]');
    await second.click('[data-tunnels="start"]');
    await until(() => Object.values(second.fake.tunnelStates).some(({ state }) => state.status === "running"), "the tunnel to run");
    await pause(100);
    const tunnel = await quitSecond(true);
    check("quit: a tunnel is named with its server even when the system ends the app", tunnel.includes("Database (Test)") && tunnel.includes("will stop"), tunnel);
    second.fake.emit("tauri://close-requested", null);
    await pause(300);
    check("quit: a question about a tunnel does not give way", second.count('[data-shell="confirm"]') === 1 && !second.fake.calls.some((call) => call.command === "plugin:window|destroy"));
    check("quit: the system waits for the answer about a tunnel", second.fake.argsOf("refuse_quit").length === 0);
    await second.click(no);
    await second.click('[data-tunnels="add"]');
    await second.fill('[data-tunnels-field="name"]', "typed");
    const both = await quitSecond();
    check("quit: typed text, a tunnel and the connection make one question", both.includes("not saved") && both.includes("Database") && both.includes("Test") && both.includes("Close and lose the text") && second.count('[data-shell="confirm"]') === 1, both);
    await second.click('[data-shell="confirm-yes"]');
    await until(() => second.fake.calls.some((call) => call.command === "plugin:window|destroy"), "the app to close");
    check("quit: the consent closes the app without a second question", second.count('[data-shell="confirm"]') === 0);
    second.close();
  }

  /** Подключение: сбой, повтор и то, что закрывает подключение без просьбы пользователя. */
  async function connectionScenarios() {
    const failure = (message) => () => { throw { kind: "message", message }; };
    const page = await openFrame("restored", '[data-shell="connect"]');
    const quiet = async (frame) => { await until(() => frame.fake.busy() === 0, "the frame to finish"); await pause(150); };

    // Причина названа по коду на языке интерфейса, сообщение сервера — как есть.
    const reason = () => page.text('[data-shell="connect-failure"] strong');
    const hostile = 'HOST_KEY_UNKNOWN:{"host":"evil"} <b>Permission denied</b>';
    page.fake.next.connect_server = () => { throw page.fake.connectionFailure("authentication", "s2", hostile); };
    await page.click('[data-shell="connect"]');
    await until(() => reason() !== "", "the reason of the failed connection");
    check("connection: a rejected login is named in Russian", reason() === "Сервер «Other» отклонил вход", reason());
    check("connection: the message of the server is shown as it is and asks nothing", page.text('[data-shell="connect-failure"] [data-shell="failure-detail"]') === hostile && page.count('[data-shell="connect-failure"] b') === 0 && page.count("dialog[open]") === 0, page.text('[data-shell="connect-failure"] [data-shell="failure-detail"]'));
    check("connection: a rejected login is tried once", page.fake.argsOf("connect_server").length === 1 && page.count(`${tab("s2")} .status-dot.connected`) === 0, String(page.fake.argsOf("connect_server").length));
    await page.click(tab("s1"));
    check("connection: the failure of one server is not shown on another", page.count('[data-shell="connect-failure"]') === 0, page.text(".screen"));
    await page.click(tab("s2"));
    check("connection: the reason stays with its server and nothing connects on its own", reason() === "Сервер «Other» отклонил вход" && page.fake.argsOf("connect_server").length === 1, `${reason()} | ${page.fake.argsOf("connect_server").length} attempts`);
    await page.click('[data-shell="settings"]');
    await page.click('dialog[open] input[name="language"][value="en"]');
    check("connection: the reason follows the language, the message of the server does not", reason() === "“Other” rejected the login" && page.text('[data-shell="connect-failure"] [data-shell="failure-detail"]') === hostile, reason());
    await page.click('dialog[open] input[name="language"][value="ru"]');
    await page.click('[data-shell="close-settings"]');
    // Сервер не отвечает: названы адрес и порт. Сбой на промежуточном сервере называет его.
    page.fake.next.connect_server = () => { throw page.fake.connectionFailure("timeout", "s2", "connection timed out"); };
    await page.click('[data-shell="connect"]');
    await until(() => reason().includes("не отвечает"), "the server that does not answer");
    check("connection: a silent server is named with its address and port", reason() === "Сервер «Other» не отвечает по адресу localhost:2222", reason());
    // Сервер закрывает соединения сразу после отклонённого входа: сказано о паузе и о том, что делать.
    page.fake.next.connect_server = () => { throw page.fake.connectionFailure("penalized", "s2", "Connection reset by peer"); };
    await page.click('[data-shell="connect"]');
    await until(() => reason().includes("сразу закрывает"), "the server that refuses this computer for a time");
    check("connection: a server that refuses this computer for a time says so and what to do", reason().includes("Сервер «Other» сразу закрывает соединения") && reason().includes("подождите несколько минут") && page.text('[data-shell="connect-failure"] [data-shell="failure-detail"]') === "Connection reset by peer", reason());
    page.fake.next.connect_server = () => { throw page.fake.connectionFailure("authentication", "s1", "denied", "Other"); };
    await page.click('[data-shell="connect"]');
    await until(() => reason().includes("Test"), "the failure on the bastion");
    check("connection: a failure on a bastion names the bastion", reason() === "Сервер «Test» отклонил вход" && page.text('[data-shell="connect-failure"]').includes("К серверу «Other» приложение подключается через «Test»"), page.text('[data-shell="connect-failure"]'));

    await page.click('[data-shell="connect"]');
    await until(() => page.count(`${tab("s2")} .status-dot.connected`) === 1, "the second server to connect");

    // «Сохранить и подключиться» с другим портом: прежнее подключение закрыто, новое открывается.
    const connects = page.fake.argsOf("connect_server").length;
    await page.click('[data-shell="server-list"]');
    await page.click('[data-server="s2"] [data-server-action="edit"]');
    await page.fill('[data-server-field="port"]', "2229");
    await page.click('[data-server-form="save-connect"]');
    await pause(300);
    await quiet(page);
    check("connection: 'Save and connect' connects to a server that was connected", page.count(`${tab("s2")}.active .status-dot.connected`) === 1 && page.count('[data-shell="connect"]') === 0 && page.fake.argsOf("connect_server").length === connects + 1, `${page.fake.argsOf("connect_server").length - connects} new connections, ${page.count('[data-shell="connect"]')} connect cards`);
    page.close();

    // Терминал — первое, что открыли после запуска, и сервер отклонил вход. Вход
    // один: терминал не пробует войти вторым соединением.
    const shell = await openFrame("terminal", '[data-shell="connect"]');
    const shells = () => shell.fake.argsOf("start_terminal").length;
    shell.fake.next.connect_server = () => { throw shell.fake.connectionFailure("authentication", "s1", "denied"); };
    await shell.click('[data-section="terminal"]');
    await pause(300);
    await quiet(shell);
    check("connection: a terminal that could not connect says why and offers to connect again", shell.text('[data-shell="connect-failure"] strong').includes("Test") && shell.count('[data-shell="connect"]') === 1 && shell.count("[data-dock-tab]") === 0, `${shell.text('[data-shell="connect-failure"]')} | ${shell.count("[data-dock-tab]")} tabs`);
    check("connection: a rejected login is not repeated by the terminal", shell.fake.argsOf("connect_server").length === 1 && shells() === 0, `${shell.fake.argsOf("connect_server").length} logins, ${shells()} terminals`);
    await shell.click('[data-section="terminal"]');
    await until(() => shells() === 1, "the terminal");
    await quiet(shell);
    check("connection: the next attempt opens the terminal over the overview", shell.count(".xterm") === 1 && shell.count("[data-dock-tab]") === 1 && shell.count('[data-shell="connect-failure"]') === 0 && shell.count('[data-section="overview"][aria-selected=true]') === 1, `${shell.count("[data-dock-tab]")} tabs`);
    check("connection: a server opened on the terminal is shown as connected", shell.count(`${tab("s1")} .status-dot.connected`) === 1);
    // Терминал не открылся у подключённого сервера: это уже не сбой подключения.
    shell.fake.next.start_terminal = () => { throw { kind: "terminalFailed", reason: "refused", detail: "PTY allocation failed" }; };
    await shell.click('[data-shell="dock-new"]');
    await pause(300);
    const refusal = shell.texts('[data-terminal="end"]').join(" ");
    check("connection: a terminal that failed on a connected server keeps the server connected", shell.count(`${tab("s1")} .status-dot.connected`) === 1 && shell.count('[data-shell="connect"]') === 0 && refusal.includes("refused a terminal") && refusal.includes("PTY allocation failed"), refusal);
    shell.close();

    // Первым открыт не обзор: дерево разделов узнаёт, чего на сервере нет, от подключения.
    const bare = await openFrame("bareFiles", '[data-shell="connect"]');
    await bare.click('[data-shell="connect"]');
    await until(() => bare.count(`${tab("s1")} .status-dot.connected`) === 1, "the bare server to connect");
    await quiet(bare);
    check("connection: the tree knows what the server lacks though the overview was never opened", bare.count('[data-section="services"][aria-disabled=true]') === 1 && bare.text('[data-section="services"]').includes("systemd") && bare.fake.argsOf("get_overview").length === 0, `${bare.text('[data-section="services"]')} | ${bare.fake.argsOf("get_overview").length} overviews`);
    bare.close();

    // События бэкенда не подключились: без них терминалы и журналы молчат.
    const silent = await openFrame("noEvents", ".boot");
    await pause(300);
    check("start: a failed subscription to backend events is reported", silent.text(".boot").includes("event.listen not allowed"), silent.text(".boot"));
    // Повтор загружает окно заново, поэтому дальше читается новый документ кадра.
    await silent.click(".boot button");
    await until(() => silent.window.document.querySelector('[data-server-open="s1"]'), "the server list after the retry");
    check("start: trying again loads the server list, and nothing is listened to twice", silent.window.__fake.listeners["terminal-output"]?.size === 1 && silent.window.__fake.listeners["log-stream-output"]?.size === 1);
    silent.close();
  }

  /** Экран «Обзор»: что показано, графики из измерений, сбои, обновление по расписанию. */
  async function overviewScenarios() {
    const page = await openFrame("overview", '[data-shell="connect"]');
    const { fake: server } = page;
    const value = (card) => page.text(`[data-overview="${card}"] [data-overview="value"]`).trim();
    const reads = (id = "s1") => server.argsOf("get_overview").filter((args) => args.serverId === id).length;
    /** Нажимает «Обновить» и ждёт ответа сервера. */
    const refresh = async (id = "s1") => {
      const before = reads(id);
      await page.click('[data-overview="refresh"]');
      await until(() => reads(id) > before && server.busy() === 0, "the overview to be read again");
      await pause(60);
    };
    const failure = (message) => () => { throw { kind: "message", message }; };

    // Первое чтение не удалось: причина, кнопка повтора, остальные разделы на месте.
    server.next.get_overview = failure("Remote command timed out after 35 seconds without output");
    await page.click('[data-shell="connect"]');
    await until(() => page.count('[data-overview="failed"]') === 1, "the failed first reading");
    check("overview: a failed first reading says why and offers to try again", page.text('[data-overview="failed"]').includes("Could not read the server") && page.text('[data-overview="failed"] [data-shell="failure-detail"]').includes("timed out after 35 seconds") && page.count('[data-overview="retry"]') === 1, page.text('[data-overview="failed"]'));
    check("overview: the other sections stay open after a failed reading", page.count(`${tab("s1")} .status-dot.connected`) === 1 && page.count('[data-section="files"][aria-disabled=true]') === 0);
    await page.click('[data-overview="retry"]');
    await until(() => page.count('[data-overview="cpu"]') === 1, "the overview");

    // Все сведения показаны, у величин есть единицы.
    check("overview: the machine is described as the server reported it", page.text('[data-overview="hostname"]') === "host-s1" && page.text('[data-overview="os"]') === "Debian GNU/Linux 12 (bookworm)" && page.text('[data-overview="kernel"]') === "6.1.0-18-amd64" && page.text('[data-overview="architecture"]') === "x86_64" && page.text('[data-overview="cpuModel"]') === "AMD EPYC 7B13", page.texts('[data-overview="machine"] dd').join(" | "));
    check("overview: every value has its unit", value("cpu") === "12%" && value("memory") === "38%" && value("disk") === "45%" && value("load-card") === "2.00" && page.text('[data-overview="memory"]').includes("3\u00a0GB of 8\u00a0GB used") && page.text('[data-overview="uptime"]') === "1 day 23 hours", `${value("cpu")} ${value("memory")} ${value("disk")} ${value("load-card")} ${page.text('[data-overview="uptime"]')}`);
    check("overview: the system disk is the one mounted at the root, whatever comes first", page.text('[data-overview="disk"]').includes("18\u00a0GB of 40\u00a0GB") && page.texts("[data-overview-disk] .mount").join(" ") === "/ /data /boot", page.texts("[data-overview-disk] .mount").join(" "));
    check("overview: a file system that is nearly full is marked in words", page.count('[data-overview-disk="/data"] [data-overview="disk-warning"]') === 1 && page.count('[data-overview="disk-warning"]') === 1, String(page.count('[data-overview="disk-warning"]')));
    check("overview: the load is measured against the cores", page.attr('[data-overview-load="1"] [role="meter"]', "aria-valuenow") === "50" && page.attr('[data-overview-load="15"] [role="meter"]', "aria-valuenow") === "13", page.attr('[data-overview-load="1"] [role="meter"]', "aria-valuenow"));
    check("overview: what the server has is listed", page.text('[data-overview-fact="packages"]').includes("apt-get") && page.text('[data-overview-fact="containers"]').includes("Docker") && page.count("[data-overview-fact].absent") === 0, page.texts("[data-overview-fact]").join(" | "));
    check("overview: the interfaces are listed with their addresses", page.texts('[data-overview="network"] .name').join(" ") === "lo eth0" && page.texts('[data-overview="network"] code').join(" ") === "127.0.0.1/8 10.0.0.2/24 fe80::1/64", page.texts('[data-overview="network"] li').join(" | "));
    check("overview: the time of the last reading is shown", /^Updated at \d/.test(page.text('[data-overview="updated"]')), page.text('[data-overview="updated"]'));

    // Одно значение — число без графика; график появляется из следующих чтений.
    check("overview: one reading shows a number without a chart", page.count('[data-overview="cpu"] svg') === 0 && page.count(".overview svg.spark-line") === 0);
    await refresh();
    check("overview: the processor load comes from the counters of two readings", value("cpu") === "20%", value("cpu"));
    check("overview: two readings make a chart", page.count('[data-overview="cpu"] svg.spark-line') === 1 && page.count('[data-overview="memory"] svg.spark-line') === 1 && page.count('[data-overview="load-card"] svg.spark-line') === 1);
    check("overview: reading by request is an ordinary operation, the rest stays quiet", server.argsOf("get_overview").length === reads() && page.text(".operation-bar").includes("No operations"), page.text(".operation-bar"));

    // Обновление по расписанию не занимает строку операций, пока оно короткое.
    server.hold("get_overview");
    const scheduled = reads();
    await until(() => reads() > scheduled, "the scheduled reading", 9000);
    await pause(700);
    check("overview: a scheduled reading does not take the operation bar", page.text(".operation-bar").includes("No operations") && page.count('[data-shell="cancel-operation"]') === 0, page.text(".operation-bar"));
    await until(() => page.count('[data-shell="cancel-operation"]') === 1, "the slow reading to show up", 6000);
    check("overview: a reading that drags on is shown and can be cancelled", page.text(".operation-bar").includes("Reading the overview"), page.text(".operation-bar"));
    const slow = reads();
    await pause(1200);
    check("overview: the next reading does not start before the previous one ends", reads() === slow, `${reads() - slow} more readings`);
    server.release("get_overview");
    await until(() => server.busy() === 0, "the slow reading to end");
    await pause(80);
    check("overview: the bar is quiet again after the reading", page.text(".operation-bar").includes("No operations"), page.text(".operation-bar"));

    // Сервер, который чего-то не сообщил: «нет данных», а не ноль.
    server.overviewOf.s1 = { cpu: { percent: 12, cores: null, model: null }, memory: null, swap: { usedBytes: 0, totalBytes: 0, percent: 0 }, loadAverages: null, uptimeSeconds: null };
    await refresh();
    check("overview: a model the server did not name is no data, the load is still shown", page.text('[data-overview="cpuModel"]') === "no data" && value("cpu") === "20%" && page.text('[data-overview="cpu"]').includes("Number of cores: no data"), page.text('[data-overview="cpu"]'));
    check("overview: memory that could not be read is no data, not zero", value("memory") === "no data" && !page.text('[data-overview="memory"]').includes("0\u00a0B of"), page.text('[data-overview="memory"]'));
    check("overview: a server without swap says so", page.text('[data-overview="swap"]').trim() === "No swap", page.text('[data-overview="swap"]'));
    check("overview: an unknown load has no scale and no number", value("load-card") === "no data" && page.count('[data-overview="load"] [role="meter"]') === 0 && page.text('[data-overview="uptime"]') === "no data", page.text('[data-overview="load"]'));
    server.overviewOf.s1 = { disks: [server.overview.disks[1], { ...server.overview.disks[0], mount: "/mnt/dead", space: null, silent: true }] };
    await refresh();
    check("overview: a silent file system is told in words beside the healthy one", page.text('[data-overview-disk="/mnt/dead"] [data-overview="disk-silent"]') === "Does not respond" && page.count('[data-overview-disk="/"]') === 1, page.text('[data-overview="disks"]'));
    server.overviewOf.s1 = { swap: null };
    await refresh();
    check("overview: swap that was not reported is told from no swap", page.text('[data-overview="swap"]').trim() === "Swap: no data", page.text('[data-overview="swap"]'));
    delete server.overviewOf.s1;
    await refresh();

    // Сбой очередного чтения: прежние сведения на месте, причина названа, на графике разрыв.
    const shownAt = page.text('[data-overview="updated"]');
    /** Сколько отдельных отрезков в линии графика памяти. */
    const pieces = () => (page.attr('[data-overview="memory"] svg path', "d")?.match(/M/g) ?? []).length;
    const piecesBefore = pieces();
    server.next.get_overview = failure("Remote command timed out");
    await refresh();
    check("overview: a failed reading keeps what was shown and says it is out of date", page.count('[data-overview="stale"]') === 1 && page.text('[data-overview="stale"]').includes("out of date") && page.text('[data-overview="stale"] [data-shell="failure-detail"]') === "Remote command timed out" && value("memory") === "38%" && page.text('[data-overview="updated"]') === shownAt, page.text('[data-overview="stale"]'));
    await refresh();
    check("overview: the next good reading removes the notice", page.count('[data-overview="stale"]') === 0 && page.text('[data-overview="updated"]') !== "");
    check("overview: the chart has a break where the reading failed", pieces() === piecesBefore + 1, `${piecesBefore} pieces before, now ${page.attr('[data-overview="memory"] svg path', "d")}`);

    // Вопрос о ключе хоста над обзором: навигация закрыта, после ответа обзор на месте.
    server.next.get_overview = () => { throw { kind: "hostKeyUnknown", host: "localhost", port: 2221, keyType: "Ed25519", fingerprint: "SHA256:OVER" }; };
    await page.click('[data-overview="refresh"]');
    await until(() => page.count(refuse) === 1, "the host key question over the overview");
    await page.click('[data-section="files"]');
    await page.click(tab("s2"));
    check("overview: a question over the overview blocks navigation", page.count(`${tab("s1")}.active`) === 1 && page.count('[data-overview="cpu"]') === 1 && page.count("dialog[open]") === 1 && server.argsOf("list_remote_folder").length === 0);
    await page.click(agree);
    await until(() => page.count("dialog[open]") === 0 && server.busy() === 0, "the reading after the answer");
    await pause(100);
    check("overview: after the answer the overview is still there and reports no failure", page.count('[data-overview="cpu"]') === 1 && page.count('[data-overview="stale"]') === 0 && page.count("dialog[open]") === 0 && page.count(`${tab("s1")} .status-dot.connected`) === 1);

    // В другой раздел и обратно: подключение и история на месте, а пока обзора нет на экране, он не читается.
    const connects = server.argsOf("connect_server").length;
    await page.click('[data-overview="open-ports"]');
    await until(() => page.count('[data-section="sockets"][aria-selected=true]') === 1 && server.argsOf("read_sockets").length === 1, "the ports section");
    check("overview: the link to the ports opens the section through the shell", page.count(".overview") === 0);
    const away = reads();
    await pause(5600);
    check("overview: nothing is read while the overview is not on the screen", reads() === away, `${reads() - away} readings`);
    await page.click('[data-section="overview"]');
    await until(() => reads() > away && server.busy() === 0, "the overview to be read on return");
    await pause(60);
    check("overview: coming back keeps the connection and the history", server.argsOf("connect_server").length === connects && page.count('[data-overview="cpu"] svg.spark-line') === 1 && page.count(`${tab("s1")} .status-dot.connected`) === 1);
    check("overview: the time away is a break in the chart", (page.attr('[data-overview="cpu"] svg path', "d")?.match(/M/g) ?? []).length >= 2, page.attr('[data-overview="cpu"] svg path', "d"));

    // Две вкладки: у каждой свой сервер, опоздавший ответ чужой экран не трогает.
    await page.click(tab("s2"));
    await page.click('[data-shell="connect"]');
    await until(() => page.text('[data-overview="hostname"]') === "host-s2", "the overview of the second server");
    check("overview: a new server starts without a chart", page.count(".overview svg.spark-line") === 0 && page.attr(".overview", "data-overview-server") === "s2");
    await page.click(tab("s1"));
    await until(() => page.text('[data-overview="hostname"]') === "host-s1", "the first overview again");
    check("overview: each tab shows its own server and history", page.count('[data-overview="cpu"] svg.spark-line') === 1);
    server.hold("get_overview");
    const late = reads();
    await page.click('[data-overview="refresh"]');
    await until(() => reads() > late, "the reading to start");
    server.overviewOf.s1 = { os: "LATE ANSWER" };
    const before = reads("s2");
    await page.click(tab("s2"));
    server.release("get_overview");
    await until(() => server.busy() === 0 && reads("s2") > before, "the late answer");
    await pause(80);
    check("overview: an answer that came late stays with its server", !page.text(".overview").includes("LATE ANSWER") && page.text('[data-overview="hostname"]') === "host-s2", page.text(".screen-header"));
    delete server.overviewOf.s1;

    // Язык меняется на открытом экране, история остаётся.
    await page.click(tab("s1"));
    await until(() => page.text('[data-overview="hostname"]') === "host-s1", "the first overview");
    await page.click('[data-shell="settings"]');
    await page.click('dialog[open] input[name="language"][value="ru"]');
    await page.click('[data-shell="close-settings"]');
    check("overview: the language changes on the open screen and keeps the history", page.text(".screen-header h1") === "Обзор" && page.text('[data-overview="memory"]').includes("ГБ") && page.text('[data-overview="uptime"]') === "1 день 23 часа" && page.count('[data-overview="cpu"] svg.spark-line') === 1, page.text('[data-overview="memory"]'));

    // Уход с обзора бросает идущее чтение: на том же соединении ждёт следующий раздел.
    server.hold("get_overview");
    const held = reads();
    await page.click('[data-overview="refresh"]');
    await until(() => reads() > held, "the reading to start");
    const cancels = server.argsOf("cancel_operation").length;
    const reading = server.argsOf("get_overview").at(-1).operationId;
    await page.click('[data-section="files"]');
    await until(() => page.count(".overview") === 0, "the files section");
    check("overview: leaving stops the reading that is still going", server.argsOf("cancel_operation").slice(cancels).some((args) => args.operationId === reading), JSON.stringify(server.argsOf("cancel_operation").slice(cancels)));
    server.release("get_overview");
    await page.click('[data-section="overview"]');
    await until(() => page.count(".overview") === 1 && server.busy() === 0, "the overview again");
    await pause(60);

    // Соединение оборвалось, и без пользователя к серверу уже не подключиться:
    // сеанс закрыт, вопрос и отклонённый вход сами не повторяются.
    for (const [what, error, reason] of [
      ["a changed key that was not trusted", { kind: "hostKeyMismatch", host: "localhost", port: 2221, keyType: "Ed25519", oldFingerprints: ["SHA256:OLD"], newFingerprint: "SHA256:EVIL" }, ""],
      ["a rejected login", server.connectionFailure("authentication", "s1", "denied"), "Сервер «Test» отклонил вход"],
    ]) {
      server.next.get_overview = () => { throw error; };
      await page.click('[data-overview="refresh"]');
      if (!reason) {
        await until(() => page.count(refuse) === 1, "the question about the changed key");
        await page.click(refuse);
      }
      await until(() => page.count('[data-shell="connect"]') === 1, `the connect card after ${what}`);
      const [asked, logins] = [reads(), server.argsOf("connect_server").length];
      await pause(5600);
      check(`overview: ${what} is not tried again until the user asks`, reads() === asked && server.argsOf("connect_server").length === logins && page.count(refuse) === 0 && page.count(`${tab("s1")} .status-dot.connected`) === 0, `${reads() - asked} readings`);
      if (reason) check("overview: the connect card says why the session ended", page.text('[data-shell="connect-failure"] strong') === reason, page.text('[data-shell="connect-failure"]'));
      await page.click('[data-shell="connect"]');
      await until(() => page.count('[data-overview="cpu"]') === 1 && server.busy() === 0, "the overview after connecting again");
    }

    // Отключение стирает сведения: новый сеанс начинает с пустой истории.
    await page.click(".server-button");
    await page.click('[data-menu-item="disconnect"]');
    await until(() => page.count('[data-shell="connect"]') === 1, "the connect card after disconnecting");
    await page.click('[data-shell="connect"]');
    await until(() => page.count('[data-overview="cpu"]') === 1, "the overview after connecting again");
    check("overview: a new session starts with an empty history", page.count(".overview svg.spark-line") === 0 && value("cpu") === "12\u00a0%", `${page.count(".overview svg.spark-line")} charts, ${value("cpu")}`);
    page.close();
  }

  /** Показывает итог в углу страницы. */
  function showPanel() {
    const panel = document.createElement("pre");
    panel.id = "ui-scenarios";
    panel.style.cssText = "position:fixed;right:8px;bottom:8px;z-index:99999;max-height:60vh;max-width:46vw;overflow:auto;margin:0;padding:10px 12px;font:12px/1.45 ui-monospace,monospace;background:#0B1F1A;color:#d7f5e6;border:1px solid #1FB57A;border-radius:6px;white-space:pre-wrap";
    const failures = results.filter((line) => !line.startsWith("ok"));
    panel.textContent = [`UI scenarios: ${results.length - failures.length} passed, ${failures.length} failed`, ...failures, ...(report.unmocked.length ? [`unmocked commands: ${report.unmocked.join(", ")}`] : [])].join("\n");
    document.body.append(panel);
  }

  /** Экран «Файлы»: список папки, выбор, окна действий, передачи, две вкладки и язык. */
  async function filesScenarios() {
    const page = await openFrame("files", '[data-shell="connect"]');
    const { fake: server } = page;
    const at = (name) => `[data-files="${name}"]`;
    const row = (name) => `[data-files-entry="${name}"]`;
    const names = () => page.texts('[data-files-entry] [data-files="name"] .text');
    const reads = () => server.argsOf("list_remote_folder");
    const settled = () => (page.count(at("table")) || page.count(at("empty")) || page.count(at("problem"))) && server.busy() === 0;
    const here = () => page.attr('[data-files-part][aria-current="location"]', "data-files-part");
    /** Ждёт, пока экран покажет папку с этим путём. */
    const shown = async (path) => { await until(() => here() === path && settled(), `the folder ${path}`); await pause(40); };
    const enter = async (name, path) => { await page.click(`${row(name)} ${at("name")}`); await shown(path); };
    const pick = (name) => page.click(`${row(name)} input[type="checkbox"]`);
    const clear = async () => { if (page.count('[data-files-action="clear"]')) await page.click('[data-files-action="clear"]'); };
    const actions = () => ["edit", "download", "rename", "access", "delete"].filter((action) => page.count(`[data-files-action="${action}"]`));
    const question = () => page.texts('[data-shell="confirm"] p').join(" ");
    const noticeText = () => page.texts(`${at("notice")} p`).join(" ");
    /** Ждёт, пока сервер ответит на всё, о чём его спросили. */
    const calm = async () => { await until(() => server.busy() === 0, "the server to answer"); await pause(60); };

    await page.click('[data-shell="connect"]');
    await shown("/");
    await enter("srv", "/srv");

    // Порядок, счёт и скрытые записи приходят от сервера и относятся ко всей папке.
    check("files: folders come first, then files by name, hidden entries are left out", names().join(" ") === "alpha Beta empty locked veiled big.bin current dead notes.txt zeta.log", names().join(" "));
    check("files: the foot counts the entries and the hidden ones", page.text(at("foot")).includes("10 entries") && page.text(at("hidden-count")) === "Hidden: 2", page.text(at("foot")));
    check("files: what the server did not report is 'no data', an unnamed owner is shown by number", page.text(`${row("big.bin")} ${at("mode")}`) === "no data" && page.text(`${row("big.bin")} ${at("owner")}`) === "1001:1001" && page.text(`${row("big.bin")} td:nth-of-type(3)`) === "no data" && page.text(`${row("notes.txt")} ${at("mode")}`) === "rw-r--r--", page.text(row("big.bin")));
    await page.click(at("hidden"));
    await calm();
    check("files: the hidden entries are shown on request", names().includes(".cache") && names().includes(".profile") && page.count(at("hidden-count")) === 0 && reads().at(-1).request.showHidden === true, names().join(" "));
    await page.click(at("hidden"));
    await calm();

    // Записи, чьих имён система не принимает, посчитаны, а не пропущены молча.
    page.fake.unnamed = 2;
    await page.click(at("hidden"));
    await calm();
    check("files: entries with names that do not fit this system are counted", page.text(at("unnamed")).includes("2 entries are not shown"), page.text(at("unnamed")));
    page.fake.unnamed = 0;
    await page.click(at("hidden"));
    await calm();
    check("files: nothing is said when every name fits", page.count(at("unnamed")) === 0);

    await page.click('[data-files-sort="size"]');
    await calm();
    const bySize = reads().at(-1).request;
    await page.click('[data-files-sort="size"]');
    await calm();
    const bySizeDown = reads().at(-1).request;
    check("files: a column header asks the server for another order, a second click turns it", bySize.sort === "size" && bySize.descending === false && bySizeDown.descending === true && bySizeDown.offset === 0 && names().filter((name) => name.includes(".")).at(0) === "big.bin" && page.attr("th.size", "aria-sort") === "descending", `${JSON.stringify(bySizeDown)} ${names().join(" ")}`);
    await page.click('[data-files-sort="name"]');
    await calm();

    await page.fill(at("search"), "ta");
    await page.key(at("search"), "Enter");
    await calm();
    check("files: the search goes to the server and covers the whole folder", names().join(" ") === "Beta zeta.log" && reads().at(-1).request.filter === "ta" && page.text(at("foot")).includes("2 entries"), `${names().join(" ")} | ${page.text(at("foot"))}`);
    await page.fill(at("search"), "qqq");
    await page.key(at("search"), "Enter");
    await calm();
    check("files: a search that found nothing says so and names the query", page.text(at("empty")).includes("“qqq”") && page.count(at("table")) === 0, page.text(at("empty")));
    await page.fill(at("search"), "");
    await page.key(at("search"), "Enter");
    await calm();

    // Ссылки: куда ведёт, оборвана ли, и что с ними можно сделать.
    check("files: a link shows where it points, a broken one says so", page.text(`${row("current")} ${at("link")}`).includes("→ alpha") && page.text(`${row("dead")} ${at("link")}`).includes("broken link") && !page.text(`${row("current")} ${at("link")}`).includes("broken"), page.text(`${row("dead")} ${at("link")}`));
    await enter("current", "/srv/current");
    check("files: a link to a folder opens as a folder", page.text(at("empty")) === "The folder is empty." && reads().at(-1).request.path === "/srv/current", page.text(at("empty")));
    await page.click(at("up"));
    await shown("/srv");
    await page.click(`${row("dead")} ${at("name")}`);
    check("files: a broken link can be deleted and renamed but not opened", here() === "/srv" && page.text(at("selected")) === "Selected: dead" && actions().join(" ") === "download rename access delete", `${page.text(at("selected"))} ${actions()}`);
    await clear();

    // Выбор и набор действий.
    await pick("notes.txt");
    const forFile = actions().join(" ");
    await pick("notes.txt");
    await pick("big.bin");
    const forLarge = actions().join(" ");
    await pick("alpha");
    check("files: the actions follow the selection", forFile === "edit download rename access delete" && forLarge === "download rename access delete" && actions().join(" ") === "download access delete" && page.text(at("selected")) === "Entries selected: 2", `${forFile} | ${forLarge} | ${actions()} | ${page.text(at("selected"))}`);
    await page.click(at("select-all"));
    check("files: the header box selects every shown entry", page.text(at("selected")) === "Entries selected: 10", page.text(at("selected")));
    await page.click(at("select-all"));
    check("files: and clears the selection", page.count(at("selection")) === 0);

    // Первый щелчок двойного выбирает запись; строки при этом не двигаются, и второй попадает в неё же.
    const top = () => page.rect(row("notes.txt")).top;
    const before = top();
    const footHeight = page.rect(".under").height;
    await pick("notes.txt");
    check("files: selecting an entry moves no row and keeps the height of the strip under the table", top() === before && page.rect(".under").height === footHeight && page.rect(at("selection")).height <= footHeight, `${before}→${top()} ${footHeight}→${page.rect(".under").height}`);
    await pick("notes.txt");

    // Папка, которую не прочитать, пустая и «пустая» из-за скрытых.
    await enter("locked", "/srv/locked");
    check("files: a folder that may not be read says why, as whom it was read, and keeps the server's words apart", page.text(at("problem")).includes("user “root”") && page.text(at("problem-detail")) === "Permission denied" && page.count(at("open-terminal")) === 1 && page.count(at("table")) === 0, page.text(at("problem")));
    server.hold("upload_path");
    server.emit("tauri://drag-drop", { paths: ["/local/blind.bin"] });
    await pause();
    check("files: a drop on a folder that was not read uploads nothing", server.argsOf("upload_path").length === 0 && server.busy() === 0);
    server.release("upload_path");
    await page.click(at("open-terminal"));
    await until(() => page.count('[data-dock-kind="terminal"]') === 1, "the terminal in the panel");
    check("files: the terminal is offered where the rights end, and the files stay", page.count("[data-files-server]") === 1);
    await page.click('[data-section="cron"]');
    server.emit("tauri://drag-drop", { paths: ["/local/elsewhere.bin"] });
    await pause(120);
    check("files: a drop outside the files screen uploads nothing", server.argsOf("upload_path").length === 0);
    await page.click('[data-section="files"]');
    await shown("/srv/locked");
    check("files: the screen comes back to the folder it was left in", page.count(at("problem")) === 1);
    await page.click(at("problem-up"));
    await shown("/srv");
    await enter("empty", "/srv/empty");
    const emptyText = page.text(at("empty"));
    await page.click(at("up"));
    await shown("/srv");
    await enter("veiled", "/srv/veiled");
    check("files: an empty folder and a folder of hidden entries are told apart", emptyText === "The folder is empty." && page.text(at("empty")) === "There are no visible entries.", `${emptyText} | ${page.text(at("empty"))}`);
    await page.click(at("up"));
    await shown("/srv");

    // Создание: занятое и недопустимое имя оставляют окно и набранное.
    await page.click(`${at("create")} > button`);
    await page.click('[data-menu-item="folder"]');
    await page.fill(at("name-input"), "alpha");
    await page.click(at("name-submit"));
    await until(() => page.count(at("name-problem")) === 1 && server.busy() === 0, "the refusal of a taken name");
    check("files: a taken name is refused in the dialog, which keeps what was typed", page.text(at("name-problem")).includes("alpha") && page.value(at("name-input")) === "alpha" && server.argsOf("create_remote_folder").at(-1).path === "/srv/alpha", page.text(at("name-problem")));
    await page.click('[data-shell="operations"]');
    check("files: the list of operations names the refusal in words", page.texts("[data-result]").some((line) => line.includes("already taken") && line.includes("/srv/alpha")) && !page.texts("[data-result]").join(" ").includes("[object"), page.texts("[data-result]").join(" | "));
    await page.click('[data-shell="clear-results"]');
    if (page.count('[data-shell="close-operations"]')) await page.click('[data-shell="close-operations"]');
    const created = server.argsOf("create_remote_folder").length;
    await page.fill(at("name-input"), "a/b");
    await page.click(at("name-submit"));
    await pause(120);
    check("files: a name with a slash never reaches the server", server.argsOf("create_remote_folder").length === created && page.count(at("name-dialog")) === 1 && page.text(at("name-problem")) !== "", page.text(at("name-problem")));
    await page.fill(at("name-input"), "gamma");
    await page.click(at("name-submit"));
    await until(() => page.count(row("gamma")) === 1 && server.busy() === 0, "the new folder");
    check("files: a created folder appears in the list and the dialog closes", page.count(at("name-dialog")) === 0 && names().indexOf("gamma") === names().indexOf("empty") + 1, names().join(" "));
    await pick("notes.txt");
    await page.click('[data-files-action="rename"]');
    const offered = page.value(at("name-input"));
    await page.fill(at("name-input"), "zeta.log");
    await page.click(at("name-submit"));
    await until(() => page.count(at("name-problem")) === 1 && server.busy() === 0, "the refusal to rename over a file");
    check("files: renaming offers the present name and never replaces another entry", offered === "notes.txt" && page.text(at("name-problem")).includes("zeta.log") && "/srv/notes.txt" in server.files && "/srv/zeta.log" in server.entries, `${offered} | ${page.text(at("name-problem"))}`);
    await page.click(at("name-cancel"));

    // Окно прав показывает нынешние значения; права ссылок не меняются, и об этом сказано.
    await page.click('[data-files-action="access"]');
    const single = [page.value(at("access-mode")), page.value(at("access-owner")), page.value(at("access-group")), page.text(at("access-symbols"))];
    await page.click(at("access-cancel"));
    await pick("alpha");
    await page.click('[data-files-action="access"]');
    const mixed = [page.value(at("access-mode")), page.value(at("access-owner")), page.count(at("access-links"))];
    check("files: the permissions dialog starts from what the entries have now", single.slice(0, 3).join(" ") === "644 root root" && single[3].includes("rw-r--r--") && mixed.join("|") === "|root|0", `${single} / ${mixed}`);
    check("files: with every field empty there is nothing to apply", page.attr(at("access-submit"), "disabled") !== null);
    await page.click(at("access-cancel"));
    await pick("alpha");
    await pick("current");
    await page.click('[data-files-action="access"]');
    const warned = page.count(at("access-links"));
    await page.fill(at("access-mode"), "999");
    await page.click(at("access-submit"));
    await pause(120);
    const refusedMode = server.argsOf("change_remote_access").length === 0 && page.count(at("access-dialog")) === 1;
    await page.fill(at("access-mode"), "600");
    await page.click(at("access-submit"));
    await until(() => page.count(at("notice")) === 1 && server.busy() === 0, "the outcome of the change");
    const change = server.argsOf("change_remote_access").at(-1);
    check("files: a mode that is not octal never reaches the server", refusedMode);
    check("files: the permissions of a link are not changed, and the outcome says so", warned === 1 && change.mode === "600" && change.owner === "" && [...change.paths].sort().join(" ") === "/srv/current /srv/notes.txt" && noticeText().includes("/srv/current") && page.text(`${row("notes.txt")} ${at("mode")}`) === "rw-------", `${JSON.stringify(change)} | ${noticeText()}`);
    await page.click(at("dismiss-notice"));
    await clear();

    // Удаление: вопрос называет записи, отказ ничего не трогает, неполный итог не выдаётся за успех.
    await pick("alpha");
    await pick("Beta");
    await pick("dead");
    await page.click('[data-files-action="delete"]');
    await until(() => page.count('[data-shell="confirm"]') === 1, "the delete question");
    check("files: the delete question names the entries and what goes with them", ['"alpha"', '"Beta"', '"dead"', "everything in them", "what it points to stays", "cannot bring back"].every((part) => question().includes(part)), question());
    // Вопрос о замене, пришедший от идущей загрузки, не подменяет открытый вопрос: щелчок по «Удалить» не должен стать согласием на замену.
    server.entries["/srv/late.txt"] = {};
    server.emit("tauri://drag-drop", { paths: ["/local/late.txt"] });
    await pause(250);
    check("files: a question of a background upload waits for the open question instead of replacing it", question().includes('"alpha"') && !question().includes("late.txt") && page.count('[data-shell="confirm"]') === 1, question());
    await page.click('[data-shell="confirm-no"]');
    await until(() => question().includes("/srv/late.txt"), "the replace question in its turn");
    await page.click('[data-shell="confirm-no"]');
    await pause(120);
    delete server.entries["/srv/late.txt"];
    check("files: declining deletes nothing and keeps the selection", server.argsOf("delete_remote_paths").length === 0 && page.text(at("selected")) === "Entries selected: 3");
    server.next.delete_remote_paths = ({ paths }) => { delete server.entries[paths[0]]; return { done: 1, total: 3, skipped: [], stopped: server.fileFailure("permissionDenied", "/srv/Beta", "Permission denied") }; };
    await page.click('[data-files-action="delete"]');
    await page.click('[data-shell="confirm-yes"]');
    await until(() => page.count(at("notice")) === 1 && server.busy() === 0, "the outcome of the deletion");
    check("files: a deletion that stopped says how far it got and where", noticeText().includes("1 of 3") && noticeText().includes("/srv/Beta") && noticeText().includes("may be partly deleted") && page.attr(at("notice"), "role") === "alert" && page.count(row("alpha")) === 0 && page.count(row("Beta")) === 1, noticeText());
    check("files: what was deleted leaves the selection, the rest stays selected", page.text(at("selected")) === "Entries selected: 2", page.text(at("selected")));
    // Имя, которое система приложения не передаст точно: действие не начато, и путь назван.
    server.next.delete_remote_paths = () => ({ done: 0, total: 2, skipped: [], stopped: server.fileFailure("unsupportedName", "/srv/a\\b", "") });
    await page.click('[data-files-action="delete"]');
    await page.click('[data-shell="confirm-yes"]');
    await until(() => noticeText().includes("a\\b") && server.busy() === 0, "the refusal of a name that does not fit");
    check("files: a name that does not fit this system is refused before the action, with its path", noticeText().includes("does not fit the system the app runs on") && noticeText().includes("was not started") && page.attr(at("notice"), "role") === "alert", noticeText());
    await page.click('[data-shell="operations"]');
    check("files: the list of operations does not call a partial deletion a success", page.texts("[data-result]").some((line) => line.includes("1 of 3")), page.texts("[data-result]").join(" | "));
    await page.click('[data-shell="clear-results"]');
    if (page.count('[data-shell="close-operations"]')) await page.click('[data-shell="close-operations"]');
    await page.click(at("dismiss-notice"));
    await clear();

    // Загрузка: один файл — одна передача; три занятых имени — три вопроса по одному.
    const earlier = server.argsOf("upload_path").length;
    server.emit("tauri://drag-drop", { paths: ["/local/one.bin"] });
    await calm();
    const dropped = server.argsOf("upload_path").slice(earlier);
    check("files: one dropped file is one upload into the open folder", dropped.length === 1 && dropped[0].remotePath === "/srv" && dropped[0].localPath === "/local/one.bin" && dropped[0].overwrite === false, JSON.stringify(dropped));
    const five = ["1", "2", "3", "4", "5"].map((name) => `/local/five-${name}.bin`);
    server.hold("upload_path");
    server.emit("tauri://drag-drop", { paths: five });
    await pause(150);
    // Пока сервер не ответил на первую, остальные ждут своей очереди, а не идут все сразу.
    const waiting = server.argsOf("upload_path").length - earlier - 1;
    server.release("upload_path");
    await calm();
    const sent = server.argsOf("upload_path").slice(earlier + 1).map((args) => args.localPath);
    check("files: five dropped files are uploaded one after another, in the order given", sent.join(" ") === five.join(" ") && waiting === 1 && page.count(at("notice")) === 0, `${sent.join(" ")} | ${waiting}`);
    const nextQuestion = async (name) => {
      await until(() => page.count('[data-shell="confirm"]') === 1 && question().includes(`/srv/${name}`), `the question about ${name}`);
      return page.count('[data-shell="confirm"]');
    };
    for (const name of ["a.txt", "b.txt", "c.txt"]) server.entries[`/srv/${name}`] = {};
    server.picked = ["/local/a.txt", "/local/b.txt", "/local/c.txt"];
    await page.click(`${at("upload")} > button`);
    await page.click('[data-menu-item="files"]');
    const first = await nextQuestion("a.txt");
    const firstText = question();
    await page.click('[data-shell="confirm-yes"]');
    const second = await nextQuestion("b.txt");
    await page.click('[data-shell="confirm-no"]');
    const third = await nextQuestion("c.txt");
    await page.click('[data-shell="confirm-yes"]');
    await calm();
    const replaced = server.argsOf("upload_path").filter((args) => args.overwrite).map((args) => args.localPath);
    check("files: three files that already exist are three questions, one at a time", first === 1 && second === 1 && third === 1 && !firstText.includes("b.txt") && page.count('[data-shell="confirm"]') === 0, firstText);
    check("files: only the files the user agreed to are replaced", replaced.join(" ") === "/local/a.txt /local/c.txt", replaced.join(" "));
    server.picked = null;

    // Скачивание: один файл — «сохранить как», несколько записей — одна папка.
    await pick("notes.txt");
    await page.click('[data-files-action="download"]');
    await calm();
    const cancelled = server.argsOf("download_path").length;
    server.saveTarget = "/local/saved.txt";
    await page.click('[data-files-action="download"]');
    await calm();
    const one = server.argsOf("download_path");
    await pick("Beta");
    server.picked = "/local/dl";
    await page.click('[data-files-action="download"]');
    await calm();
    const many = server.argsOf("download_path").slice(one.length).map((args) => `${args.remotePath}>${args.localPath}`).sort();
    check("files: a closed 'save as' window downloads nothing", cancelled === 0);
    check("files: one file is saved where the user said", one.length === 1 && one[0].remotePath === "/srv/notes.txt" && one[0].localPath === "/local/saved.txt", JSON.stringify(one));
    check("files: several entries go into one local folder, where the backend names them", many.join(" ") === "/srv/Beta>/local/dl /srv/notes.txt>/local/dl" && one[0].intoFolder === false && server.argsOf("download_path").slice(one.length).every(({ intoFolder }) => intoFolder), many.join(" "));
    server.picked = null;

    // Две вкладки: у каждого сервера своя папка, выбор и порядок.
    await page.click(tab("s2"));
    await page.click('[data-shell="connect"]');
    await until(() => page.count('[data-files-server="s2"]') === 1 && here() === "/" && settled(), "the files of the second server");
    check("files: another server starts from its own folder with nothing selected", names().join(" ") === "etc srv" && page.count(at("selection")) === 0 && reads().filter(({ serverId }) => serverId === "s2").every(({ request }) => request.path === "/"), names().join(" "));
    await page.click(tab("s1"));
    await until(() => page.count('[data-files-server="s1"]') === 1 && here() === "/srv" && settled(), "the files of the first server");
    check("files: coming back finds the folder and the selection of this server", page.text(at("selected")) === "Entries selected: 2" && reads().at(-1).serverId === "s1" && reads().at(-1).request.path === "/srv", page.text(at("selected")));

    // Язык меняется на открытом экране.
    await page.click('[data-shell="settings"]');
    await page.click('dialog[open] input[name="language"][value="ru"]');
    await page.click('[data-shell="close-settings"]');
    const selectedText = page.text(at("selected"));
    await clear();
    check("files: the language changes on the open screen", page.text(at("hidden-count")) === "Скрыто: 2" && selectedText.includes("Выбрано") && page.text(at("hidden")).trim() === "Скрытые" && here() === "/srv", `${page.text(at("hidden-count"))} | ${selectedText}`);
    page.close();
  }

  /** Экран «Службы»: список, поиск и отбор, действия с вопросами, сведения, обновление само, две вкладки. */
  async function servicesScenarios() {
    const page = await openFrame("services", '[data-shell="connect"]');
    const { fake: server } = page;
    const at = (name) => `[data-services="${name}"]`;
    const row = (name) => `[data-services-unit="${name}.service"]`;
    const cell = (name, what) => page.text(`${row(name)} ${at(what)}`).trim();
    const names = () => page.texts(`[data-services-unit] ${at("name")} .text`).map((name) => name.replace(".service", "")).join(" ");
    const actions = () => ["start", "stop", "restart", "reload", "enable", "disable"].filter((action) => page.count(`[data-services-action="${action}"]`)).join(" ");
    const press = (action) => page.click(`[data-services-action="${action}"]`);
    const pick = async (name) => { await page.click(row(name)); await until(() => server.busy() === 0, `the details of ${name}`); await pause(40); };
    const question = () => page.texts('[data-shell="confirm"] p').join(" ");
    const noticeText = () => page.texts(`${at("notice")} p`).join(" ");
    const ran = () => server.argsOf("run_service_action");
    const reads = (id = "s1") => server.argsOf("list_services").filter((args) => args.serverId === id).length;
    const calm = async () => { await until(() => server.busy() === 0, "the server to answer"); await pause(60); };
    const fact = (key) => page.text(`[data-services-fact="${key}"] dd`).trim();

    // Первое чтение не удалось: причина и повтор.
    server.next.list_services = () => { throw { kind: "message", message: "Remote command timed out" }; };
    await page.click('[data-shell="connect"]');
    await until(() => page.count(at("failed")) === 1, "the failed first reading");
    check("services: a failed first reading says why and offers to try again", page.text(at("failed")).includes("Remote command timed out") && page.count(at("retry")) === 1 && page.count(at("table")) === 0, page.text(at("failed")));
    await page.click(at("retry"));
    await until(() => page.count(at("table")) === 1, "the list");

    check("services: the failed one comes first and every service is listed", names() === "mailer nginx ssh backup journald hidden tty odd silent", names());
    check("services: the state is named and what systemd called it stands beside", cell("mailer", "state") === "failed" && cell("nginx", "state") === "running" && cell("tty", "state") === "runningexited" && cell("backup", "state") === "stoppeddead", `${cell("mailer", "state")} ${cell("tty", "state")}`);
    const autostart = ["nginx", "backup", "journald", "hidden", "tty", "odd", "silent"].map((name) => cell(name, "autostart")).join("|");
    check("services: the autostart is named exactly, never 'disabled' for what cannot be managed", autostart === "enabled|disabled|not managed|masked|enabled until reboot|brand-new|no data", autostart);
    check("services: the service of the connection is marked", page.count(at("access")) === 1 && page.count(`${row("ssh")} ${at("access")}`) === 1 && page.attr(at("access"), "aria-label").includes("connected to the server"));
    const counts = page.texts("[data-services-filter]").join(" ");
    check("services: the counts cover every service", counts === "All9 Failed1 Running5 Stopped3", counts);

    // Поиск и отбор не спрашивают сервер и охватывают все службы.
    const before = reads();
    await page.fill(at("search"), "DATABASE");
    check("services: the search looks into the description too", names() === "backup" && page.text(at("foot")).includes("1 of 9"), `${names()} | ${page.text(at("foot"))}`);
    await page.fill(at("search"), "zzz");
    check("services: a search that found nothing names the query", page.text(at("empty")).includes("“zzz”") && page.count(at("table")) === 0, page.text(at("empty")));
    await page.fill(at("search"), "");
    await page.click('[data-services-filter="stopped"]');
    const stopped = names();
    await page.click('[data-services-filter="failed"]');
    check("services: the filters show services of one kind", stopped === "backup hidden silent" && names() === "mailer", `${stopped} | ${names()}`);
    server.units.find((unit) => unit.name === "mailer.service").active = "inactive";
    await page.click(at("refresh"));
    await calm();
    check("services: no failed services is good news, not an empty list", page.text(at("empty")).trim() === "No service has failed.", page.text(at("empty")));
    server.units.find((unit) => unit.name === "mailer.service").active = "failed";
    await page.click('[data-services-filter="all"]');
    await page.click(at("refresh"));
    await calm();
    check("services: only the button read the server again", reads() === before + 2, String(reads() - before));

    // Набор действий; выбор не сдвигает строки.
    const top = () => page.rect(row("silent")).top;
    const strip = () => page.rect(".under").height;
    const place = [top(), strip()];
    await pick("nginx");
    check("services: choosing a service moves no row", top() === place[0] && strip() === place[1], `${place} → ${top()} ${strip()}`);
    await pick("tty");
    const bar = page.rect(at("actions"));
    const cross = page.rect(at("clear"));
    check("services: the longest set of actions stays in one line", strip() === place[1] && cross.right <= bar.right && page.rect(at("selected")).width > 60, `${cross.right} ${bar.right} ${page.rect(at("selected")).width}`);
    await pick("nginx");
    const offered = {};
    for (const name of ["nginx", "backup", "mailer", "journald", "hidden", "tty", "odd"]) { await pick(name); offered[name] = actions(); }
    check("services: only the actions that can succeed are offered", offered.nginx === "stop restart reload disable" && offered.backup === "start enable" && offered.mailer === "start disable" && offered.journald === "stop restart reload" && offered.hidden === "" && offered.tty === "stop restart reload enable disable" && offered.odd === "stop restart reload", JSON.stringify(offered));
    server.profiles["nginx.service"] = { canReload: false };
    await pick("nginx");
    check("services: a service that cannot reload is not asked to", actions() === "stop restart disable", actions());

    // Обычная остановка: вопрос с именем, отказ ничего не отправляет.
    await press("stop");
    await until(() => page.count('[data-shell="confirm"]') === 1, "the stop question");
    check("services: the question names the service", question().includes("nginx.service") && page.text('[data-shell="confirm-yes"]').trim() === "Stop", question());
    await page.click('[data-shell="confirm-no"]');
    await pause(80);
    check("services: declining sends nothing", ran().length === 0 && cell("nginx", "state").startsWith("running"));
    server.hold("run_service_action");
    await press("stop");
    await page.click('[data-shell="confirm-yes"]');
    check("services: while the action runs it cannot be sent again", page.attr('[data-services-action="stop"]', "disabled") !== null && ran().length === 1, String(ran().length));
    const during = reads();
    await page.click(at("refresh"));
    await until(() => reads() === during + 1 && server.busy() === 0, "a read during the action");
    check("services: the list is read while the action runs", true);
    server.release("run_service_action");
    await until(() => cell("nginx", "state").startsWith("stopped"), "the stopped service");
    await calm();
    check("services: the row shows the new state and the actions follow it", actions() === "start disable" && ran()[0].accessLossAccepted === false && page.count(at("notice")) === 0, actions());

    // Запуск принят, но служба тут же упала.
    await pick("backup");
    server.next.run_service_action = ({ service }) => { Object.assign(server.units.find((unit) => unit.name === service), { active: "failed", sub: "failed" }); throw server.serviceFailure("failed", service, "Job for backup.service failed. <img src=x onerror=alert(1)>", server.profile(service)); };
    await press("start");
    await until(() => page.count(at("notice")) === 1, "the failure");
    await calm();
    check("services: a service that failed at once is not called started", noticeText().includes("failed: backup.service") && noticeText().includes("The service now: failed.") && cell("backup", "state").startsWith("failed") && page.attr(at("notice"), "role") === "alert", noticeText());
    check("services: the message of systemd is shown as text", noticeText().includes("<img src=x onerror=alert(1)>") && page.count(`${at("notice")} img`) === 0);
    await page.click('[data-shell="operations"]');
    check("services: the list of operations names the reason in words", page.texts("[data-result]").some((line) => line.includes("The action on the service failed: backup.service")) && !page.texts("[data-result]").join(" ").includes("[object"), page.texts("[data-result]").join(" | "));
    await page.click('[data-shell="clear-results"]');
    if (page.count('[data-shell="close-operations"]')) await page.click('[data-shell="close-operations"]');
    await page.click(at("dismiss-notice"));

    // Служба, через которую подключено приложение.
    await pick("ssh");
    const sentBefore = ran().length;
    await press("stop");
    await until(() => page.count('[data-shell="confirm"]') === 1, "the access question");
    check("services: stopping the service of the connection asks about the access", question().includes("ssh.service") && question().includes("nobody can connect") && page.text('[data-shell="confirm"] h2').includes("Lose access") && page.attr('[data-shell="confirm-no"]', "class").includes("primary") && !page.attr('[data-shell="confirm-yes"]', "class").includes("primary"), question());
    await page.click('[data-shell="confirm-no"]');
    await pause(80);
    const declined = ran().length === sentBefore;
    await press("restart");
    await until(() => question().includes("ssh.service"), "the restart question");
    await page.click('[data-shell="confirm-no"]');
    await pause(80);
    check("services: a refusal leaves it running, and its restart is asked about too", declined && ran().length === sentBefore);
    await press("disable");
    await page.click('[data-shell="confirm-yes"]');
    await calm();
    check("services: the consent goes with the request", ran().at(-1).accessLossAccepted === true && ran().at(-1).action === "disable" && cell("ssh", "autostart") === "disabled", JSON.stringify(ran().at(-1)));

    // Сведения.
    await page.dblclick(row("silent"));
    await until(() => page.count("[data-services-fact]") > 0, "the details");
    check("services: a double click opens the details of that service", page.text(`${at("details")} h2`).trim() === "silent.service", page.text(`${at("details")} h2`));
    check("services: what a stopped service has not is 'no data', not zero", ["pid", "memory", "tasks", "autostart"].every((key) => fact(key) === "no data"), ["pid", "memory", "tasks", "autostart"].map(fact).join("|"));
    await pick("odd");
    check("services: the open details follow the chosen service", page.text(`${at("details")} h2`).trim() === "odd.service" && fact("pid") === "4242" && fact("memory").includes("36") && fact("command") === "/usr/sbin/odd -D" && page.text(at("journal")).includes("Started odd.service"), page.text(at("details")));
    await page.click(at("follow-journal"));
    await until(() => server.argsOf("start_log_stream").length === 1, "the followed journal");
    check("services: the journal of a service is followed in the panel, and the details stay", JSON.stringify(server.argsOf("start_log_stream")[0].request.log.source) === '{"kind":"service","name":"odd.service"}' && page.count(at("details")) === 1 && page.count("[data-dock-tab]") === 1);
    await page.click("[data-dock-tab] .close");
    server.profiles["odd.service"] = { journal: null };
    server.profiles["tty.service"] = { journal: [], result: "exit-code", exitStatus: 3 };
    await pick("tty");
    const emptyJournal = page.count(at("empty-journal")) === 1 && fact("result") === "exit-code, exit code 3";
    await pick("odd");
    check("services: a missing journalctl and an empty journal are told apart", emptyJournal && page.count(at("no-journal")) === 1);
    server.next.read_service = () => { throw { kind: "message", message: "LOST" }; };
    await pick("nginx");
    const lost = page.text(at("details-failed")).includes("LOST") && page.count(at("table")) === 1;
    await page.click(at("details-retry"));
    await calm();
    check("services: details that could not be read say so and can be read again", lost && page.count(at("details-failed")) === 0 && fact("state").includes("stopped"), fact("state"));

    // Обновление само: поиск, выбор и сведения на месте; неудача не стирает список.
    await page.fill(at("search"), "ser");
    const shownBefore = names();
    server.units.find((unit) => unit.name === "tty.service").active = "failed";
    const polled = reads();
    await until(() => reads() > polled && server.busy() === 0, "the list to be read by itself", 15000);
    await pause(80);
    check("services: the list updates by itself and keeps the search, the choice and the details", names().split(" ").includes("tty") === shownBefore.split(" ").includes("tty") && cell("tty", "state").startsWith("failed") && page.value(at("search")) === "ser" && page.text(at("selected")) === "nginx.service" && page.count(at("details")) === 1, `${names()} | ${page.text(at("selected"))}`);
    check("services: an update by itself leaves the operation bar quiet", page.text('[data-shell="operations"]').includes("No operations") || page.count('[data-shell="cancel-operation"]') === 0);
    server.next.list_services = () => { throw { kind: "message", message: "Remote command timed out" }; };
    await page.click(at("refresh"));
    await until(() => page.count(at("stale")) === 1, "the stale notice");
    check("services: a failed update keeps the list and says when it was read", page.count(at("table")) === 1 && page.text(at("stale")).includes("could not be updated") && page.text(at("stale")).includes("timed out"), page.text(at("stale")));
    await page.click(at("refresh"));
    await calm();
    check("services: the next update clears the notice", page.count(at("stale")) === 0);
    server.units = server.units.filter((unit) => unit.name !== "nginx.service");
    await page.click(at("refresh"));
    await calm();
    check("services: a chosen service that is gone is said to be gone", noticeText().includes("no service nginx.service") && page.count(at("details")) === 0 && page.count(at("actions")) === 0, noticeText());

    // Действие кончилось после ухода к другому серверу.
    await page.fill(at("search"), "");
    await pick("journald");
    server.hold("run_service_action");
    server.next.run_service_action = ({ service }) => { throw server.serviceFailure("failed", service, "LATE"); };
    await press("restart");
    await page.click(tab("s2"));
    await page.click('[data-shell="connect"]');
    await until(() => page.count('[data-services-server="s2"]') === 1 && page.count(at("table")) === 1, "the services of the second server");
    server.release("run_service_action");
    await calm();
    check("services: the outcome of another server does not touch this screen", page.count(at("notice")) === 0 && page.count(at("actions")) === 0 && page.value(at("search")) === "");
    await page.click('[data-shell="operations"]');
    check("services: and stands in the list of operations with the name of its server", page.texts("[data-result]").some((line) => line.includes("LATE") && line.includes("Test")), page.texts("[data-result]").join(" | "));
    await page.click('[data-shell="clear-results"]');
    if (page.count('[data-shell="close-operations"]')) await page.click('[data-shell="close-operations"]');
    await page.click(tab("s1"));
    await until(() => page.count('[data-services-server="s1"]') === 1, "the first server");
    check("services: coming back finds the choice of this server", page.text(at("selected")) === "journald.service", page.text(at("selected")));

    // «Обновить» работает и тогда, когда расписание занято чтением сведений.
    await page.dblclick(row("journald"));
    await calm();
    server.hold("read_service");
    const scheduled = reads();
    await until(() => reads() > scheduled, "a scheduled read", 15000);
    await pause(80);
    const asked = reads();
    await page.click(at("refresh"));
    await pause(80);
    check("services: the button reads the list even while the details are being read", reads() === asked + 1, String(reads() - asked));
    server.release("read_service");
    await calm();

    // Остановленный экземпляр шаблона остаётся в списке, хотя systemd его выгрузил.
    server.units.push({ name: "vpn@office.service", description: "Office VPN", autostart: "disabled" });
    await page.click(at("refresh"));
    await calm();
    await pick("vpn@office");
    await press("stop");
    await page.click('[data-shell="confirm-yes"]');
    await calm();
    check("services: a stopped instance of a template stays and can be started again", cell("vpn@office", "state").startsWith("stopped") && page.count(at("notice")) === 0 && actions() === "start enable", `${cell("vpn@office", "state")} | ${noticeText()} | ${actions()}`);

    // Язык меняется на открытом экране.
    await page.click('[data-shell="settings"]');
    await page.click('dialog[open] input[name="language"][value="ru"]');
    await page.click('[data-shell="close-settings"]');
    check("services: the language changes on the open screen", page.text(".screen-header h1") === "Службы" && cell("journald", "autostart") === "не управляется" && cell("backup", "state").startsWith("упала") && page.texts("[data-services-filter]")[1].startsWith("Упавшие"), page.texts("[data-services-filter]").join(" "));

    // systemd на сервере не оказалось: слова, а не пустой список.
    server.next.list_services = () => { throw server.serviceFailure("noSystemd", ""); };
    await page.click(at("refresh"));
    await until(() => page.count(at("no-systemd")) === 1, "the missing systemd");
    check("services: a server without systemd is told in words", page.text(at("no-systemd")).includes("нет systemd") && page.count(at("table")) === 0, page.text(at("no-systemd")));
    page.close();
  }

  /** Экраны контейнеров: состояния, нагрузка, действия, создание, сведения, переходы, образы, тома, сети, две вкладки. */
  async function containersScenarios() {
    const page = await openFrame("containers", '[data-shell="connect"]');
    const { fake: server } = page;
    const at = (name) => `[data-containers="${name}"]`;
    const row = (name) => `[data-containers-row="${name}"]`;
    const cell = (name, what) => page.text(`${row(name)} ${at(what)}`).replace(/\s+/g, " ").trim();
    const names = () => page.texts(`[data-containers-row] ${at("name")} .text`).join(" ");
    const actions = () => ["start", "stop", "restart", "pause", "unpause", "remove"].filter((action) => page.count(`[data-containers-action="${action}"]`)).join(" ");
    const press = (action) => page.click(`[data-containers-action="${action}"]`);
    const calm = async () => { await until(() => server.busy() === 0, "the server to answer"); await pause(60); };
    const pick = async (name) => { await page.click(row(name)); await calm(); };
    const question = () => page.texts('[data-shell="confirm"] p').join(" ");
    const noticeText = () => page.texts(`${at("notice")} p`).join(" ");
    const ran = () => server.argsOf("run_container_action");
    const agree = async () => { await until(() => page.count('[data-shell="confirm"]') === 1, "the question"); await page.click('[data-shell="confirm-yes"]'); };
    const field = (name) => `[data-containers-field="${name}"]`;
    const fact = (key) => page.text(`[data-containers-fact="${key}"] dd`).trim();
    const go = async (section) => { await page.click(`[data-section="${section}"]`); await calm(); };

    // Нагрузка измеряется долго: список её не ждёт.
    server.hold("read_container_load");
    server.next.list_containers = () => { throw server.containerFailure("unavailable", "", "docker: failed to connect"); };
    await page.click('[data-shell="connect"]');
    await until(() => page.count(at("failed")) === 1, "the failed first reading");
    check("containers: a runtime that does not answer is told in words with its message", page.text(at("failed")).includes("Neither Docker nor Podman answers") && page.text(at("failed")).includes("failed to connect") && !page.text(at("failed")).includes("[object"), page.text(at("failed")));
    await page.click(at("retry"));
    await until(() => page.count(at("table")) === 1, "the list");
    check("containers: the ones in trouble come first, then the running ones", names() === "db job loop idle web fresh odd old", names());
    check("containers: the list does not wait for the load", cell("web", "load") === "no data" && cell("job", "load") === "", cell("web", "load"));
    server.release("read_container_load");
    await calm();
    check("containers: the load comes later, and nothing is measured as nothing", cell("web", "load") === "1.5% · 40 MB" && cell("db", "load") === "no data", `${cell("web", "load")} | ${cell("db", "load")}`);
    const states = ["web", "db", "loop", "job", "idle", "fresh", "odd"].map((name) => cell(name, "state")).join("|");
    check("containers: every state is named, with the time or the code", states === "running3 hours|runningunhealthy3 hours|restarting, code 3|stopped, code 7, out of memory|paused|created|hibernating", states);
    const counts = page.texts("[data-containers-filter]").join(" ");
    check("containers: the counts cover every container", counts === "All8 In trouble3 Running4 Stopped4", counts);

    // Поиск и отбор не спрашивают сервер.
    const reads = () => server.argsOf("list_containers").length;
    const before = reads();
    await page.fill(at("search"), "NGINX");
    const byImage = names();
    await page.fill(at("search"), "shop");
    const byProject = names();
    await page.fill(at("search"), "zzz");
    check("containers: the search looks into the image and the project", byImage === "web old" && byProject === "db web" && page.text(at("empty")).includes("“zzz”"), `${byImage} | ${byProject} | ${page.text(at("empty"))}`);
    await page.fill(at("search"), "");
    await page.click('[data-containers-filter="trouble"]');
    check("containers: the filter shows those in trouble without asking the server", names() === "db job loop" && reads() === before, names());
    await page.click('[data-containers-filter="all"]');

    // Набор действий; выбор не сдвигает строки.
    const place = [page.rect(row("old")).top, page.rect(".under").height];
    const offered = {};
    for (const name of ["web", "loop", "idle", "job", "fresh", "odd"]) { await pick(name); offered[name] = actions(); }
    check("containers: only the actions that can succeed are offered", offered.web === "stop restart pause" && offered.loop === "stop restart" && offered.idle === "unpause" && offered.job === "start remove" && offered.fresh === "start remove" && offered.odd === "", JSON.stringify(offered));
    await pick("web");
    check("containers: choosing one moves no row and keeps the actions in one line", page.rect(row("old")).top === place[0] && page.rect(".under").height === place[1] && page.rect(at("clear")).right <= page.rect(at("actions")).right && page.rect(at("selected")).width > 40, `${place} → ${page.rect(row("old")).top} ${page.rect(".under").height} ${page.rect(at("selected")).width}`);

    // Вопрос называет контейнер именем; отказ ничего не отправляет.
    await press("stop");
    await until(() => page.count('[data-shell="confirm"]') === 1, "the stop question");
    const asked = question();
    await page.click('[data-shell="confirm-no"]');
    await pause(60);
    check("containers: the question names the container, and declining sends nothing", asked.startsWith("web ") && ran().length === 0, asked);
    server.hold("run_container_action");
    await press("stop");
    await agree();
    await pause(40);
    const during = reads();
    await page.click(at("refresh"));
    await until(() => reads() === during + 1, "a read during the action");
    check("containers: the list is read while the action runs, and the action is not sent twice", page.attr('[data-containers-action="stop"]', "disabled") !== null && ran().length === 1);
    server.release("run_container_action");
    await until(() => cell("web", "state").startsWith("stopped"), "the stopped container");
    await calm();
    check("containers: a container stopped from outside is not in trouble", cell("web", "state") === "stopped, code 143" && actions() === "start remove" && page.count(at("notice")) === 0, cell("web", "state"));

    // Созданный с `--rm`: вопрос говорит, что контейнер исчезнет, а не остановится до запуска.
    server.containers.push({ name: "brief", image: "tool:1", autoRemove: true });
    await page.click(at("refresh"));
    await until(() => page.count(row("brief")) === 1, "the container that removes itself");
    await pick("brief");
    await press("stop");
    await until(() => page.count('[data-shell="confirm"]') === 1, "the question about the removal");
    check("containers: stopping one that removes itself is called a removal", question().includes("brief was created to be removed") && question().includes("cannot be started again") && !question().includes("until it is started") && page.text('[data-shell="confirm-yes"]').includes("Stop and remove"), question());
    await agree();
    await until(() => page.count(row("brief")) === 0, "the container to disappear");
    await calm();
    check("containers: and afterwards it is said that it is gone", noticeText().includes("brief ended and removed itself") && page.attr(at("notice"), "role") !== "alert", noticeText());

    // Запустился и сразу завершился.
    await pick("job");
    server.next.run_container_action = () => server.outcome(server.containers.find((item) => item.name === "job"));
    await press("start");
    await until(() => page.count(at("notice")) === 1, "the notice");
    check("containers: one that ended at once is not called started", noticeText().includes("started and ended at once, code 7, out of memory") && page.attr(at("notice"), "role") === "alert", noticeText());
    await calm();
    server.next.run_container_action = () => { throw server.containerFailure("failed", "job", "driver failed <img src=x onerror=alert(1)>", server.container(server.containers.find((item) => item.name === "job"))); };
    await press("start");
    await until(() => noticeText().includes("The action failed"), "the failure");
    await calm();
    check("containers: the message of the runtime is shown as text", noticeText().includes("<img src=x onerror=alert(1)>") && page.count(`${at("notice")} img`) === 0 && noticeText().includes("The container now: stopped, code 7, out of memory."), noticeText());
    await page.click('[data-shell="operations"]');
    check("containers: the list of operations names the reason in words", page.texts("[data-result]").some((line) => line.includes("The action failed: job")) && !page.texts("[data-result]").join(" ").includes("[object"), page.texts("[data-result]").join(" | "));
    await page.click('[data-shell="clear-results"]');
    if (page.count('[data-shell="close-operations"]')) await page.click('[data-shell="close-operations"]');
    await page.click(at("dismiss-notice"));
    server.next.run_container_action = () => ({ kind: "unknown", detail: "daemon is busy" });
    await press("start");
    await until(() => page.count(at("notice")) === 1, "the unread state");
    check("containers: an action whose state could not be read is not called a failure", noticeText().includes("carried out") && noticeText().includes("daemon is busy") && page.attr(at("notice"), "role") !== "alert", noticeText());
    await calm();
    await page.click(at("dismiss-notice"));
    await pick("old");
    await press("remove");
    await agree();
    await until(() => page.count(row("old")) === 0, "the removed row");
    await calm();
    check("containers: a removed container leaves without a word about vanishing", page.count(at("notice")) === 0 && page.count(at("actions")) === 0);

    // Сведения: журнал со stderr, имена переменных без значений.
    await page.dblclick(row("db"));
    await until(() => page.count(at("journal")) === 1, "the details");
    check("containers: the details show the log with stderr and the variables without values", page.text(at("journal")).includes("written to stderr") && fact("environment") === "PATH, SECRET" && !page.text(at("details")).includes("hunter2") && fact("mounts").includes("/srv → /srv (read only)") && fact("limits") === "CPUs 0.5" && fact("ports") === "none", page.text(at("details")).slice(0, 300));
    await page.click(at("describe"));
    await until(() => page.count(at("description-text")) === 1, "the description");
    check("containers: only the full description shows the values", page.text(at("description-text")).includes("SECRET=hunter2") && page.count('[data-section="images"]') === 1);
    await page.click(at("close-description"));
    server.containerProfiles.db = { journal: null, journalError: "configured logging driver does not support reading" };
    await page.click(at("refresh"));
    await until(() => page.count(at("no-journal")) === 1, "the missing log");
    check("containers: a log that cannot be read says why and keeps the rest", page.text(at("no-journal")).includes("does not support reading") && fact("image") === "postgres:17");
    await page.click(at("close-details"));

    // Обновление само; неудачное показанного не стирает.
    server.containers.find((item) => item.name === "idle").state = "dead";
    const scheduled = reads();
    await until(() => reads() > scheduled, "a scheduled read", 15000);
    await calm();
    check("containers: the screen updates itself and keeps the choice", cell("idle", "state") === "dead" && names().startsWith("db idle job loop") && page.text(at("selected")) === "db" && page.count('[data-shell="operations"] .running') === 0, names());
    server.next.list_containers = () => { throw { kind: "message", message: "Remote command timed out" }; };
    await page.click(at("refresh"));
    await until(() => page.count(at("stale")) === 1, "the stale list");
    check("containers: a failed update keeps the list and says how old it is", names().includes("web") && page.text(at("stale")).includes("timed out"), page.text(at("stale")));
    await page.click(at("refresh"));
    await calm();

    // В описании лежат пароли: от исчезнувшего контейнера оно не переходит к следующему выбранному.
    server.containers.push({ name: "temp" });
    await page.click(at("refresh"));
    await calm();
    await pick("temp");
    await page.click(at("open-details"));
    await until(() => page.count(at("describe")) === 1, "the details of the short-lived one");
    await page.click(at("describe"));
    await until(() => page.count(at("description-text")) === 1, "its description");
    server.containers = server.containers.filter((item) => item.name !== "temp");
    const alone = reads();
    await until(() => reads() > alone, "a scheduled read", 15000);
    await calm();
    const kept = page.count(at("description-text"));
    if (kept) await page.click(at("close-description"));
    const vanished = noticeText();
    await pick("web");
    await pause(100);
    check("containers: a description never moves to another container", kept === 1 && page.count(at("description")) === 0 && !server.argsOf("inspect_resource").some((args) => args.name === "web"), `${kept} ${page.count(at("description"))}`);
    if (page.count(at("description"))) await page.click(at("close-description"));
    check("containers: the one that vanished is called by its name", vanished.includes("no container temp"), vanished);
    if (page.count(at("dismiss-notice"))) await page.click(at("dismiss-notice"));
    await pick("db");

    // Создание: ошибка поля до отправки, занятое имя оставляет введённое, долгое создание уходит в фон.
    await page.click(at("create"));
    await page.fill(field("image"), "nginx:1.27");
    await page.fill(field("name"), "web");
    await page.fill(field("command"), "--port '80");
    await page.click(at("create-submit"));
    const quote = page.text(at("create-problem"));
    await page.fill(field("command"), "--port 80");
    await page.fill(field("ports"), "9000:80\nweb:80");
    await page.click(at("create-submit"));
    check("containers: a wrong field is named before anything is sent", quote.includes("quote") && page.text(at("create-problem")).includes("web:80") && server.argsOf("create_container").length === 0, `${quote} | ${page.text(at("create-problem"))}`);
    await page.fill(field("ports"), "9000:80");
    await page.fill(field("environment"), "SECRET=hunter2");
    await page.click(at("create-submit"));
    await until(() => page.text(at("create-problem")).includes("already taken"), "the taken name");
    await calm();
    check("containers: a taken name keeps what was typed", page.value(field("ports")) === "9000:80" && page.count(at("notice")) === 0, page.text(at("create-problem")));
    await page.fill(field("name"), "web2");
    server.hold("create_container");
    await page.click(at("create-submit"));
    await pause(40);
    await page.click(at("create-cancel"));
    check("containers: a long creation goes on in the background", page.count(at("create-dialog")) === 0 && server.argsOf("create_container").length === 2 && page.count(row("web2")) === 0);
    await page.click(at("create"));
    check("containers: a running creation is shown and cannot be sent again", page.attr(at("create-submit"), "disabled") !== null && page.value(field("name")) === "web2" && page.text(at("create-cancel")).includes("background"), page.text(at("create-cancel")));
    await page.click(at("create-cancel"));
    server.release("create_container");
    await until(() => page.count(row("web2")) === 1, "the created container");
    await calm();
    const draft = server.argsOf("create_container")[1].draft;
    check("containers: the draft goes as it was typed", draft.command === "--port 80" && draft.ports.join() === "9000:80" && draft.environment.join() === "SECRET=hunter2" && draft.restartPolicy === "no", JSON.stringify(draft));
    await page.click(at("create"));
    check("containers: after a success the form is empty again", page.value(field("name")) === "");
    await page.click(at("create-cancel"));

    // Две вкладки.
    const tab = (id) => `[data-tab="${id}"]`;
    await page.click(tab("s2"));
    await page.click('[data-shell="connect"]');
    await until(() => page.count('[data-containers-server="s2"]') === 1 && page.count(at("table")) === 1, "the second server");
    check("containers: another server starts with nothing chosen", page.count(at("actions")) === 0 && page.value(at("search")) === "");
    await page.click(tab("s1"));
    await until(() => page.count('[data-containers-server="s1"]') === 1, "the first server");
    await calm();
    check("containers: coming back finds the choice of this server", page.text(at("selected")) === "db");

    // Образы: удаляется метка, а не образ.
    await go("images");
    check("containers: every tag has a row, and an unnamed image is called so", names() === "nginx:1.27 nginx:stable bbb222 (unnamed)" && cell("bbb222 (unnamed)", "size") === "no data", names());
    await pick("nginx:stable");
    await press("remove");
    await until(() => page.count('[data-shell="confirm"]') === 1, "the image question");
    check("containers: the image question tells that other tags stay", question().includes("nginx:stable") && question().includes("other tags"), question());
    await page.click('[data-shell="confirm-yes"]');
    await until(() => page.count(row("nginx:stable")) === 0, "the removed tag");
    await calm();
    check("containers: only that tag is removed", server.argsOf("remove_container_resource")[0].name === "nginx:stable" && page.count(row("nginx:1.27")) === 1);
    await page.click(at("create"));
    await page.fill(at("name-input"), "redis:7");
    await page.click(at("name-submit"));
    await until(() => page.count(row("redis:7")) === 1, "the pulled image");
    check("containers: a pulled image is told on the screen", noticeText().includes("redis:7") && page.count(at("name-dialog")) === 0, noticeText());

    // Тома и сети.
    await go("volumes");
    await pick("pgdata");
    await press("remove");
    await until(() => page.count('[data-shell="confirm"]') === 1, "the volume question");
    const volumeQuestion = question();
    await page.click('[data-shell="confirm-yes"]');
    await until(() => page.count(at("notice")) === 1, "the refusal");
    check("containers: a volume warns about its data, and one in use stays", volumeQuestion.includes("cannot be restored") && noticeText().includes("A container uses this") && page.count(row("pgdata")) === 1 && cell("pgdata", "usage") === "yes", `${volumeQuestion} | ${noticeText()}`);
    await calm();
    await page.click(at("create"));
    await page.fill(at("name-input"), "stale");
    await page.click(at("name-submit"));
    await until(() => page.count(at("name-problem")) === 1, "the taken volume name");
    check("containers: a taken volume name is told in the window", page.text(at("name-problem")).includes("already taken: stale"), page.text(at("name-problem")));
    // Том ждёт в очереди за долгой работой: окно можно убрать, а отказ остаётся на экране.
    server.hold("create_container_resource");
    await page.click(at("name-submit"));
    await pause(40);
    await page.click(at("name-cancel"));
    const freed = page.count(at("name-dialog")) === 0;
    server.release("create_container_resource");
    await calm();
    check("containers: a volume that waits does not lock the app", freed && noticeText().includes("already taken: stale"), `${freed} ${noticeText()}`);
    if (page.count(at("name-dialog"))) await page.click(at("name-cancel"));
    await go("container-networks");
    await pick("bridge (built in)");
    const builtin = actions();
    await pick("shop_default");
    check("containers: a built-in network is not offered for removal", builtin === "" && actions() === "remove", `${builtin} | ${actions()}`);

    // Язык меняется на открытом экране.
    await go("containers");
    await page.click('[data-shell="settings"]');
    await page.click('dialog[open] input[name="language"][value="ru"]');
    await page.click('[data-shell="close-settings"]');
    check("containers: the language changes on the open screen", page.text(".screen-header h1") === "Контейнеры" && cell("loop", "state") === "перезапускается, код 3" && page.texts("[data-containers-filter]")[1].startsWith("С ошибкой"), cell("loop", "state"));

    const longest = page.rect(`${row("job")} .state`);
    const room = page.rect(`${row("job")} ${at("state")}`);
    check("containers: the longest state is not cut", cell("job", "state") === "остановлен, код 7, не хватило памяти" && longest.right <= room.right, `${longest.right} ${room.right}`);

    // Слежение за журналом и терминал открываются в нижней панели, а список остаётся.
    await pick("db");
    await page.click(at("open-logs"));
    await until(() => server.argsOf("start_log_stream").length === 1, "the followed log");
    check("containers: following a log opens it in the panel, and the list stays", JSON.stringify(server.argsOf("start_log_stream")[0].request.log.source) === '{"kind":"container","name":"db"}' && page.text("[data-dock-tab][aria-selected=true] .title") === "db" && page.count(at("table")) === 1, JSON.stringify(server.argsOf("start_log_stream")[0]));
    await pick("db");
    await page.click(at("open-logs"));
    await pause(150);
    check("containers: the same log is not opened twice", page.count("[data-dock-tab]") === 1 && server.argsOf("start_log_stream").length === 1);
    server.next.container_exec = () => { throw server.containerFailure("noShell", "db"); };
    await pick("db");
    await page.click(at("open-terminal"));
    await until(() => page.count(at("notice")) === 1, "the refused terminal");
    check("containers: a container without a shell stays on its screen and says so", noticeText().includes("нет ни одной оболочки") && page.count(at("table")) === 1, noticeText());
    await page.click(at("open-terminal"));
    await until(() => server.argsOf("start_terminal").length === 1, "the terminal");
    check("containers: the terminal opens inside the container", server.argsOf("start_terminal")[0].request.command.includes("exec -it 'db'"), JSON.stringify(server.argsOf("start_terminal")[0]));
    page.close();

    const bare = await openFrame("bareContainers", '[data-shell="connect"]');
    bare.fake.next.list_containers = () => { throw bare.fake.containerFailure("unavailable", ""); };
    await bare.click('[data-shell="connect"]');
    await until(() => bare.count(at("failed")) === 1, "the missing runtime");
    check("containers: a server without Docker and Podman is told in words", bare.text(at("failed")).includes("Neither Docker nor Podman"), bare.text(at("failed")));
    bare.close();
  }

  /** Экран Compose: список и поиск файлов, страница проекта, вопросы с изменениями, действия, службы, переходы, две вкладки. */
  async function composeScenarios() {
    const page = await openFrame("compose", '[data-shell="connect"]');
    const { fake: server } = page;
    const at = (name) => `[data-compose="${name}"]`;
    const row = (name) => `[data-compose-row="${name}"]`;
    const service = (name) => `[data-compose-service-row="${name}"]`;
    const flat = (selector) => page.text(selector).replace(/\s+/g, " ").trim();
    const cell = (name, what) => flat(`${row(name)} ${at(what)}`);
    const part = (name, what) => flat(`${service(name)} [data-compose-service="${what}"]`);
    const names = () => page.texts(`[data-compose-row] ${at("name")} .text`).join(" ");
    const services = () => page.texts('[data-compose-service-row] [data-compose-service="name"] .text').join(" ");
    const actions = () => ["up", "start", "stop", "restart", "pull", "rebuild", "down"].filter((action) => page.count(`[data-compose-action="${action}"]`)).join(" ");
    const own = () => ["start", "stop", "restart", "scale", "terminal", "logs"].filter((action) => page.count(`[data-compose-service-action="${action}"]`)).join(" ");
    const press = (action) => page.click(`[data-compose-action="${action}"]`);
    const calm = async () => { await until(() => server.busy() === 0, "the server to answer"); await pause(60); };
    const open = async (name) => { await page.click(row(name)); await calm(); };
    const back = async () => { await page.click(at("back")); await calm(); };
    const asked = async () => { await until(() => page.count('[data-shell="confirm"]') === 1, "the question"); return page.texts('[data-shell="confirm"] p').join(" "); };
    const yes = async () => { await page.click('[data-shell="confirm-yes"]'); await calm(); };
    const no = async () => { await page.click('[data-shell="confirm-no"]'); await calm(); };
    const noticeText = () => page.texts(`${at("notice")} p`).join(" ");
    const sent = () => server.argsOf("run_compose_action").map((args) => args.request);
    const go = async (section) => { await page.click(`[data-section="${section}"]`); await calm(); };

    // Docker не ответил: причина словами, а не пустой список.
    server.hold("find_compose_files");
    server.next.list_compose_projects = () => { throw server.composeFailure("unavailable", "", { detail: "failed to connect" }); };
    await page.click('[data-shell="connect"]');
    await until(() => page.count(at("failed")) === 1, "the failed first reading");
    check("compose: a runtime that does not answer is told in words with its message", page.text(at("failed")).includes("Docker and Podman do not answer") && page.text(at("failed")).includes("failed to connect"), page.text(at("failed")));
    await page.click(at("retry"));
    await until(() => page.count(at("table")) === 1, "the list");
    check("compose: running projects do not wait for the search of files, and trouble comes first", names() === "shop blog staging" && page.count(at("finding")) === 1, names());
    check("compose: the state is named in words, and a project started from an unusual place is there", cell("shop", "state") === "needs attention" && cell("blog", "state") === "running" && cell("staging", "state") === "stopped" && cell("staging", "directory") === "/data/far" && cell("shop", "services") === "1 of 3 running", `${cell("shop", "state")} | ${cell("shop", "services")}`);
    server.release("find_compose_files");
    await until(() => page.count(row("new")) === 1, "the project found by its file");
    check("compose: a project not started yet comes last, and a folder in use is not repeated", names() === "shop blog staging new" && cell("new", "state") === "not started", names());
    const searches = server.argsOf("find_compose_files").length;
    await page.fill(at("search"), "EXTRA");
    const byService = names();
    await page.fill(at("search"), "zzz");
    check("compose: the search looks into the services and says when nothing fits", byService === "shop" && page.text(at("empty")).includes("“zzz”"), byService);
    await page.fill(at("search"), "");

    // Страница проекта: службы из файлов и из контейнеров, что изменится, файлы.
    await open("shop");
    check("compose: a service that failed comes first with its code, and one only in the files is not created", services() === "db web extra worker" && part("db", "state") === "stopped, code 3" && part("worker", "state") === "not created", `${services()} | ${part("db", "state")} | ${part("worker", "state")}`);
    check("compose: every service says what applying the files will do to it", part("web", "change") === "will be recreated" && part("worker", "change") === "will be created" && part("db", "change") === "no changes", part("web", "change"));
    check("compose: the page tells beforehand what will change", page.text(at("changes")).includes("Will be recreated: web.") && page.text(at("changes")).includes("Will be created: worker."), page.text(at("changes")));
    check("compose: every file of the project is listed, and the others beside it are not called its own", page.texts("[data-compose-file]").join(" ") === "/srv/shop/compose.yml /srv/shop/compose.override.yml" && page.text(at("other-files")).includes("docker-compose.prod.yml"), page.texts("[data-compose-file]").join(" "));
    check("compose: only the actions that can succeed are offered", actions() === "up start stop restart pull rebuild down", actions());
    await page.click(service("web"));
    const names1 = page.text('[data-compose-fact="environment"] dd');
    check("compose: a service shows the names of its variables and what it depends on", names1 === "DB_PASSWORD, TZ" && page.text('[data-compose-fact="dependsOn"] dd') === "db", names1);
    check("compose: a running service offers its own actions", own() === "stop restart scale terminal logs", own());
    await page.click(service("extra"));
    check("compose: a stopped service offers no terminal", own() === "start scale logs", own());

    // Вопрос называет только то, что изменится; отказ ничего не отправляет.
    await press("up");
    const first = await asked();
    await no();
    check("compose: the question names the services that change and only them; declining sends nothing", first.includes("recreated: web.") && !first.includes("extra") && !first.includes("db") && sent().length === 0, first);
    // Файл изменили, пока вопрос был на экране.
    await press("up");
    await asked();
    server.compose.profiles.shop.changes.recreated = ["db", "web"];
    await yes();
    const second = await asked();
    check("compose: files changed after the question ask again, and nothing was done", second.includes("recreated: db, web.") && sent().length === 1 && page.count(at("notice")) === 0, second);
    // Второе согласие; служба падает сразу после запуска.
    const crash = ({ request }) => {
      const project = server.compose.projects.find((item) => item.name === "shop");
      server.compose.profiles.shop.changes = server.composeProfile({}).changes;
      Object.assign(project.services.find((item) => item.name === "db").containers[0], { state: "exited", exitCode: 3 });
      return { kind: "present", project: structuredClone(project), request };
    };
    server.next.run_compose_action = crash;
    await yes();
    check("compose: the consent names every service, and a service that ended at once is told with its code", JSON.stringify(sent()[1].agreed) === '["db","web"]' && noticeText().includes("db started and ended at once, code 3") && page.attr(at("notice"), "role") === "alert", `${JSON.stringify(sent()[1])} ${noticeText()}`);
    await page.click(at("dismiss-notice"));

    // Действие со службой не трогает остальные и не выполняется дважды.
    await page.click(service("extra"));
    server.hold("run_compose_action");
    await page.click('[data-compose-service-action="start"]');
    await pause(40);
    const reads = () => server.argsOf("list_compose_projects").length;
    const before = reads();
    await page.click(at("refresh"));
    await until(() => reads() === before + 1, "a read during the action");
    check("compose: the screen reads on while the action runs, and the action is not sent twice", page.attr('[data-compose-service-action="start"]', "disabled") !== null && page.attr('[data-compose-action="up"]', "disabled") !== null);
    server.release("run_compose_action");
    await until(() => part("extra", "state") === "running", "the started service");
    await calm();
    check("compose: one service is started alone", part("db", "state") === "stopped, code 3" && sent().at(-1).service === "extra" && page.count(at("notice")) === 0, JSON.stringify(sent().at(-1)));
    await page.click('[data-compose-service-action="stop"]');
    const stopping = await asked();
    await yes();
    check("compose: stopping a service is asked about, by its name", stopping.startsWith("extra ") && part("extra", "state") === "stopped, code 143", stopping);

    // Число копий.
    await page.click(service("web"));
    await page.click('[data-compose-service-action="scale"]');
    const refused = [];
    for (const value of ["0", "101", "", "1.5", "1"]) { await page.fill(at("scale-count"), value); refused.push(page.attr(at("scale-submit"), "disabled") !== null); }
    await page.fill(at("scale-count"), "3");
    await page.click(at("scale-submit"));
    await calm();
    check("compose: the number of copies is checked before it is sent", refused.every(Boolean), refused.join(" "));
    check("compose: copies are set for one service, and the row counts them", part("web", "state") === "3 of 3 running" && sent().at(-1).replicas === 3 && sent().at(-1).service === "web" && part("extra", "state") === "stopped, code 143", part("web", "state"));
    server.next.run_compose_action = () => { throw server.composeFailure("failed", "shop", { detail: "container name <img src=x onerror=alert(1)> is taken\nline two" }); };
    await page.click('[data-compose-service-action="scale"]');
    await page.fill(at("scale-count"), "2");
    await page.click(at("scale-submit"));
    await until(() => page.count(at("notice")) === 1, "the refused copies");
    check("compose: a refusal is named, and the message of the program is shown as plain text", noticeText().includes("The action failed: shop") && noticeText().includes("<img src=x") && page.count(`${at("notice")} img`) === 0, noticeText());
    await calm();

    // Удаление контейнеров оставляет тома; страница остаётся с папкой проекта.
    await press("down");
    const removing = await asked();
    await yes();
    check("compose: removing the containers says that the volumes stay", removing.includes("The volumes, images and project files will stay"), removing);
    check("compose: the page stays with the folder of the project, ready to start again", page.attr("[data-compose-project]", "data-compose-project") === "shop" && flat(at("project-state")) === "not started" && noticeText().includes("the volumes stay"), flat(at("project-state")));
    server.compose.profiles["/srv/shop/compose.yml"] = { ...server.composeProfile({ web: {} }, { created: ["web"] }) };
    await back();

    // Запуск из папки: проект получает своё имя, страница остаётся с ним.
    await open("new");
    check("compose: a project not started offers to start it, and nothing of its containers", actions() === "up pull" && page.text('[data-compose-action="up"]').trim() === "Start" && page.count(at("open-logs")) === 0, actions());
    await press("up");
    const starting = await asked();
    await yes();
    check("compose: starting names what will be created", starting.includes("created: app, cache.") && starting.includes("downloaded"), starting);
    check("compose: the started project stays open under its own name", flat(at("project-state")) === "running" && services() === "app cache" && noticeText().includes("the files are applied"), `${flat(at("project-state"))} ${services()}`);
    await press("up");
    const unchanged = await asked();
    await no();
    check("compose: files that match are applied only after a warning about the networks", unchanged.includes("Networks and volumes are not compared") && !unchanged.includes("Will be"), unchanged);
    await back();

    // Файл с ошибкой: проект на месте, причина и сообщение программы видны.
    server.compose.profiles.blog = server.composeFailure("invalidFile", "blog", { detail: "yaml: line 3: did not find expected node content" });
    await open("blog");
    check("compose: a broken file is named with the message, and the services are still shown", page.text(at("broken")).includes("did not accept the project files: blog") && page.text(at("broken")).includes("yaml: line 3") && part("web", "state") === "running", page.text(at("broken")));
    check("compose: a project with a broken file can be stopped but not applied", actions() === "stop restart down" && page.text(at("broken")).includes("without the files"), actions());
    server.compose.byName = false;
    await page.click(at("refresh"));
    await calm();
    check("compose: a program that needs the files offers nothing without them", actions() === "" && !page.text(at("broken")).includes("without the files"), actions());
    server.compose.byName = true;

    // Предсказать нельзя: вопрос этого не скрывает.
    server.compose.profiles.blog = server.composeProfile({ web: {} }, { predictable: false });
    await page.click(at("refresh"));
    await calm();
    await press("up");
    const unsure = await asked();
    await no();
    check("compose: when the changes cannot be told beforehand, the question says so", unsure.includes("cannot tell in advance") && part("web", "change") === "not known in advance", unsure);

    // Действие выполнено, а состояние не прочиталось.
    server.next.run_compose_action = () => ({ kind: "unknown", detail: "timed out" });
    await press("pull");
    await calm();
    check("compose: an action whose state could not be read is not called failed", noticeText().includes("no need to repeat it") && page.attr(at("notice"), "role") === "status", noticeText());

    // Проект исчез с сервера вместе со своей папкой.
    await page.click(at("dismiss-notice"));
    server.compose.projects = server.compose.projects.filter((item) => item.name !== "blog");
    await page.click(at("refresh"));
    await until(() => page.count(at("table")) === 1, "the list");
    check("compose: a project that vanished is said to be gone", noticeText() === "Project blog is no longer on the server.", noticeText());
    check("compose: the disk is not searched again by itself", server.argsOf("find_compose_files").length === searches, `${searches} ${server.argsOf("find_compose_files").length}`);

    // Compose на сервере нет: проекты видны, действовать нечем.
    server.compose.program = null;
    await page.click(at("refresh"));
    await calm();
    await open("staging");
    check("compose: without a Compose program the projects are shown and it is said why nothing can be done", page.text(at("no-program")).includes("no Compose program") && actions() === "" && part("web", "state") === "stopped, code 143", actions());
    server.compose.program = "docker compose";
    await page.click(at("refresh"));
    await calm();

    // Две вкладки: чужих проектов не видно, открытая страница на месте.
    await page.click(tab("s2"));
    await page.click('[data-shell="connect"]');
    await until(() => page.count(`[data-compose-server="s2"] ${at("table")}`) === 1, "the second server");
    const theirs = page.count("[data-compose-project]");
    await page.click(tab("s1"));
    await calm();
    check("compose: the open project belongs to its own tab", theirs === 0 && page.attr("[data-compose-project]", "data-compose-project") === "staging");

    // Язык меняется на открытом экране.
    await page.click('[data-shell="settings"]');
    await page.click('dialog[open] input[name="language"][value="ru"]');
    await page.click('[data-shell="close-settings"]');
    check("compose: the language changes on the open screen", flat(at("project-state")) === "остановлен" && page.text('[data-compose-action="up"]').trim() === "Применить файлы" && part("web", "state") === "остановлен, код 143", flat(at("project-state")));

    // Переходы: папка файлов, контейнеры, журнал проекта и службы, терминал.
    server.entries["/data"] = { kind: "directory" };
    server.entries["/data/far"] = { kind: "directory" };
    await page.click(at("open-folder"));
    await until(() => page.count('[data-files-part="/data/far"]') === 1, "the folder of the project");
    check("compose: the folder of a file opens in the files", server.argsOf("list_remote_folder").at(-1).request.path === "/data/far", JSON.stringify(server.argsOf("list_remote_folder").at(-1).request));
    await go("compose");
    await page.click(at("open-containers"));
    await until(() => page.count('[data-containers="search"]') === 1, "the containers");
    check("compose: the containers open with the name of the project in the search", page.value('[data-containers="search"] input') === "staging" || page.value('[data-containers="search"]') === "staging", String(page.value('[data-containers="search"]')));
    await go("compose");
    await page.click(at("open-logs"));
    await until(() => server.argsOf("start_log_stream").length === 1, "the followed log");
    const followed = JSON.stringify(server.argsOf("start_log_stream")[0].request.log.source);
    check("compose: following a project opens the logs of all its services by its name", followed === '{"kind":"compose","project":"staging","service":null}' && page.text("[data-dock-tab][aria-selected=true] .title") === "staging", followed);
    await page.click(service("web"));
    await page.click('[data-compose-service-action="start"]');
    await until(() => page.count('[data-compose-service-action="terminal"]') === 1, "the running service");
    await calm();
    await page.click('[data-compose-service-action="logs"]');
    await until(() => server.argsOf("start_log_stream").length === 2, "the log of the service");
    check("compose: the log of a service follows only it", server.argsOf("start_log_stream")[1].request.log.source.service === "web" && page.text("[data-dock-tab][aria-selected=true] .title") === "staging / web", JSON.stringify(server.argsOf("start_log_stream")[1].request.log));
    server.next.container_exec = () => { throw server.containerFailure("noShell", "staging-web-1"); };
    await page.click('[data-compose-service-action="terminal"]');
    await until(() => page.count(at("notice")) === 1, "the refused terminal");
    check("compose: a service without a shell stays on its page and says so", noticeText().includes("нет ни одной оболочки"), noticeText());
    server.next.container_exec = ({ container }) => ({ command: `exec docker exec -it '${container}' '/bin/sh'`, shell: "/bin/sh" });
    await page.click('[data-compose-service-action="terminal"]');
    await until(() => server.argsOf("start_terminal").length === 1, "the terminal");
    check("compose: the terminal opens inside the container of the service", server.argsOf("start_terminal")[0].request.command.includes("staging-web-1"), JSON.stringify(server.argsOf("start_terminal")[0]));
    page.close();

    // Проектов нет: сказано, где искали; оборванный поиск не выдаёт себя за полный.
    const empty = await openFrame("noCompose", '[data-shell="connect"]');
    await empty.click('[data-shell="connect"]');
    await until(() => empty.count(at("empty")) === 1, "the empty list");
    check("compose: an empty server says where the files were looked for", empty.text(at("empty")).includes("There are no Compose projects") && empty.text(at("empty")).includes("/root, /opt, /srv, /var/www"), empty.text(at("empty")));
    empty.fake.compose.truncated = true;
    await empty.click(at("find"));
    await until(() => empty.count(at("find-truncated")) === 1, "the cut search");
    empty.fake.next.find_compose_files = () => { throw { kind: "message", message: "disk is <b>slow</b>" }; };
    await empty.click(at("find"));
    await until(() => empty.count(at("find-failed")) === 1, "the failed search");
    check("compose: a search that failed says why and leaves the list", empty.text(at("find-failed")).includes("<b>slow</b>") && empty.count(`${at("find-failed")} b`) === 0, empty.text(at("find-failed")));
    empty.close();
  }

  /** Cron: что запустится, а что нет, форма с ближайшими запусками и судьба набранного. */
  async function cronScenarios() {
    const page = await openFrame("cron", '[data-shell="connect"]');
    const { fake: server } = page;
    const at = (name) => `[data-cron="${name}"]`;
    const row = (command) => `[data-cron-row="${command}"]`;
    const cell = (command, what) => page.text(`${row(command)} ${at(what)}`).replace(/\s+/g, " ").trim();
    const shown = () => page.texts(`[data-cron-row] ${at("name")} .text`);
    const calm = async () => { await until(() => server.busy() === 0, "the server to answer"); await pause(60); };
    const reads = () => server.argsOf("list_cron_jobs").length;
    const refresh = async () => { await page.click(at("refresh")); await calm(); };
    const question = () => page.texts('[data-shell="confirm"] p').join(" ");
    const formOpen = () => page.count(at("form-schedule")) === 1;
    const lastSave = () => server.argsOf("save_cron_job").at(-1)?.input;
    const type = async (schedule, command) => { await page.fill(at("form-schedule"), schedule); if (command !== undefined) await page.fill(at("form-command"), command); await calm(); };
    const submitForm = async () => { await page.click(at("submit")); await calm(); };

    server.next.list_cron_jobs = () => { throw { kind: "message", message: "Remote command timed out" }; };
    await page.click('[data-shell="connect"]');
    await until(() => page.count(at("failed")) === 1, "the failed first reading");
    check("cron: a failed first reading says why and offers to try again", page.text(at("failed")).includes("Remote command timed out") && page.count(at("retry")) === 1, page.text(at("failed")));
    await page.click(at("retry"));
    await until(() => page.count(at("table")) === 1, "the list");

    // Список: слова, запись как есть и задачи, которые не запустятся.
    check("cron: every job is listed, one's own first", shown().length === 8 && shown()[0] === "/usr/bin/backup --all", shown().join(" | "));
    check("cron: a schedule is put into words and shown as written", cell("/usr/bin/backup --all", "schedule") === "on weekdays at 9:00 0 9 * * 1-5" && cell("tar cf /b/$(date +%F).tar /srv", "schedule") === "7,22 3-5 1 */2 mon", `${cell("/usr/bin/backup --all", "schedule")} | ${cell("tar cf /b/$(date +%F).tar /srv", "schedule")}`);
    check("cron: the next run follows the clock of the server", cell("/usr/bin/backup --all", "run") === "Fri, Dec 25, 09:00" && page.text(at("foot")).includes("UTC+03:00"), `${cell("/usr/bin/backup --all", "run")} | ${page.text(at("foot"))}`);
    check("cron: a job cron will skip says why and has no time", cell("/old/backup", "run") === "will not run: file name" && cell("/one", "run") === "will not run: error in line 5", `${cell("/old/backup", "run")} | ${cell("/one", "run")}`);
    check("cron: a nickname, a time zone and a disabled job are named", cell("/opt/warm-up", "run") === "together with cron" && cell("/market/open", "run") === "by time zone Asia/Tokyo" && cell("/usr/bin/old", "run") === "disabled");
    check("cron: only the command that cron cuts is marked", page.count(at("percent")) === 1 && page.count(`${row("tar cf /b/$(date +%F).tar /srv")} ${at("percent")}`) === 1);
    await page.click(row("/one"));
    check("cron: a system job is explained and cannot be changed", page.text(at("note")).includes("On Debian one such line stops the whole file") && page.count("[data-cron-action]") === 0 && page.text(at("read-only")).includes("/etc/cron.d/broken, line 2"), page.text(at("note")));
    await page.dblclick(row("/one"));
    check("cron: a double click does not open the form of a system job", !formOpen());
    await page.click(at("clear"));

    // Поиск и отбор сервер не спрашивают.
    const before = reads();
    await page.fill(at("search"), "cron.d");
    const found = shown().length;
    await page.fill(at("search"), "zzz");
    check("cron: a search looks into the file too, and an empty one names the query", found === 3 && page.text(at("empty")).includes("“zzz”"), `${found} | ${page.text(at("empty"))}`);
    await page.fill(at("search"), "");
    await page.click('[data-cron-filter="disabled"]');
    const disabled = shown().join();
    await page.click('[data-cron-filter="system"]');
    check("cron: the filters show jobs of one kind", disabled === "/usr/bin/old" && shown().length === 4 && page.texts("[data-cron-filter]").join(" ") === "All8 Mine4 System4 Disabled1", page.texts("[data-cron-filter]").join(" "));
    await page.click('[data-cron-filter="all"]');
    check("cron: the server is not asked for that", reads() === before);

    // Состояние программы, сбой чтения своих задач, закрытый файл.
    check("cron: nothing is said about a program that runs", page.count(at("not-running")) === 0);
    server.cron.daemon = "absent";
    server.cron.unread = ["/etc/cron.d/secret"];
    server.cron.userFailure = { ...server.cronFailure("unreadable", { detail: "crontab: <b>must</b> be suid" }) };
    delete server.cron.userFailure.kind;
    const own = server.cron.jobs;
    server.cron.jobs = own.filter((job) => job.origin.kind === "system");
    await refresh();
    check("cron: a stopped program is told about", page.text(at("not-running")).includes("no job will run"), page.text(at("not-running")));
    check("cron: a file that cannot be read is named", page.text(at("unread")).includes("/etc/cron.d/secret"));
    check("cron: a crontab that cannot be read does not look empty", page.text(at("user-failed")).includes("did not give out the crontab") && page.text(at("user-failed")).includes("<b>must</b>") && page.count(`${at("user-failed")} b`) === 0 && shown().length === 4, page.text(at("user-failed")));
    check("cron: what the server did not give out is not counted as zero", page.texts("[data-cron-filter]").join(" ") === "All4 Mineno data System4 Disabledno data", page.texts("[data-cron-filter]").join(" "));
    await page.click('[data-cron-filter="disabled"]');
    check("cron: and an empty filter does not claim there are none", page.text(at("empty")).includes("Could not read your own jobs"), page.text(at("empty")));
    await page.click('[data-cron-filter="all"]');
    check("cron: and nothing can be added to it", page.attr(at("add"), "disabled") !== null);
    Object.assign(server.cron, { daemon: "hidden", unread: [], userFailure: null, jobs: own });
    await refresh();
    check("cron: hidden processes prove nothing", page.count(at("not-running")) === 0 && page.count(at("user-failed")) === 0 && shown().length === 8);

    // Форма: ближайшие запуски, ошибка под полем, знак процента.
    await page.click(at("add"));
    check("cron: a new form starts clean", page.value(at("form-schedule")) === "0 * * * *" && page.value(at("form-command")) === "" && page.count(at("problem")) === 0 && page.attr(at("submit"), "disabled") !== null);
    await type("30 6 * * 1", "/usr/bin/report");
    check("cron: the form shows the next three runs", page.texts(`${at("runs")} li`).join("; ") === "Mon, Dec 28, 06:30; Mon, Jan 4, 06:30; Mon, Jan 11, 06:30" && page.text(at("words")).includes("on Mondays at 6:30"), page.text(at("preview")));
    const saves = server.argsOf("save_cron_job").length;
    await type("5/15 * * * *");
    check("cron: an error in the schedule is under the field with advice", page.text(at("preview")).includes("“minute” field is not valid: 5/15") && page.text(at("preview")).includes("5-59/15"), page.text(at("preview")));
    await submitForm();
    check("cron: a schedule known to be wrong is not sent", formOpen() && server.argsOf("save_cron_job").length === saves);
    await page.click('[data-cron-preset="workdays"]');
    await calm();
    check("cron: a ready-made schedule fills the field", page.value(at("form-schedule")) === "0 9 * * 1-5" && page.attr('[data-cron-preset="workdays"]', "aria-pressed") === "true");
    await type("0 0 31 2 *");
    await submitForm();
    check("cron: a job that will never run asks first", page.text(at("instead")).includes("never run") && page.count(at("words")) === 0 && question().includes("0 0 31 2 *"), question());
    await page.click('[data-shell="confirm-no"]');
    check("cron: declining sends nothing and keeps the form", formOpen() && server.argsOf("save_cron_job").length === saves);
    await type("30 6 * * 1", "tar cf /b/$(date +%F).tar /srv");
    const warned = page.text(at("percent-warning"));
    await page.click(at("escape-percent"));
    check("cron: the percent sign is warned about and escaped on request", warned.includes("cuts the command") && page.value(at("form-command")) === "tar cf /b/$(date +\\%F).tar /srv" && page.count(at("percent-warning")) === 0, page.value(at("form-command")));
    await type("30 6 * * 1", "one\ntwo");
    check("cron: a command of two lines is refused at once", page.count(at("multiline")) === 1 && page.attr(at("submit"), "disabled") !== null);

    // Обновление при открытой форме её не трогает; закрытие спрашивает.
    await type("30 6 * * 1", "/usr/bin/report --new");
    server.cron.jobs.push(server.cronJob("/from/terminal"));
    const beforeReread = reads();
    await until(() => reads() > beforeReread, "the list to be read by itself", 40000);
    await calm();
    check("cron: a refresh keeps what is typed in the form", page.value(at("form-command")) === "/usr/bin/report --new" && page.count(row("/from/terminal")) === 1);
    await page.click(at("cancel"));
    check("cron: closing asks about what was typed", page.text('[data-shell="confirm"]').includes("What you typed will be lost"), page.text('[data-shell="confirm"]'));
    await page.click('[data-shell="confirm-no"]');
    server.next.save_cron_job = () => { throw server.cronFailure("rejected", { detail: "bad minute" }); };
    await submitForm();
    check("cron: a refusal of the server keeps the form with its text and says why", page.value(at("form-command")) === "/usr/bin/report --new" && page.text(at("problem")).includes("did not accept the new crontab") && page.text(at("problem")).includes("bad minute"), page.text(at("problem")));
    server.next.save_cron_job = () => ({ status: "changed" });
    await submitForm();
    check("cron: 'crontab changed' keeps the form open for another try", page.value(at("form-command")) === "/usr/bin/report --new" && page.text(at("problem")).includes("you can save it again"), page.text(at("problem")));
    await submitForm();
    check("cron: the second try writes what was typed and chooses the new job", !formOpen() && lastSave().id === null && lastSave().schedule === "30 6 * * 1" && page.text(at("selected")) === "/usr/bin/report --new", page.text(at("selected")));

    // Правка задачи, которой уже нет: набранное добавляется новой.
    await page.dblclick(row("/usr/bin/backup --all"));
    check("cron: a double click opens the form of one's own job", page.value(at("form-command")) === "/usr/bin/backup --all" && page.value(at("form-schedule")) === "0 9 * * 1-5");
    await page.fill(at("form-command"), "/usr/bin/backup --fast");
    server.cron.jobs.shift();
    await submitForm();
    check("cron: a job that is gone is not overwritten, and the text stays", page.count(at("gone")) === 1 && page.value(at("form-command")) === "/usr/bin/backup --fast" && page.text(at("submit")).trim() === "Add as a new job", page.text(at("submit")));
    await submitForm();
    check("cron: it can be added as a new job", !formOpen() && lastSave().id === null && shown().includes("/usr/bin/backup --fast"), shown().join(" | "));

    // Связь прервалась во время записи, а запись прошла: второй такой задачи не появится.
    const cutOff = (input) => { server.cron.jobs.push(server.cronJob(input.command.trim(), input.schedule)); throw server.cronFailure("unknown", { detail: "socket closed" }); };
    await page.click(at("add"));
    await type("30 6 * * 1", "/usr/bin/once\n");
    check("cron: a line break after the command is not a second line", page.count(at("multiline")) === 0 && page.attr(at("submit"), "disabled") === null);
    server.next.save_cron_job = ({ input }) => cutOff(input);
    await submitForm();
    check("cron: a write cut off by the connection is found in the list", !formOpen() && page.text(at("selected")) === "/usr/bin/once" && shown().filter((name) => name === "/usr/bin/once").length === 1, page.text(at("problem")));

    // То же, но список сразу прочитать не удалось: повтор сначала смотрит, что на сервере.
    await page.click(at("add"));
    await type("30 6 * * 1", "/usr/bin/twice");
    server.next.save_cron_job = ({ input }) => cutOff(input);
    server.next.list_cron_jobs = () => { throw { kind: "message", message: "Remote command timed out" }; };
    await submitForm();
    check("cron: an unknown outcome keeps the form and claims nothing", formOpen() && page.text(at("problem")).includes("not known whether the crontab changed") && page.count(at("gone")) === 0, page.text(at("problem")));
    const sentOnce = server.argsOf("save_cron_job").length;
    await submitForm();
    check("cron: another try finds the job instead of writing it twice", !formOpen() && server.argsOf("save_cron_job").length === sentOnce && page.text(at("selected")) === "/usr/bin/twice", page.text(at("selected")));

    // Действия с задачей: выбор остаётся на ней, удаление спрашивает.
    await page.click(row("/opt/warm-up"));
    await page.click('[data-cron-action="disable"]');
    await calm();
    check("cron: a disabled job stays chosen and can be enabled", page.text(at("selected")) === "/opt/warm-up" && page.count('[data-cron-action="enable"]') === 1 && cell("/opt/warm-up", "run") === "disabled");
    const acts = server.argsOf("run_cron_action").length;
    await page.click('[data-cron-action="delete"]');
    check("cron: deleting asks and names the job", question().includes("/opt/warm-up") && question().includes("@reboot"), question());
    await page.click('[data-shell="confirm-no"]');
    check("cron: declining sends nothing", server.argsOf("run_cron_action").length === acts);
    await page.click('[data-cron-action="delete"]');
    await page.click('[data-shell="confirm-yes"]');
    await calm();
    check("cron: after agreeing the job is gone and nothing is chosen", page.count(row("/opt/warm-up")) === 0 && page.count(at("selection")) === 0);
    await page.click(row("/usr/bin/old"));
    server.next.run_cron_action = () => ({ status: "gone" });
    await page.click('[data-cron-action="enable"]');
    await calm();
    check("cron: a stale job is reported on the screen", page.text(at("notice")).includes("no longer on the server"), page.text(at("notice")));

    // Вторая вкладка: свой список, а итог действия, от которого ушли, назван с сервером.
    server.hold("run_cron_action");
    server.next.run_cron_action = () => ({ status: "changed" });
    await page.click(row("/usr/bin/old"));
    await page.click('[data-cron-action="enable"]');
    await page.click('[data-tab="s2"]');
    await page.click('[data-shell="connect"]');
    await until(() => page.count('[data-cron-server="s2"]') === 1, "the cron of the other server");
    await calm();
    check("cron: another server starts with its own search and choice", page.count('[data-cron-server="s2"]') === 1 && page.count(at("selection")) === 0 && page.count(at("notice")) === 0);
    server.release("run_cron_action");
    await calm();
    await page.click('[data-shell="operations"]');
    check("cron: an outcome that arrives after leaving is in the list of operations", page.texts("[data-result]").some((line) => line.includes("changed on the server") && line.includes("Test")) && page.count(at("notice")) === 0, page.texts("[data-result]").join(" | "));
    await page.click('[data-shell="close-operations"]');
    await page.click('[data-tab="s1"]');
    await calm();

    // На BusyBox процент — обычный знак.
    server.cron.program = "busybox";
    await refresh();
    check("cron: BusyBox does not cut the command at the percent sign", page.count(at("percent")) === 0);
    page.close();
  }

  /** «SSH-ключи»: пустит ли каждый ключ, помехи для всех, опасные удаления и форма. */
  async function keysScenarios() {
    const page = await openFrame("keys", '[data-shell="connect"]');
    const { fake: server } = page;
    const at = (name) => `[data-keys="${name}"]`;
    const row = (name) => `[data-keys-row="${name}"]`;
    const cell = (name, what) => page.text(`${row(name)} ${at(what)}`).replace(/\s+/g, " ").trim();
    const shown = () => page.texts(`[data-keys-row] ${at("name")} .text`);
    const calm = async () => { await until(() => server.busy() === 0, "the server to answer"); await pause(60); };
    const refresh = async () => { await page.click(at("refresh")); await calm(); };
    const title = () => page.text('[data-shell="confirm"] h2');
    const question = () => page.texts('[data-shell="confirm"] p').join(" ");
    const answer = async (agreed) => { await page.click(`[data-shell="confirm-${agreed ? "yes" : "no"}"]`); await calm(); };
    const pick = async (name) => { if (page.text(at("selected")) !== name) await page.click(row(name)); };
    const remove = async (name) => { await pick(name); await page.click(at("remove")); await until(() => page.count('[data-shell="confirm"]') === 1, "the question"); };
    const formOpen = () => page.count(at("form-text")) === 1;
    const type = async (value) => { await page.fill(at("form-text"), value); await calm(); };
    const submitForm = async () => { await page.click(at("submit")); await calm(); };
    const removals = () => server.argsOf("remove_authorized_key");
    const pristine = structuredClone(server.keySettings);

    // Прочитанные настройки сами перечитывают список: до проверки они придержаны.
    server.hold("read_key_settings");
    server.next.list_authorized_keys = () => { throw server.keyFailure("unreadable", { target: "/home/u/.ssh/authorized_keys", detail: "<b>permission</b> denied" }); };
    await page.click('[data-shell="connect"]');
    await until(() => page.count(at("failed")) === 1, "the failed first reading");
    check("keys: a file that cannot be read is not an empty one", page.text(at("failed")).includes("did not give the key file: /home/u/.ssh/authorized_keys") && page.text(at("failed")).includes("<b>permission</b>") && page.count(`${at("failed")} b`) === 0 && page.count(at("empty")) === 0, page.text(at("failed")));
    server.release("read_key_settings");
    await until(() => page.count(at("table")) === 1, "the list");
    await calm();

    // Список: порядок файла, вид, пустит ли.
    check("keys: every key is listed in the order of the file", shown().length === 8 && shown()[0] === "anna@laptop" && shown()[7].startsWith("SHA256:nX0h"), shown().join(" | "));
    const verdicts = ["anna@laptop", "backup@storage", "contractor", "office ca", "typo", "old rsa", "future"].map((name) => cell(name, "verdict")).join(" | ");
    check("keys: each says whether it lets its owner in", verdicts === "yes | one command only | expired | with a certificate | error in the options | too short | not known", verdicts);
    check("keys: the type is shown with its size", cell("backup@storage", "kind") === "RSA 3072" && cell("anna@laptop", "kind") === "Ed25519", cell("backup@storage", "kind"));
    check("keys: only the key of this connection is marked", page.count(at("own")) === 1 && page.count(`${row("anna@laptop")} ${at("own")}`) === 1);
    check("keys: lines that are not keys are counted", page.text(at("foot")).includes("2 more lines of the file are not keys"), page.text(at("foot")));
    check("keys: nothing is said when nothing is wrong", ["obstacle", "program", "settings-unknown", "settings-note", "own-unknown"].every((name) => page.count(at(name)) === 0));
    check("keys: the list is read again with the settings", server.argsOf("list_authorized_keys").at(-1).settings?.requiredRsaSize === 1024);
    await page.click(row("backup@storage"));
    check("keys: the limits are put into words and shown as written", ["only the command", "10.0.0.0/8", "/usr/bin/backup --all", "port forwarding are turned off"].every((part) => page.text(at("selection")).includes(part)) && page.text(at("options")) === 'restrict,command="/usr/bin/backup --all",from="10.0.0.0/8"', page.text(at("selection")));
    for (const [name, words] of [["contractor", "has expired"], ["office ca", "certificate authority"], ["typo", "space after a comma"], ["old rsa", "at least 2048 bits"], ["future", "does not know these options: brand-new"]]) {
      await page.click(row(name));
      check(`keys: the reason is explained: ${name}`, page.text(at("note")).includes(words), page.text(at("note")));
    }
    check("keys: the expiry time is shown", (await page.click(row("contractor")), page.text(at("facts")).includes("Jan 1, 2020") && page.text(at("facts")).includes("by the clock of the server")), page.text(at("facts")));
    await page.click(at("clear"));

    // Поиск сервер не спрашивает.
    const reads = server.argsOf("list_authorized_keys").length;
    await page.fill(at("search"), "rsa 3072");
    const found = shown().join();
    await page.fill(at("search"), "zzz");
    check("keys: a search looks at the type too, and an empty one names the query", found === "backup@storage" && page.text(at("empty")).includes("“zzz”") && server.argsOf("list_authorized_keys").length === reads, found);
    await page.fill(at("search"), "");

    // Помеха для всех ключей и настройки, которых не узнать.
    server.keyFacts.obstacle = { kind: "writable", path: "/home/u/.ssh" };
    await refresh();
    check("keys: an obstacle for every key is named above the list", page.text(at("obstacle")).includes("No key from this file works right now") && page.text(at("obstacle")).includes("/home/u/.ssh"), page.text(at("obstacle")));
    check("keys: then no key is said to let anyone in", cell("anna@laptop", "verdict") === "all keys are blocked" && cell("contractor", "verdict") === "expired", cell("anna@laptop", "verdict"));
    check("keys: keys can still be added and removed", page.attr(at("add"), "disabled") === null);
    server.keySettings = { status: "unknown", reason: "passwordMissing", detail: "" };
    await refresh();
    check("keys: a missing sudo password is named in the language of the app", page.text(at("settings-unknown")).includes("the connection has no sudo password") && !page.text(at("settings-unknown")).includes("Message of the server"), page.text(at("settings-unknown")));
    server.keySettings = { status: "unknown", reason: "needsRoot", detail: "sudo: a password is required" };
    await refresh();
    check("keys: settings that could not be read are called unknown", page.text(at("settings-unknown")).includes("Only root can see the sshd settings") && page.text(at("settings-unknown")).includes("sudo: a password"), page.text(at("settings-unknown")));
    server.keyFacts.obstacle = null;
    await refresh();
    check("keys: and no entry is promised", cell("anna@laptop", "verdict") === "should", cell("anna@laptop", "verdict"));
    server.keyFacts.obstacle = { kind: "writable", path: "/home/u/.ssh" };
    await refresh();
    check("keys: without them the obstacle is an assumption", page.text(at("obstacle")).includes("With the usual settings"), page.text(at("obstacle")));
    const asked = server.argsOf("read_key_settings").length;
    server.keySettings = structuredClone(pristine);
    server.keySettings.settings.keyAlone = false;
    server.keyFacts.obstacle = null;
    await page.click(at("settings-again"));
    await calm();
    check("keys: the settings are read again on request", server.argsOf("read_key_settings").length === asked + 1 && page.count(at("settings-unknown")) === 0 && page.count(at("obstacle")) === 0);
    check("keys: a second required method is told about", page.text(at("settings-note")).includes("one more method") && cell("anna@laptop", "verdict") === "a key is not enough", page.text(at("settings-note")));
    for (const [obstacle, words] of [[{ kind: "pubkeyOff" }, "PubkeyAuthentication no"], [{ kind: "otherFile", files: ["/etc/keys/%u"] }, "/etc/keys/%u"], [{ kind: "owner", path: "/home/u" }, "/home/u belongs neither"]]) {
      server.keyFacts.obstacle = obstacle;
      await refresh();
      check(`keys: the obstacle is named: ${obstacle.kind}`, page.text(at("obstacle")).includes(words) && page.count(at("open-folder")) === ("path" in obstacle ? 1 : 0), page.text(at("obstacle")));
    }
    server.keySettings = { status: "unknown", reason: "notOpenSsh", detail: "" };
    Object.assign(server.keyFacts, { obstacle: null, program: "dropbear" });
    await refresh();
    check("keys: for Dropbear it is said why there are no verdicts", page.text(at("program")).includes("Dropbear") && page.count(at("settings-unknown")) === 0, page.text(at("program")));
    Object.assign(server.keyFacts, { program: "openssh" });
    server.keySettings = structuredClone(pristine);
    await refresh();

    // Неудачное чтение показанного не стирает, а новый ключ виден сам.
    server.hold("read_key_settings");
    server.next.list_authorized_keys = () => { throw { kind: "message", message: "Remote command timed out" }; };
    await page.click(at("refresh"));
    await until(() => page.count(at("stale")) === 1, "the stale note");
    check("keys: a failed reading keeps the list", shown().length === 8 && page.text(at("stale")).includes("timed out"), page.text(at("stale")));
    server.release("read_key_settings");
    await calm();
    await refresh();

    // Удаление: свой ключ, отказ, вопрос шире списка.
    await remove("anna@laptop");
    check("keys: the key of the connection has its own question, and staying is the main answer", title().includes("key of this connection") && question().includes("The app itself signed in") && page.attr('[data-shell="confirm-no"]', "class").includes("primary"), `${title()} ${question()}`);
    await answer(false);
    check("keys: refusing sends nothing", removals().length === 0 && shown().length === 8);
    await remove("typo");
    check("keys: an ordinary key has an ordinary question", title() === "Remove the key?" && question().includes("typo") && page.attr('[data-shell="confirm-yes"]', "class").includes("primary"), title());
    await answer(true);
    check("keys: and is removed", shown().length === 7 && removals().at(-1).accepted.length === 0);
    // На сервере за это время остался один годный ключ.
    server.keys = server.keys.filter((key) => !["future", ""].includes(key.comment));
    server.keySettings.settings.password = false;
    await page.click(at("refresh"));
    await calm();
    server.keys = [...server.keys, server.key("temporary")];
    await refresh();
    server.keys = server.keys.filter((key) => key.comment !== "temporary");
    await remove("anna@laptop");
    check("keys: the list on screen still shows another way in", title().includes("key of this connection"), title());
    await answer(true);
    await until(() => title().includes("last key"), "the second question");
    check("keys: the server found more danger, and the question is asked again with it", question().includes("No key that allows an ordinary sign-in") && question().includes("may not sign in with a password") && question().includes("The app itself signed in"), question());
    check("keys: nothing was removed yet", server.keys.some((key) => key.comment === "anna@laptop"));
    await answer(false);
    check("keys: refusing the wider question keeps the key", server.keys.some((key) => key.comment === "anna@laptop") && removals().at(-1).accepted.join() === "own");
    server.next.remove_authorized_key = () => { throw server.keyFailure("noSpace", { detail: "write failed" }); };
    await remove("old rsa");
    await answer(true);
    check("keys: a refusal is named and says the keys are the same", page.text(at("notice")).includes("no space left") && page.text(at("notice")).includes("write failed"), page.text(at("notice")));
    await page.click(at("dismiss-notice"));

    server.keys.push(server.key("elsewhere", { sure: false, options: 'from="10.9.9.9"' }));
    await refresh();
    await remove("anna@laptop");
    check("keys: a key for other addresses does not replace the last sure one", title().includes("last key that is sure") && question().includes("limited to other addresses"), `${title()} ${question()}`);
    await answer(false);
    server.keys = server.keys.filter((key) => key.comment !== "elsewhere");
    await refresh();

    // Форма: проверка до отправки.
    await page.click(at("add"));
    check("keys: a new form starts clean and cannot be sent", formOpen() && page.value(at("form-text")) === "" && page.attr(at("submit"), "disabled") !== null);
    await type("ssh-ed25519 CUT carol");
    check("keys: a damaged key is named before it is sent", page.text(at("refusal")).includes("not copied whole") && page.attr(at("submit"), "disabled") !== null, page.text(at("refusal")));
    await type("ssh-rsa carol carol@phone");
    check("keys: the form shows what key it is", page.text(at("preview")).includes("carol@phone") && page.text(at("preview")).includes("SHA256:carol"), page.text(at("preview")));
    const calls = server.calls.length;
    await type("-----BEGIN OPENSSH PRIVATE KEY-----\nc2VjcmV0\n-----END OPENSSH PRIVATE KEY-----");
    check("keys: a private key is taken out of the field and never sent", page.value(at("form-text")) === "" && server.calls.length === calls && !JSON.stringify(server.calls).includes("c2VjcmV0"), page.value(at("form-text")));
    check("keys: and it is said what is needed instead", page.text(at("was-private")).includes(".pub") && !page.text(at("form")).includes("c2VjcmV0"), page.text(at("was-private")));

    // Отказ и перемена на сервере формы не закрывают, обновление списка — тоже.
    await type("ssh-ed25519 carol carol@phone");
    check("keys: the note about the private key goes with new text", page.count(at("was-private")) === 0);
    server.next.add_authorized_key = () => ({ status: "changed" });
    await submitForm();
    check("keys: a file changed on the server keeps the form and its text", formOpen() && page.value(at("form-text")) === "ssh-ed25519 carol carol@phone" && page.text(at("problem")).includes("Nothing was written"), page.text(at("problem")));
    server.next.add_authorized_key = () => { throw server.keyFailure("readOnly", { target: "/home/u/.ssh/authorized_keys", detail: "read-only file system" }); };
    await submitForm();
    check("keys: a refusal keeps them too", page.value(at("form-text")) === "ssh-ed25519 carol carol@phone" && page.text(at("problem")).includes("can be written: /home/u") && page.text(at("problem")).includes("read-only file system"), page.text(at("problem")));
    await page.click(at("cancel"));
    check("keys: closing asks about the text", title().includes("Close the form?"), title());
    await answer(false);
    server.next.add_authorized_key = () => { server.keys.push(server.key("carol@phone", { fingerprint: "SHA256:carol" })); throw server.keyFailure("unknown", { detail: "socket closed" }); };
    await submitForm();
    check("keys: a write cut off by the connection is looked up, not repeated", !formOpen() && page.text(at("selected")) === "carol@phone" && server.argsOf("add_authorized_key").length === 3, `${page.text(at("selected"))} ${server.argsOf("add_authorized_key").length}`);
    await page.click(at("add"));
    await type("ssh-ed25519 dora dora");
    await submitForm();
    check("keys: the key that was added is selected", !formOpen() && page.text(at("selected")) === "dora" && server.keys.at(-1).comment === "dora");

    // Две вкладки: у каждой свой поиск и своя помеха; папка открывается в «Файлах».
    await page.fill(at("search"), "dora");
    await page.click(tab("s2"));
    await until(() => page.count('[data-shell="connect"]') === 1 || page.count(at("table")) === 1, "the second server");
    if (page.count('[data-shell="connect"]')) await page.click('[data-shell="connect"]');
    await until(() => page.count('[data-keys-server="s2"]') === 1 && page.count(at("table")) === 1, "the keys of the second server");
    check("keys: the search and the choice stay with their server", page.value(at("search")) === "" && page.count(at("selection")) === 0);
    await page.click(tab("s1"));
    await until(() => page.count('[data-keys-server="s1"]') === 1, "the first server");
    check("keys: and are there on the way back", page.value(at("search")) === "dora" && shown().join() === "dora", page.value(at("search")));
    await page.fill(at("search"), "");
    server.keyFacts.obstacle = { kind: "writable", path: "/etc/nginx" };
    await refresh();
    await page.click(at("open-folder"));
    await until(() => page.count("[data-files-entry]") > 0, "the folder in Files");
    check("keys: the folder with the wrong rights opens in Files", server.argsOf("list_remote_folder").at(-1).request.path === "/etc", JSON.stringify(server.argsOf("list_remote_folder").at(-1)));
    page.close();
  }

  /** Раздел «Файрвол»: правила, сводка, форма, удаление, включение и чего экран не знает. */
  async function firewallScenarios() {
    const page = await openFrame("firewall", '[data-shell="connect"]');
    const { fake: server } = page;
    const at = (name) => `[data-firewall="${name}"]`;
    const row = (name) => `[data-firewall-row="${name}"]`;
    const cell = (name, what) => page.text(`${row(name)} ${at(what)}`).replace(/\s+/g, " ").trim();
    const note = (id) => page.text(`[data-firewall-note="${id}"]`);
    const shown = () => page.texts(`[data-firewall-row] ${at("name")} .text`);
    const said = () => page.text(at("notice"));
    const calm = async () => { await until(() => server.busy() === 0, "the server to answer"); await pause(60); };
    const refresh = async () => { await page.click(at("refresh")); await calm(); };
    const title = () => page.text('[data-shell="confirm"] h2');
    const question = () => page.texts('[data-shell="confirm"] p').join(" ");
    const asked = () => until(() => page.count('[data-shell="confirm"]') === 1, "the question");
    const answer = async (agreed) => { await page.click(`[data-shell="confirm-${agreed ? "yes" : "no"}"]`); await calm(); };
    const mainAnswer = () => page.attr('[data-shell="confirm"] .primary', "data-shell");
    const pick = async (name) => { if (page.text(at("selected")) !== name) await page.click(row(name)); };
    const remove = async (name) => { await pick(name); await page.click(at("remove")); await asked(); };
    const power = async () => { await page.click(at("power")); await asked(); };
    const formOpen = () => page.count(at("form-port")) === 1;
    const type = async (port, source = "") => { await page.fill(at("form-port"), port); await page.fill(at("form-source"), source); await calm(); };
    const submit = async () => { await page.click(at("submit")); await pause(60); };
    const added = () => server.argsOf("add_firewall_rule");
    const removed = () => server.argsOf("remove_firewall_rule");
    const sample = structuredClone(server.firewall.rules);

    // Первое чтение не удалось: это не «правил нет» и не «выключен».
    server.next.read_firewall = () => { throw { kind: "message", message: "<b>socket</b> closed" }; };
    await page.click('[data-shell="connect"]');
    await until(() => page.count(at("failed")) === 1, "the failed first reading");
    check("firewall: a failed reading is shown as it came and is not an empty list", page.text(at("failed")).includes("<b>socket</b>") && page.count(`${at("failed")} b`) === 0 && page.count(at("empty")) === 0 && page.count(at("status")) === 0, page.text(at("failed")));
    await page.click(at("retry"));
    await until(() => page.count(at("table")) === 1, "the rules");
    await calm();

    // Правила выключенного файрвола.
    check("firewall: the rules are shown while the firewall is off", shown().length === 6 && page.text(at("status")).includes("UFW is off"), shown().join(" | "));
    check("firewall: and it is said when they take effect", note("off").includes("once it is enabled"), note("off"));
    check("firewall: a rule is shown by its parts", [cell("5432", "action"), cell("5432", "source"), cell("5432", "protocol"), cell("5432", "direction")].join("|") === "Allow|10.0.0.0/8|TCP|incoming", cell("5432", "source"));
    check("firewall: a profile names its ports", shown()[2] === "WWW Full (80,443/tcp)" && cell("WWW Full (80,443/tcp)", "protocol") === "TCP", shown()[2]);
    const strange = "allow proto ah from 192.0.2.0/24";
    check("firewall: a rule the app does not understand is shown as written", shown()[4] === strange && cell(strange, "action") === "—", shown()[4]);
    check("firewall: only the rule for the SSH port is marked", page.count(at("ssh-badge")) === 1 && page.count(`${row("22")} ${at("ssh-badge")}`) === 1);
    check("firewall: the summary names what opens the SSH port", note("ssh").includes("port 22") && note("ssh").includes("allow 22/tcp"), note("ssh"));
    check("firewall: and what happens to ports without a rule", note("unlisted").includes("ports that no rule names are closed"), note("unlisted"));
    check("firewall: a server with Docker is warned about its ports", note("docker").includes("do not close the ports that containers publish"), note("docker"));
    check("firewall: it is said what the screen does not show", note("limits").includes("nftables or iptables"), note("limits"));
    await pick("25");
    check("firewall: a rule for outgoing connections is shown but not changed", page.count(at("remove")) === 0 && page.text(at("selection")).includes("only shows rules for outgoing"), page.text(at("selection")));
    await pick("5432");
    check("firewall: the chosen rule is written in full with its comment", page.text(at("facts")).includes("allow from 10.0.0.0/8 to any port 5432 proto tcp") && page.text(at("facts")).includes("database"), page.text(at("facts")));
    await page.click(at("clear"));

    // Поиск сервер не спрашивает.
    const reads = server.argsOf("read_firewall").length;
    await page.fill(at("search"), "10.0");
    const byAddress = shown().join();
    await page.fill(at("search"), "443");
    const byPort = shown().join();
    await page.fill(at("search"), "zzz");
    check("firewall: a search looks at ports and addresses, and an empty one names the query", byAddress === "5432" && byPort === "WWW Full (80,443/tcp)" && page.text(at("empty")).includes("“zzz”") && server.argsOf("read_firewall").length === reads, `${byAddress} ${byPort}`);
    await page.fill(at("search"), "");

    // Включение: план, отказ, согласие.
    server.firewall.sshPort = 2222;
    server.firewall.rules = [];
    await refresh();
    check("firewall: a missing rule for the SSH port is not a surprise while it is off", note("ssh").includes("The app adds such a rule") && page.text(at("empty")).includes("no rules"), note("ssh"));
    await power();
    check("firewall: enabling asks first", title() === "Enable UFW?", title());
    check("firewall: the plan names the port of the connection and the rule to add", question().includes("port 2222") && question().includes("ufw allow 2222/tcp"), question());
    check("firewall: the question warns that the agent may ask", question().includes("through the agent") && question().includes("answer at once"), question());
    check("firewall: the plan explains the rollback", question().includes("turned off") && question().includes("90 s"), question());
    await answer(false);
    check("firewall: declining changes nothing", server.argsOf("enable_firewall").length === 0 && !server.firewall.enabled && page.attr(at("power"), "disabled") === null);
    await power();
    server.hold("enable_firewall");
    await page.click('[data-shell="confirm-yes"]');
    await pause(60);
    check("firewall: nothing else can be started meanwhile", page.attr(at("power"), "disabled") !== null && page.attr(at("add"), "disabled") !== null);
    server.release("enable_firewall");
    await until(() => said() !== "", "the outcome");
    await calm();
    check("firewall: enabling sends the port the plan showed", server.argsOf("enable_firewall").at(-1).expectedSshPort === 2222, JSON.stringify(server.argsOf("enable_firewall").at(-1)));
    check("firewall: success is announced only after access was confirmed", said().includes("a new connection confirmed SSH access") && page.text(at("status")).includes("UFW is on"), said());

    // Выключение объясняет последствие правдиво.
    await power();
    check("firewall: disabling explains that ports become open and the rules stay", question().includes("stops closing the ports") && question().includes("rules are kept"), question());
    await answer(true);
    check("firewall: the firewall is off again", page.text(at("status")).includes("UFW is off") && server.argsOf("disable_firewall").length === 1, page.text(at("status")));

    // Порт взят из профиля: план говорит, что это предположение.
    server.next.firewall_enable_plan = () => ({ provider: "ufw", sshPort: 22, sshPortSource: "profile", ruleExists: true, ruleToAdd: null, rollbackSeconds: 90 });
    await power();
    check("firewall: a port taken from the profile is called so", question().includes("did not report the port") && question().includes("connection settings"), question());
    check("firewall: an existing rule is left as it is", question().includes("already a rule for this port") && !question().includes("ufw allow"), question());
    server.next.enable_firewall = () => ({ status: "rolledBack", reason: "connection timed out" });
    await answer(true);
    check("firewall: a rollback is reported with its reason", said().includes("turned off again") && said().includes("connection timed out") && page.text(at("status")).includes("UFW is off"), said());
    check("firewall: a rollback is not announced as success", !said().includes("confirmed SSH access") && page.attr(at("notice"), "role") === "alert");
    await power();
    server.next.enable_firewall = () => ({ status: "unverified", reason: "connection lost", rollbackSeconds: 90 });
    await answer(true);
    check("firewall: an unconfirmed result says when the server undoes it", said().includes("within 90 s") && said().includes("connection lost"), said());
    await power();
    server.next.enable_firewall = () => { throw server.firewallFailure("rejected", { detail: "ERROR: problem running ufw-init" }); };
    await answer(true);
    check("firewall: a failure to enable is named, with the answer of the firewall apart", said().includes("The firewall rejected the command") && said().includes("ufw-init"), said());
    await power();
    server.next.enable_firewall = () => { throw server.firewallFailure("sshPortChanged", { target: "2200" }); };
    await answer(true);
    check("firewall: a new SSH port is named", said().includes("is now 2200"), said());
    await power();
    server.next.enable_firewall = () => { server.firewall.enabled = true; return { status: "alreadyEnabled" }; };
    await answer(true);
    check("firewall: an already enabled firewall is not announced as confirmed", said().includes("already on") && !said().includes("confirmed"), said());

    // Форма: ошибка под своим полем, ничего не отправлено.
    server.firewall.sshPort = 22;
    server.firewall.rules = structuredClone(sample);
    await refresh();
    await page.click(at("add"));
    await type("70000", "somewhere");
    check("firewall: a wrong port and a wrong address are named under their fields", page.text(at("port-error")).includes("from 1 to 65535") && page.text(at("source-answer")).includes("neither an address nor a network"), `${page.text(at("port-error"))} ${page.text(at("source-answer"))}`);
    await submit();
    check("firewall: and nothing is sent", added().length === 0 && formOpen());
    await type("8443", "10.1.2.3/8");
    check("firewall: the network is shown as it will be written", page.text(at("port-error")) === "" && page.text(at("source-answer")).includes("10.0.0.0/8"), page.text(at("source-answer")));

    // Обновление и отказ сервера введённого не трогают.
    server.firewall.rules.push(server.rule("allow 3000/tcp"));
    await refresh();
    check("firewall: a rule added in the terminal appears, and the form keeps what was typed", shown().includes("3000") && page.value(at("form-port")) === "8443" && page.value(at("form-source")) === "10.1.2.3/8", shown().join());
    server.next.add_firewall_rule = () => { throw server.firewallFailure("rejected", { detail: "ERROR: Invalid syntax" }); };
    await submit();
    await calm();
    check("firewall: a refusal keeps the form and names the reason", formOpen() && page.value(at("form-port")) === "8443" && page.text(at("problem")).includes("rejected the command") && page.text(at("problem")).includes("Invalid syntax"), page.text(at("problem")));
    server.next.add_firewall_rule = () => { throw server.firewallFailure("passwordMissing"); };
    await submit();
    await calm();
    check("firewall: a missing sudo password is named", page.text(at("problem")).includes("no saved sudo password"), page.text(at("problem")));
    server.next.add_firewall_rule = () => { throw server.firewallFailure("notApplied"); };
    await submit();
    await calm();
    check("firewall: a rule that did not appear is not a success", formOpen() && page.text(at("problem")).includes("its rules did not change"), page.text(at("problem")));
    await page.click(at("cancel"));
    await asked();
    check("firewall: closing asks about the text", title() === "Close without saving?", title());
    await answer(false);
    await type("443");
    let before = added().length;
    await submit();
    await calm();
    check("firewall: an allow rule is sent without questions", !formOpen() && page.count('[data-shell="confirm"]') === 0 && added().length === before + 1 && added().at(-1).rule.effect === "allow" && added().at(-1).rule.source === null, JSON.stringify(added().at(-1)));
    check("firewall: the added rule is selected", page.text(at("selected")) === "443" && said().includes("The rule was added"), said());
    await page.click(at("add"));
    check("firewall: the form is empty again after its rule is added", page.value(at("form-port")) === "" && page.value(at("form-source")) === "");
    await type("443");
    await submit();
    await calm();
    check("firewall: a repeated rule is not called added", !formOpen() && said().includes("already there") && page.text(at("selected")) === "443", said());

    // Запрет: обычный — без второго вопроса, порт SSH — с отдельным согласием.
    await page.click(at("add"));
    await page.click(at("effect-deny"));
    check("firewall: the form says how a deny is checked", page.text(at("hints")).includes("the deny is undone"), page.text(at("hints")));
    check("firewall: the form warns that the agent may ask", page.text(at("hints")).includes("through the agent"), page.text(at("hints")));
    await type("8080", "203.0.113.0/24");
    server.next.add_firewall_rule = () => { throw server.connectionFailure("agentUnavailable", "s1", "/run/agent.sock: gone"); };
    await submit();
    await calm();
    check("firewall: without the agent the change does not start, and the reason is worded by the app", formOpen() && page.text(at("problem")).includes("The agent that keeps the key for “Test” is not available") && page.text(at("problem")).includes("/run/agent.sock: gone"), page.text(at("problem")));
    await submit();
    await calm();
    check("firewall: a deny for another port needs no second question and stands first", !formOpen() && added().at(-1).rule.source === "203.0.113.0/24" && shown()[0] === "8080", shown().join());
    await page.click(at("add"));
    await page.click(at("effect-deny"));
    await type("22");
    before = added().length;
    await submit();
    await asked();
    check("firewall: denying the SSH port asks and names the port", question().includes("connected through port 22") && page.text('[data-shell="confirm-yes"]').includes("Deny port 22"), question());
    check("firewall: the main button of this question is the refusal", mainAnswer() === "confirm-no", String(mainAnswer()));
    await answer(false);
    check("firewall: declining sends no consent and keeps the form", added().length === before + 1 && !added().at(-1).acceptSshRisk && formOpen() && page.value(at("form-port")) === "22" && server.firewall.rules.every((rule) => rule.id !== "deny 22/tcp"));
    await submit();
    await asked();
    server.next.add_firewall_rule = () => ({ status: "rolledBack", reason: "timed out" });
    await answer(true);
    check("firewall: a deny that cuts SSH off is undone, and the form says so", added().at(-1).acceptSshRisk === true && formOpen() && page.text(at("problem")).includes("The change was undone") && page.text(at("problem")).includes("timed out"), page.text(at("problem")));
    await page.click(at("cancel"));
    await answer(true);

    // Удаление.
    await remove("3000");
    check("firewall: removing a rule asks and explains the check", title() === "Remove the rule?" && question().includes("allow 3000/tcp") && question().includes("the rule comes back"), question());
    await answer(false);
    check("firewall: declining removes nothing", removed().length === 0 && shown().includes("3000"));
    await remove("3000");
    await answer(true);
    check("firewall: a plain rule is removed after one question", !shown().includes("3000") && removed().at(-1).id === "allow 3000/tcp" && removed().at(-1).acceptSshRisk === false && said().includes("was removed"), said());
    await remove("22");
    check("firewall: the only rule for SSH has a question of its own", title().includes("lets SSH in") && question().includes("Only this rule opens port 22") && mainAnswer() === "confirm-no", question());
    before = removed().length;
    await answer(false);
    check("firewall: without consent nothing is sent", removed().length === before);
    await remove("22");
    server.next.remove_firewall_rule = () => ({ status: "rolledBack", reason: "timed out" });
    await answer(true);
    check("firewall: a removal that cuts SSH off is undone", removed().at(-1).acceptSshRisk === true && said().includes("rules are as before") && shown().includes("22"), said());
    server.firewall.rules.push(server.rule("allow 22/udp", { id: "allow 22", protocol: "any", opensSsh: true }));
    await refresh();
    await page.click(`${row("22")} ${at("name")}`);
    await page.click(at("remove"));
    await asked();
    check("firewall: one of two rules for SSH needs no consent", question().includes("Port 22 of your SSH connection stays open") && mainAnswer() !== "confirm-no", question());
    await answer(false);
    await remove(strange);
    check("firewall: a rule the app does not understand needs the same consent as SSH", question().includes("does not know what this rule opens") && mainAnswer() === "confirm-no", question());
    await answer(false);
    await pick("9090");
    server.firewall.rules = server.firewall.rules.filter((rule) => rule.id !== "deny 9090/tcp");
    await remove("9090");
    await answer(true);
    check("firewall: a rule that is already gone is refused, and the list is new", said().includes("the list was out of date") && !shown().includes("9090"), said());

    // Неизвестное состояние и отсутствие файрвола.
    server.firewallGap = { status: "unknown", installed: ["ufw"], reason: "needsRoot", detail: "" };
    await refresh();
    check("firewall: without root the state is unknown, not off", page.text(at("unknown")).includes("UFW is installed, but its state is unknown") && page.text(at("unknown")).includes("no root rights") && page.count(at("status")) === 0, page.text(at("unknown")));
    check("firewall: and no action is offered", page.count(at("power")) === 0 && page.count(at("add")) === 0 && page.count(at("table")) === 0);
    const readsBefore = server.argsOf("read_firewall").length;
    await page.wake();
    check("firewall: a refused sudo is not asked again by itself", server.argsOf("read_firewall").length === readsBefore && page.text(at("unknown-again")).includes("press Refresh"), String(server.argsOf("read_firewall").length - readsBefore));
    server.firewallGap = { status: "unknown", installed: ["ufw"], reason: "failed", detail: "ERROR: problem running iptables" };
    await refresh();
    await page.wake();
    check("firewall: a failure of the firewall itself is tried again", server.argsOf("read_firewall").length === readsBefore + 2 && page.text(at("unknown")).includes("problem running iptables") && page.count(at("unknown-again")) === 0, String(server.argsOf("read_firewall").length - readsBefore));
    server.firewallGap = { status: "absent" };
    await refresh();
    check("firewall: a server without a firewall says so and offers nothing", page.text(at("absent")).includes("neither UFW nor firewalld") && page.count(at("power")) === 0 && page.count(at("add")) === 0, page.text(at("absent")));
    server.firewallGap = null;

    // firewalld: зоны, второй файрвол, правила до и после перезапуска.
    server.firewall = {
      provider: "firewalld", other: true, enabled: true, unlisted: "deny", zone: { name: "public", others: ["internal"] }, sshPort: 22,
      rules: [
        server.rule("service ssh", { protocol: "any", service: { name: "ssh", ports: ["22/tcp"] }, opensSsh: true }),
        server.rule("port 9090/tcp", { ports: "9090", scope: "runtime" }),
        server.rule("port 7000/tcp", { ports: "7000", scope: "permanent" }),
      ],
    };
    await refresh();
    check("firewall: the service that opens SSH is named", note("ssh").includes("opened by the service ssh"), note("ssh"));
    check("firewall: the second firewall and the other zones are named", note("other").includes("UFW is installed on this server too") && note("zones").includes("public") && note("zones").includes("internal"), note("zones"));
    check("firewall: rules until and after a restart are marked", cell("9090", "scope") === "until restart" && cell("7000", "scope") === "after restart", cell("9090", "scope"));
    await pick("9090");
    check("firewall: and it is explained what the mark means", page.text(at("selection")).includes("only until firewalld restarts"), page.text(at("selection")));
    await page.click(at("add"));
    await type("6000");
    server.next.add_firewall_rule = () => ({ status: "runtimeOnly", detail: "read-only file system" });
    await submit();
    await calm();
    check("firewall: a rule that was not written for good is not a plain success", said().includes("gone after firewalld restarts") && said().includes("read-only file system"), said());

    server.firewall.rules.push(server.rule("port 22/tcp", { ports: "22", opensSsh: true, scope: "runtime" }));
    await refresh();
    await remove("ssh (22/tcp)");
    check("firewall: the last permanent rule for SSH warns about the restart", title().includes("after a restart") && question().includes("After firewalld restarts, new connections fail") && mainAnswer() === "confirm-no", question());
    server.next.remove_firewall_rule = () => ({ status: "unread", detail: "socket closed" });
    await answer(true);
    check("firewall: a change that could not be read back is neither a success nor a refusal", removed().at(-1).acceptSshRisk === true && said().includes("could not be read after it") && said().includes("socket closed"), said());
    await remove("ssh (22/tcp)");
    server.next.remove_firewall_rule = () => { throw server.firewallFailure("rollbackPending"); };
    await answer(true);
    check("firewall: a change on top of one that may be undone is refused by name", said().includes("the server may still undo it"), said());
    server.firewall.rules.pop();
    await refresh();

    // Две вкладки: ответ одного сервера не показан под именем другого.
    await page.fill(at("search"), "ssh");
    server.hold("read_firewall");
    await page.click(at("refresh"));
    await page.click('[data-tab="s2"]');
    await until(() => page.count('[data-shell="connect"]') === 1, "the second server");
    server.release("read_firewall");
    await page.click('[data-shell="connect"]');
    await until(() => page.count('[data-firewall-server="s2"]') === 1 && page.count(at("table")) === 1, "the firewall of the second server");
    await calm();
    check("firewall: the search and the choice stay with their server", page.value(at("search")) === "" && page.count(at("selection")) === 0 && said() === "");
    await page.click('[data-tab="s1"]');
    await until(() => page.count('[data-firewall-server="s1"]') === 1, "the first server");
    check("firewall: and are there on the way back", page.value(at("search")) === "ssh" && shown().join() === "ssh (22/tcp)", shown().join());
    page.close();
  }

  /**
   * Пользователи и группы: слова о входе, создание, группы с потерей root,
   * блокировка, пароль, оболочка, удаление и чьи это данные.
   */
  async function usersScenarios() {
    const page = await openFrame("users", '[data-shell="connect"]');
    const { fake: server } = page;
    const at = (name) => `[data-users="${name}"]`;
    const row = (name) => `[data-users-row="${name}"]`;
    const cell = (name, what) => page.text(`${row(name)} ${at(what)}`).replace(/\s+/g, " ").trim();
    const shown = () => page.texts(`[data-users-row] ${at("name")} .text`);
    const said = () => page.text(at("notice"));
    const calm = async () => { await until(() => server.busy() === 0, "the server to answer"); await pause(60); };
    const refresh = async () => { await page.click(at("refresh")); await calm(); };
    const title = () => page.text('[data-shell="confirm"] h2');
    const question = () => page.texts('[data-shell="confirm"] p').join(" ");
    const asked = () => until(() => page.count('[data-shell="confirm"]') === 1, "the question");
    const answer = async (agreed) => { await page.click(`[data-shell="confirm-${agreed ? "yes" : "no"}"]`); await calm(); };
    const mainAnswer = () => page.attr('[data-shell="confirm"] .primary', "data-shell");
    const pick = async (name) => { if (page.text(at("selected")) !== name) await page.click(row(name)); };
    const act = async (name, action) => { await pick(name); await page.click(at(action)); await calm(); };
    const submit = async () => { await page.click(at("submit")); await pause(60); };
    const send = async () => { await submit(); await calm(); };
    const formOpen = () => page.count(at("form")) === 1;
    const errors = () => page.texts(at("field-error")).filter(Boolean).join(" | ");
    const notes = () => page.texts(at("note")).join(" ");
    const args = (command) => server.argsOf(command);
    const filter = (kind) => page.click(`[data-users-filter="${kind}"]`);
    const tab = (kind) => page.click(`[data-users-tab="${kind}"]`);
    const tick = (group) => page.click(`[data-users-group="${group}"]`);

    // Первое чтение не удалось: это не «пользователей нет».
    server.next.read_accounts = () => { throw { kind: "message", message: "<b>socket</b> closed" }; };
    await page.click('[data-shell="connect"]');
    await until(() => page.count(at("failed")) === 1, "the failed first reading");
    check("users: a failed reading is shown as it came and is not an empty list", page.text(at("failed")).includes("<b>socket</b>") && page.count(`${at("failed")} b`) === 0 && page.count(at("empty")) === 0, page.text(at("failed")));
    await page.click(at("retry"));
    await until(() => page.count(at("table")) === 1, "the users");
    await calm();

    // Кто показан и что сказано о входе.
    check("users: services are kept apart from people and root", shown().join() === "root,alice,bob,eve,netuser", shown().join());
    check("users: the user of the connection and a network user are marked", cell("alice", "you") === "you" && cell("netuser", "network") === "network");
    check("users: a closed password with a working key is not called locked", cell("bob", "login") === "Key only", cell("bob", "login"));
    check("users: a missing shell closes the account whatever the password", cell("eve", "login").includes("no such shell"), cell("eve", "login"));
    check("users: a missing record is not called a missing sign-in", cell("bob", "lastLogin") === "no record" && cell("eve", "lastLogin") === "no data", cell("bob", "lastLogin"));
    await pick("bob");
    check("users: the choice explains the state and the log", notes().includes("accepts this user's SSH key") && page.text('[data-users-fact="lastLogin"]').includes("without a terminal"), notes());
    await pick("alice");
    check("users: the own user cannot be locked or deleted, and it is said why", page.count(at("lock")) === 0 && page.count(at("remove")) === 0 && notes().includes("connected as this user"), notes());
    await pick("netuser");
    check("users: a network user keeps only its groups", page.count(at("open-groups")) === 1 && page.count(at("open-password")) === 0 && page.count(at("open-shell")) === 0 && page.count(at("lock")) === 0 && page.count(at("remove")) === 0 && notes().includes("LDAP"), notes());
    await filter("system");
    check("users: the filter shows the services", shown().join() === "www-data" && cell("www-data", "login") === "Closed by the shell", shown().join());
    await pick("www-data");
    check("users: a service may be locked but not deleted", page.count(at("lock")) === 1 && page.count(at("remove")) === 0 && notes().includes("package that created it"), notes());
    await filter("regular");
    const reads = args("read_accounts").length;
    await page.fill(at("search"), "docker");
    const byGroup = shown().join();
    await page.fill(at("search"), "zzz");
    check("users: a search looks at groups, names an empty query and asks the server nothing", byGroup === "bob" && page.text(at("empty")).includes("“zzz”") && args("read_accounts").length === reads, byGroup);
    await page.fill(at("search"), "");

    // Состояние входа неизвестно: список на месте, отвергнутый пароль сам не повторяется.
    server.loginsGap = { status: "unknown", reason: "passwordRejected", detail: "" };
    await refresh();
    check("users: without root the list stays and sign-in is unknown", shown().length === 5 && cell("bob", "login") === "Unknown" && page.text(at("gap")).includes("sudo did not accept"), page.text(at("gap")));
    const [listsBefore, loginsBefore] = [args("read_accounts").length, args("read_account_logins").length];
    await page.wake();
    await calm();
    check("users: a refused sudo is not asked again by itself, the list is", args("read_account_logins").length === loginsBefore && args("read_accounts").length === listsBefore + 1, `${args("read_account_logins").length - loginsBefore} ${args("read_accounts").length - listsBefore}`);
    server.loginsGap = null;
    await page.click(at("gap-again"));
    await calm();
    check("users: asking again brings the state back", page.count(at("gap")) === 0 && cell("bob", "login") === "Key only");

    // Создание: ошибка под своим полем, введённое на месте.
    await page.click(at("add"));
    check("users: an empty form cannot be sent", page.attr(at("submit"), "disabled") !== null);
    await page.fill(at("form-name"), "1bad");
    await page.fill(at("form-password"), "Secret-1x");
    await page.fill(at("form-repeat"), "Secret-2x");
    check("users: different passwords are noticed", errors().includes("do not match") && page.attr(at("submit"), "disabled") !== null, errors());
    await page.fill(at("form-repeat"), "Secret-1x");
    await send();
    check("users: a name that does not fit is named under its field and nothing is sent", errors().includes("“1bad” does not fit") && args("create_account").length === 0 && formOpen(), errors());
    await page.fill(at("form-name"), "bob");
    check("users: the reason goes away with the old text", errors() === "", errors());
    await send();
    check("users: a taken name keeps the form and the rest of it", errors().includes("bob is already taken") && page.value(at("form-password")) === "Secret-1x" && page.count(at("problem")) === 0, errors());
    await page.fill(at("form-name"), "carol");
    await page.fill(at("form-home"), "/srv");
    await send();
    check("users: an existing folder is refused under the folder field", errors().includes("/srv already exists") && page.value(at("form-name")) === "carol", errors());
    await page.fill(at("form-home"), "");
    await tick("docker");
    check("users: a group with full control is called so", page.text(at("power")).includes("docker"), page.text(at("power")));
    await page.click(at("cancel"));
    await asked();
    check("users: closing asks about the text", title() === "Close the form?", title());
    await answer(false);
    server.next.create_account = ({ input }) => { server.accounts.users.push(server.user(input.name, 1100, { supplementaryGroups: input.groups })); return { status: "createdPartly", missing: ["password"], detail: "BAD PASSWORD" }; };
    await send();
    const partly = args("create_account").at(-1).input;
    check("users: a partly created user is neither a success nor a failure", !formOpen() && said().includes("carol was created, but not everything") && said().includes("The password was not set") && said().includes("BAD PASSWORD"), said());
    check("users: what was typed was sent", partly.name === "carol" && partly.password === "Secret-1x" && partly.groups.join() === "docker" && partly.home === "", JSON.stringify({ ...partly, password: "…" }));
    check("users: the new user is chosen", page.text(at("selected")) === "carol");
    await page.click(at("add"));
    await page.fill(at("form-name"), "dan");
    await page.click(at("access-key"));
    check("users: sign-in by key only says what is still to do", page.count(at("form-password")) === 0 && page.text(at("key-hint")).includes("authorized_keys"), page.text(at("key-hint")));
    await send();
    check("users: such a user is created without a password", args("create_account").at(-1).input.password === null && said().includes("authorized_keys") && cell("dan", "login") === "Key only", said());

    // Группы: разница до записи, потеря root — отдельный вопрос.
    await act("bob", "open-groups");
    check("users: another account is not checked by a login, so the agent is not mentioned", page.count(at("groups-agent")) === 0);
    check("users: the group form opens with what is on the server", page.text(at("change")).includes("the same") && page.text(at("form")).includes("primary group bob") && page.count('[data-users-group="bob"]') === 0, page.text(at("change")));
    await tick("sudo");
    await tick("docker");
    check("users: the difference is shown before it is sent", page.text(at("change")).includes("To add: sudo") && page.text(at("change")).includes("To remove: docker") && page.text(at("power")).includes("sudo"), page.text(at("change")));
    server.accounts.users.find((user) => user.name === "bob").shell = "/bin/bash";
    await page.wake();
    await calm();
    check("users: a refresh does not touch the form", page.text(at("change")).includes("To add: sudo"), page.text(at("change")));
    server.next.change_account_groups = () => { throw server.accountFailure("changed", "bob"); };
    await send();
    check("users: a list that is out of date changes nothing and keeps the form", formOpen() && page.text(at("problem")).includes("no longer what the list showed"), page.text(at("problem")));
    await send();
    check("users: the shown groups are sent for comparison", !formOpen() && args("change_account_groups").at(-1).expected.join() === "docker" && args("change_account_groups").at(-1).groups.join() === "sudo" && said().includes("groups of bob were changed"), JSON.stringify(args("change_account_groups").at(-1)));
    await act("alice", "open-groups");
    check("users: before the own account changes it is said that the agent may ask", page.text(at("groups-agent")).includes("through the agent"), page.text(at("groups-agent")));
    await tick("ops");
    await submit();
    await asked();
    check("users: losing root asks again, names the group and offers to keep it", question().includes("ops") && question().includes("connected as alice") && mainAnswer() === "confirm-no", question());
    await answer(false);
    check("users: keeping access changes nothing and keeps the form", formOpen() && args("change_account_groups").at(-1).acceptAdminLoss === false && server.accounts.users.find((user) => user.name === "alice").supplementaryGroups.includes("ops"));
    await submit();
    await asked();
    server.next.change_account_groups = () => ({ status: "rolledBack", detail: "connection refused" });
    await answer(true);
    check("users: a change that shuts the app out is undone and said so", args("change_account_groups").at(-1).acceptAdminLoss === true && said().includes("alice is as before") && said().includes("connection refused"), said());

    // Блокировка, пароль, разблокировка.
    await act("bob", "lock");
    await asked();
    check("users: locking says what it closes and what it stops", question().includes("both the password and SSH keys") && question().includes("cron"), question());
    await answer(false);
    check("users: declining locks nobody", args("set_account_lock").length === 0);
    await act("bob", "lock");
    await asked();
    server.next.set_account_lock = () => ({ status: "passwordOnly" });
    await answer(true);
    check("users: a lock that leaves the key working is not a success", said().includes("Only sign-in by password is closed") && page.attr(at("notice"), "role") === "alert", said());
    await act("bob", "lock");
    await answer(true);
    check("users: a locked user is shown so", cell("bob", "login") === "Locked" && page.count(at("unlock")) === 1 && args("set_account_lock").at(-1).uid === 1001, cell("bob", "login"));
    await act("bob", "open-password");
    check("users: a new password does not promise to unlock", page.text(at("password-effect")).includes("stays closed"), page.text(at("password-effect")));
    await page.fill(at("form-password"), "Other-1x");
    await page.fill(at("form-repeat"), "Other-1x");
    await send();
    check("users: and the outcome says so", said().includes("still closed") && cell("bob", "login") === "Locked", said());
    server.next.set_account_lock = () => { server.logins.bob = { state: "keyOnly" }; return { status: "keyOnly" }; };
    await act("bob", "unlock");
    check("users: unlocking somebody without a password says only a key works", said().includes("only an SSH key lets them in") && page.count('[data-shell="confirm"]') === 0, said());
    server.logins.bob = { state: "keyOnly", passwordLocked: true };
    await refresh();
    await pick("bob");
    check("users: a closed password with a working key can be both unlocked and locked", page.count(at("unlock")) === 1 && page.count(at("lock")) === 1 && notes().includes("The password is locked"), notes());
    server.logins.bob = { state: "locked" };
    await refresh();
    await act("bob", "open-password");
    check("users: a password that opens a closed account says so", page.text(at("password-effect")).includes("A new password opens it"), page.text(at("password-effect")));
    await page.click(at("cancel"));
    server.logins.bob = { state: "keyOnly" };
    await refresh();
    await act("alice", "open-password");
    await page.fill(at("form-password"), "Other-1x");
    await page.fill(at("form-repeat"), "Other-1x");
    await submit();
    await asked();
    check("users: the own password is asked about", question().includes("server settings") && mainAnswer() === "confirm-no", question());
    await answer(true);
    check("users: and the saved one is recalled after it", args("set_account_password").at(-1).acceptOwnPassword === true && said().includes("Update it in the server settings"), said());
    check("users: no password is left on the page", !document.body.textContent.includes("Other-1x") && !page.text("body").includes("Other-1x"));

    // Оболочка.
    await act("bob", "open-shell");
    await page.fill(at("form-shell"), "/no/such");
    await send();
    check("users: a shell that is not there is refused under its field", formOpen() && errors().includes("no program /no/such") && page.value(at("form-shell")) === "/no/such", errors());
    await page.fill(at("form-shell"), "/bin/sh");
    await send();
    check("users: the shown shell is sent for comparison", !formOpen() && args("set_account_shell").at(-1).expected === "/bin/bash" && said().includes("shell of bob was changed"), JSON.stringify(args("set_account_shell").at(-1)));
    server.accounts.canChangeShell = false;
    await refresh();
    check("users: a server with nothing to change the shell with offers none", page.count(at("open-shell")) === 0 && notes().includes("neither usermod nor chsh"), notes());

    // Удаление: каталог — отдельное согласие.
    await act("bob", "remove");
    check("users: the deletion names the user, the UID and the folder", page.text(at("form")).includes("bob (UID 1001)") && page.text(at("form")).includes("/home/bob") && page.attr('[data-users="form"] .primary', "data-users") === "cancel", page.text(at("form")));
    check("users: erasing the folder is off until it is ticked", page.text(at("submit")) === "Delete user");
    await page.click(at("cancel"));
    check("users: closing deletes nothing", args("remove_account").length === 0 && !formOpen() && page.count('[data-shell="confirm"]') === 0);
    await act("bob", "remove");
    await page.click(at("erase-home"));
    check("users: the button says that the folder goes too", page.text(at("submit")).includes("erase the folder"), page.text(at("submit")));
    server.next.remove_account = () => { throw server.accountFailure("busy", "bob"); };
    await send();
    check("users: a user with running processes stays", formOpen() && page.text(at("problem")).includes("running processes"), page.text(at("problem")));
    server.next.remove_account = ({ name }) => { server.accounts.users = server.accounts.users.filter((user) => user.name !== name); return { status: "homeKept", path: "/home/bob", reason: "mounted", detail: "" }; };
    await send();
    check("users: a folder that stayed is named with the reason", args("remove_account").at(-1).eraseHome === true && args("remove_account").at(-1).uid === 1001 && said().includes("/home/bob stays") && said().includes("mounted") && !shown().includes("bob"), said());
    await act("eve", "remove");
    check("users: a folder of somebody else is not offered, and cron jobs are mentioned", page.count(at("erase-home")) === 0 && page.text(at("home-kept")).includes("does not belong to this user") && page.text(at("crontab")).includes("cron jobs stay"), page.text(at("home-kept")));
    await send();
    check("users: such a user is deleted without the folder", args("remove_account").at(-1).eraseHome === false && said().includes("eve was deleted"), said());

    // Группы сервера.
    await tab("groups");
    await filter("all");
    check("users: those whose primary group it is are members too", cell("users", "members") === "netuser", cell("users", "members"));
    await pick("users");
    check("users: a primary group is not offered for deletion", page.count(at("remove-group")) === 0 && notes().includes("primary group of: netuser"), notes());
    await act("docker", "remove-group");
    await asked();
    check("users: deleting a group names its members and that a package made it", question().includes("bob") && question().includes("a package usually creates it"), question());
    server.next.delete_account_group = () => { throw server.accountFailure("ownGroup", "docker"); };
    await answer(true);
    check("users: a refusal of the server is named", said().includes("Remove them from the group first") && shown().includes("docker"), said());
    await page.click(at("add"));
    await page.fill(at("form-name"), "ops");
    await send();
    check("users: a taken group name is named under its field", errors().includes("ops is already taken"), errors());
    await page.fill(at("form-name"), "crew");
    await send();
    check("users: a new group is chosen", page.text(at("selected")) === "crew" && said().includes("crew was created"), said());

    // Две вкладки: итог и данные одного сервера не показаны под именем другого.
    server.hold("delete_account_group");
    server.next.delete_account_group = () => ({ status: "unverified", detail: "connection reset" });
    await page.click(at("remove-group"));
    await asked();
    await page.click('[data-shell="confirm-yes"]');
    await pause(60);
    check("users: nothing else can be started meanwhile", page.attr(at("add"), "disabled") !== null && page.attr(at("remove-group"), "disabled") !== null);
    await page.click('[data-tab="s2"]');
    await until(() => page.count('[data-shell="connect"]') === 1, "the second server");
    server.release("delete_account_group");
    await page.click('[data-shell="connect"]');
    await until(() => page.count('[data-users-server="s2"]') === 1 && page.count(at("table")) === 1, "the users of the second server");
    await calm();
    check("users: the second server starts with users and says nothing about the first", page.attr('[data-users-tab="users"]', "aria-pressed") === "true" && page.count(at("selection")) === 0 && said() === "", said());
    if (page.count('[data-shell="operation-list"]') === 0) await page.click('[data-shell="operations"]');
    const elsewhere = page.texts("[data-result]").join(" ");
    check("users: the outcome of the first server is kept with its name", elsewhere.includes("not known how the change of crew ended"), elsewhere.slice(0, 80));
    page.close();
  }

  /**
   * Пакеты: списки и поиск, план до согласия, отказы, занятый сервер, работа,
   * которой приложение не дождалось, и чьи это данные.
   */
  async function packagesScenarios() {
    const page = await openFrame("packages", '[data-shell="connect"]');
    const { fake: server } = page;
    const at = (name) => `[data-packages="${name}"]`;
    const row = (name) => `[data-packages-row="${name}"]`;
    const cell = (name, what) => page.text(`${row(name)} ${at(what)}`).replace(/\s+/g, " ").trim();
    const shown = () => page.texts(`[data-packages-row] ${at("name")} .text`).join();
    const said = () => page.text(at("notice"));
    const calm = async () => { await until(() => server.busy() === 0, "the server to answer"); await pause(60); };
    const refresh = async () => { await page.click(at("refresh")); await calm(); };
    const tab = (kind) => page.click(`[data-packages-tab="${kind}"]`);
    const pick = async (name) => { if (page.text(at("selected")) !== name) await page.click(row(name)); await calm(); };
    const act = async (name, kind) => { await pick(name); await page.click(`[data-packages-change="${kind}"]`); await calm(); };
    const planOpen = () => page.count(at("plan")) === 1;
    const planned = (kind) => page.texts(`[data-packages-plan="${kind}"] .name`).join();
    const plan = () => page.text(at("plan")).replace(/\s+/g, " ");
    const mainAnswer = () => page.attr(`${at("plan")} .primary`, "data-packages");
    const accept = async () => { await page.click(at("accept")); await calm(); };
    const disabled = (name) => page.attr(at(name), "disabled") !== null;
    const args = (command) => server.argsOf(command);

    // Первое чтение не удалось: это не «пакетов нет».
    server.next.read_packages = () => { throw { kind: "message", message: "<b>socket</b> closed" }; };
    await page.click('[data-shell="connect"]');
    await until(() => page.count(at("failed")) === 1, "the failed first reading");
    check("packages: a failed reading is shown as it came and is not an empty list", page.text(at("failed")).includes("<b>socket</b>") && page.count(`${at("failed")} b`) === 0 && page.count(at("empty")) === 0, page.text(at("failed")));
    await page.click(at("retry"));
    await until(() => page.count(at("table")) === 1, "the packages");
    await calm();

    // Списки.
    check("packages: updates come first, security ones on top", shown() === "libssl3,curl,mysql-server,nginx" && cell("libssl3", "security") === "security", shown());
    check("packages: the summary counts the updates and dates the lists", page.text(at("headline")).includes("4 updates are available, security updates among them: 1") && page.text(at("headline")).includes("APT") && page.text(at("lists")).includes("2026"), page.text(at("headline")));
    check("packages: both versions are in the row", cell("curl", "version") === "1.0" && cell("curl", "upgrade") === "8.1");
    await tab("installed");
    check("packages: all installed packages are listed and the text of the server is not markup", shown().split(",").length === 7 && cell("bash", "description").includes("<b>of</b>") && page.count(`${row("bash")} b`) === 0, shown());
    const reads = args("read_packages").length;
    await page.fill(at("search"), "server web");
    const found = shown();
    await page.fill(at("search"), "zzz");
    check("packages: a search looks at descriptions, names an empty query and asks the server nothing", found === "nginx" && page.text(at("empty")).includes("“zzz”") && args("read_packages").length === reads, found);
    await page.fill(at("search"), "");

    // Поиск в репозиториях спрашивает сервер, но не на каждую букву.
    await tab("repositories");
    check("packages: the search in repositories says what to type", page.text(at("empty")).includes("two letters"), page.text(at("empty")));
    for (const text of ["n", "ng", "ngi"]) await page.fill(at("search"), text);
    await until(() => shown() !== "", "the found packages");
    check("packages: the server is asked once after the typing stops", args("search_packages").map(({ query }) => query).join() === "ngi" && shown() === "nginx,nginx-doc", JSON.stringify(args("search_packages")));
    check("packages: what is installed already is marked", cell("nginx", "installed") === "installed" && page.count(`${row("nginx-doc")} ${at("installed")}`) === 0);
    await page.fill(at("search"), "jq");
    await until(() => shown() === "jq", "the other package");
    await pick("jq");
    check("packages: the details come from the server and the site is plain text", page.text('[data-packages-fact="homepage"]') === "https://example.com/jq" && page.count(`${at("facts")} a`) === 0 && page.text('[data-packages-fact="description"]') === "All about jq", page.text(at("facts")));

    // С экрана ушли посреди поиска и чтения сведений: по возвращении то и
    // другое повторяется, а не выдаётся за «ничего не нашлось».
    server.hold("search_packages");
    server.hold("read_package");
    await page.fill(at("search"), "ngi");
    await page.click(at("clear"));
    await page.click(row("jq"));
    check("packages: a search that has not been answered is not an empty one", !page.text("#app").includes("Nothing matches"), page.text(at("empty")));
    await page.click('[data-section="overview"]');
    server.release("search_packages");
    server.release("read_package");
    await calm();
    await page.click('[data-section="packages"]');
    await until(() => shown() === "nginx,nginx-doc", "the repeated search");
    await calm();
    check("packages: leaving in the middle of a search does not lose it", args("search_packages").at(-1).query === "ngi" && page.text(at("empty")) === "", shown());
    await page.fill(at("search"), "jq");
    await until(() => shown() === "jq", "the package again");
    await calm();
    check("packages: the details are read again as well", page.text(at("selected")) === "jq" && page.count(at("details-reading")) === 0 && page.text('[data-packages-fact="description"]') === "All about jq", page.text(at("selection")));

    // Установка: план, согласие, исход.
    await act("jq", "install");
    check("packages: nothing is installed before the plan is agreed to", planOpen() && planned("installs") === "jq" && args("run_package_change").length === 0 && mainAnswer() === "accept", plan());
    check("packages: the plan says how much to download and that the work cannot be stopped", plan().includes("2 KB will be downloaded") && plan().includes("cannot be stopped"), plan());
    await page.click(at("decline"));
    check("packages: a refusal sends nothing", !planOpen() && args("run_package_change").length === 0);
    await act("jq", "install");
    await accept();
    check("packages: the package is installed once with the shown plan", args("run_package_change").length === 1 && args("run_package_change")[0].lines.join() === "jq null 1.0" && said().includes("jq is installed"), JSON.stringify(args("run_package_change")));

    // Удаление забирает других: об этом сказано, и главная кнопка — отказ.
    await tab("installed");
    await act("libssl3", "remove");
    check("packages: everyone who goes along is named", planned("removals") === "curl,libssl3,nginx" && page.count(at("others")) === 1 && page.texts('[data-packages-plan="removals"] .marked .name').join() === "curl,nginx", plan());
    check("packages: the main answer to such a plan is a refusal", mainAnswer() === "decline", mainAnswer());
    await page.click(at("decline"));
    await act("shop", "remove");
    check("packages: a removal that takes nobody else is an ordinary question", planned("removals") === "shop" && page.count(at("others")) === 0 && mainAnswer() === "accept", plan());
    await accept();
    check("packages: the removed package leaves the list and the choice", !shown().includes("shop") && page.count(at("selection")) === 0 && said().includes("shop is removed"), said());

    // Доступ к серверу.
    await act("openssh-server", "remove");
    check("packages: the SSH server is not removed and it is said why", !planOpen() && said().includes("openssh-server") && said().includes("the app refuses") && shown().includes("openssh-server"), said());
    await pick("mysql-server");
    check("packages: a held package offers no update and says who holds it", page.count('[data-packages-change="upgrade"]') === 0 && page.count('[data-packages-change="remove"]') === 1 && page.text(at("held-note")).includes("administrator"), page.text(at("held-note")));

    // План устарел, пока пользователь решал.
    await act("curl", "upgrade");
    check("packages: an update of one package shows both versions", planned("upgrades") === "curl" && plan().includes("1.0 → 8.1") && plan().includes("Settings you have edited will stay"), plan());
    server.packages.packages.find(({ name }) => name === "curl").upgrade.version = "8.2";
    await accept();
    await until(planOpen, "the new plan");
    check("packages: another plan stops the change and is asked about anew", page.count(at("plan-changed")) === 1 && plan().includes("1.0 → 8.2") && server.packages.packages.find(({ name }) => name === "curl").version === "1.0", plan());
    server.next.run_package_change = ({ change }) => { server.applyPlan(server.packagePlan(change)); return { status: "done", newSettings: ["/etc/curl/curlrc.dpkg-dist"] }; };
    await accept();
    check("packages: the new settings files are named", said().includes("curl is updated") && said().includes("/etc/curl/curlrc.dpkg-dist"), said());

    // Обновить всё; часть остаётся.
    await page.click(at("upgrade-all"));
    await calm();
    check("packages: an update of everything names what stays", planned("upgrades") === "libssl3,nginx" && page.text(at("staying")).includes("mysql-server (held)"), plan());
    server.next.run_package_change = () => ({ status: "partly", remaining: ["nginx"], detail: "dpkg: <i>error</i>", newSettings: [] });
    await accept();
    check("packages: an incomplete update is not called a success", page.attr(at("notice"), "role") === "alert" && said().includes("Left: nginx") && said().includes("<i>error</i>") && page.count(`${at("notice")} i`) === 0, said());

    // Прерванная установка.
    Object.assign(server.packages, { interrupted: true, unfinished: ["nginx"] });
    await refresh();
    check("packages: a cut installation is told and stops the update of everything", page.text(at("broken")).includes("cut short") && page.text(at("broken")).includes("nginx") && disabled("upgrade-all"), page.text(at("broken")));
    await page.click(at("finish"));
    await calm();
    check("packages: it is finished only after a question", planOpen() && plan().includes("Nothing will be removed") && args("run_package_change").at(-1).change.kind === "upgradeAll", plan());
    await accept();
    check("packages: and the warning goes away", page.count(at("broken")) === 0 && said().includes("installation is finished"), said());

    // Занят ли менеджер, не видно: сломанное названо, но не объявлено брошенным.
    Object.assign(server.packages, { work: { status: "unknown" }, unfinished: ["nginx"] });
    await refresh();
    check("packages: a cut installation may still be going on when nobody can tell", page.text(at("broken")).includes("or is still going on") && page.text(at("broken")).includes("nginx") && page.count(at("work")) === 1, page.text(at("broken")));
    Object.assign(server.packages, { work: { status: "idle" }, manager: "apk" });
    const { version: kept } = server.packages.packages.find(({ name }) => name === "nginx");
    server.next.plan_package_change = () => ({ installs: [], upgrades: [{ name: "nginx", from: kept, to: kept, security: null }], removals: [], staying: [], approximate: false, accessUnknown: false, downloadBytes: null, lines: ["again"] });
    server.next.run_package_change = () => { server.packages.unfinished = []; return { status: "done", newSettings: [] }; };
    await refresh();
    await page.click(at("finish"));
    await calm();
    check("packages: a package installed again is not called an update", planned("reinstalls") === "nginx" && planned("upgrades") === "" && !plan().includes("→"), plan());
    await accept();
    check("packages: what apk does not repeat is told", said().includes("does not repeat") && said().includes("nginx") && !said().includes("is finished"), said());
    server.packages.manager = "apt";

    // Занятый сервер, репозитории и перезагрузка.
    server.packages.work = { status: "busy", program: "unattended-upgr" };
    server.packages.reboot = { state: "needed", running: "6.1.0-9-amd64", reason: { kind: "flag", packages: ["libc6"] } };
    await refresh();
    await tab("installed");
    await pick("nginx");
    check("packages: who works with packages is named and changes wait", page.text(at("work")).includes("unattended-upgr") && disabled("upgrade-all") && disabled("refresh-lists") && page.attr('[data-packages-change="remove"]', "disabled") !== null, page.text(at("work")));
    check("packages: a needed reboot is told with who asks for it", page.text(at("reboot")).includes("reboot is needed") && page.text(at("reboot")).includes("libc6") && page.count(at("to-maintenance")) === 1, page.text(at("reboot")));
    server.packages.work = { status: "idle" };
    Object.assign(server.packages, { upgradesKnown: false, listsUpdatedAt: null, packages: server.packages.packages.map((item) => ({ ...item, upgrade: null })) });
    await refresh();
    await tab("upgrades");
    check("packages: unknown updates are not called no updates", page.text(at("headline")).includes("not known") && page.text(at("empty")).includes("did not say") && page.text(at("lists")).includes("never"), `${page.text(at("headline"))} ${page.text(at("empty"))}`);
    server.next.refresh_package_lists = () => ({ complete: false, detail: "E: 127.0.0.1:9 unreachable" });
    await page.click(at("refresh-lists"));
    await calm();
    check("packages: a partial refresh of the lists is not a success", page.attr(at("notice"), "role") === "alert" && said().includes("Not all repository lists") && said().includes("127.0.0.1:9"), said());
    await page.click(at("refresh-lists"));
    await calm();
    check("packages: a full one is", page.text(at("headline")).includes("No updates") && said().includes("lists are refreshed"), said());

    // Приложение не дождалось: исход узнаётся, когда сервер освободится.
    await tab("repositories");
    await page.fill(at("search"), "exim");
    await until(() => shown() === "exim4", "the mail server");
    await act("exim4", "install");
    server.next.run_package_change = () => { server.packages.work = { status: "busy", program: "apt-get" }; return { status: "continues" }; };
    await accept();
    check("packages: work that goes on without the app is not called a failure", page.text(at("work")).includes("Installing exim4: the server is still working") && said() === "" && disabled("refresh-lists"), `${page.text(at("work"))} ${said()}`);
    server.packages.work = { status: "idle" };
    server.applyPlan(server.packagePlan({ kind: "install", name: "exim4" }));
    await refresh();
    check("packages: its outcome is told when the server is free", page.count(at("work")) === 0 && said().includes("exim4 is installed") && args("run_package_change").filter(({ change }) => change.name === "exim4").length === 1, said());

    // Две вкладки: исход одного сервера не показан под именем другого.
    await tab("installed");
    await act("nginx", "remove");
    server.hold("run_package_change");
    server.next.run_package_change = () => ({ status: "unknown", detail: "connection reset" });
    await page.click(at("accept"));
    await pause(60);
    check("packages: nothing else can be started meanwhile", disabled("refresh-lists") && page.attr('[data-packages-change="remove"]', "disabled") !== null);
    await page.click('[data-tab="s2"]');
    await until(() => page.count('[data-shell="connect"]') === 1, "the second server");
    server.release("run_package_change");
    await page.click('[data-shell="connect"]');
    await until(() => page.count('[data-packages-server="s2"]') === 1 && page.count(at("headline")) === 1, "the packages of the second server");
    await calm();
    check("packages: the second server starts afresh and says nothing about the first", page.attr('[data-packages-tab="upgrades"]', "aria-pressed") === "true" && page.count(at("selection")) === 0 && said() === "", said());
    if (page.count('[data-shell="operation-list"]') === 0) await page.click('[data-shell="operations"]');
    const elsewhere = page.texts("[data-result]").join(" ");
    check("packages: the outcome of the first server is kept with its name", elsewhere.includes("Removing nginx: the outcome is unknown"), elsewhere.slice(0, 120));
    page.close();
  }

  /**
   * Порты и соединения: слова об адресах, чей порт, программы без root и с ним,
   * клиенты, переходы, закрывшийся порт и чьи это данные.
   */
  async function socketsScenarios() {
    const page = await openFrame("sockets", '[data-shell="connect"]');
    const { fake: server } = page;
    const at = (name) => `[data-sockets="${name}"]`;
    const row = (port) => `[data-sockets-row="${port}"]`;
    const cell = (port, what) => page.text(`${row(port)} ${at(what)}`).replace(/\s+/g, " ").trim();
    const fact = (name) => page.text(`[data-sockets-fact="${name}"]`);
    const shown = () => page.texts(`[data-sockets-row] ${at("name")} .text`).join();
    const calm = async () => { await until(() => server.busy() === 0, "the server to answer"); await pause(60); };
    const refresh = async () => { await page.click(at("refresh")); await calm(); };
    const pick = async (port) => { if (page.text(at("selected")) !== port) await page.click(row(port)); };
    const asks = () => server.argsOf("read_socket_owners").length;
    const socketRemoved = (port) => { server.sockets.listeners = server.sockets.listeners.filter((listener) => listener.port !== port); };

    // Первое чтение не удалось: это не «портов нет».
    server.next.read_sockets = () => { throw { kind: "message", message: "<b>socket</b> closed" }; };
    await page.click('[data-shell="connect"]');
    await until(() => page.count(at("failed")) === 1, "the failed first reading");
    check("sockets: a failed reading is shown as it came and is not an empty list", page.text(at("failed")).includes("<b>socket</b>") && page.count(`${at("failed")} b`) === 0 && page.count(at("empty")) === 0, page.text(at("failed")));
    server.hold("read_socket_owners");
    await page.click(at("retry"));
    await until(() => page.count(at("table")) === 1, "the ports");
    await pause(60);
    check("sockets: the ports are shown before the programs are known", cell("80 TCP", "program") === "nginx.service" && cell("5432 TCP", "program") === "reading…", cell("5432 TCP", "program"));
    server.release("read_socket_owners");
    await calm();

    // Кто ждёт и на каких адресах.
    check("sockets: a port on two addresses is one row and nothing is lost", shown() === "22 TCP,80 TCP,5432 TCP,5353 UDP,7777 TCP,8080 TCP,9000 TCP", shown());
    check("sockets: the summary counts the ports and mentions the firewall", page.text(at("headline")).includes("7 ports are open") && page.text(at("headline")).includes("6 wait not only") && page.text(at("firewall-note")).includes("firewall"), page.text(at("headline")));
    check("sockets: both directions are counted in full", page.text(at("totals")).includes("1,202 to the server, 7 from it"), page.text(at("totals")));
    check("sockets: the addresses are told in words", cell("22 TCP", "scope") === "All addresses" && cell("80 TCP", "scope") === "All IPv4 addresses" && cell("5432 TCP", "scope") === "Only the server itself", cell("80 TCP", "scope"));
    check("sockets: what is not known about IPv4 is not denied", cell("7777 TCP", "scope") === "All IPv6 addresses, perhaps IPv4 too", cell("7777 TCP", "scope"));
    const long = "fd12:3456:789a:bcde:f012:3456:789a:bcde";
    check("sockets: a long address is whole", cell("9000 TCP", "scope") === long, cell("9000 TCP", "scope"));
    check("sockets: a strange program name is plain text", cell("9000 TCP", "program") === '<b>my</b> "odd) app' && page.count(`${row("9000 TCP")} b`) === 0, cell("9000 TCP", "program"));
    check("sockets: the port of the app and the port of a container are marked", page.count(`${row("22 TCP")} ${at("own")}`) === 1 && page.count(at("own")) === 1 && page.count(`${row("8080 TCP")} ${at("container")}`) === 1);
    check("sockets: a program the server did not name is not left empty", cell("5353 UDP", "program") === "the server did not say" && cell("5353 UDP", "owner") === "110", cell("5353 UDP", "program"));

    // Сведения о порте.
    await pick("80 TCP");
    check("sockets: the details name the program, its processes and the unit", fact("program").includes("nginx (3 processes)") && fact("unit") === "nginx.service", fact("program"));
    check("sockets: the connections are complete and the closing ones are apart", fact("connections") === "1,200 active, 3 opening; from 300 addresses", fact("connections"));
    check("sockets: the busiest address is first and the rest is counted", page.attr("[data-sockets-peer]", "data-sockets-peer") === "198.51.100.20" && page.text(at("rest")).startsWith("403 more"), page.text(at("rest")));
    await pick("22 TCP");
    check("sockets: the port of the app says so", page.text(at("own-note")).includes("connected through this port") && fact("addresses") === "0.0.0.0, ::" && fact("connections").includes("1 closing"), fact("connections"));
    await pick("7777 TCP");
    check("sockets: a socket of systemd is not called a service", fact("unit").includes("late.socket: systemd waits") && page.count(at("open-service")) === 0, fact("unit"));
    await pick("5432 TCP");
    check("sockets: a port of the server itself is told so", fact("scope").includes("cannot be reached from the network") && fact("connections") === "none", fact("scope"));

    // Поиск и отбор сервер не спрашивают.
    const reads = server.argsOf("read_sockets").length;
    await page.fill(at("search"), "80");
    check("sockets: the exact port comes first", shown() === "80 TCP,8080 TCP", shown());
    await page.fill(at("search"), "zzz");
    check("sockets: an empty search names what was asked", page.text(at("empty")).includes("“zzz”"), page.text(at("empty")));
    await page.fill(at("search"), "");
    await page.click(at("wide-only"));
    check("sockets: the ports of the server itself can be left out", !shown().includes("5432") && shown().split(",").length === 6 && server.argsOf("read_sockets").length === reads, shown());
    await page.click(at("wide-only"));

    // Исходящие — отдельным списком.
    await page.click('[data-sockets-tab="outgoing"]');
    check("sockets: outgoing connections are apart, with what is not listed", page.texts("[data-sockets-peer] code").join() === "10.0.0.3:5432,[fd00::53]:53" && page.text(at("rest")).startsWith("2 more"), page.text(at("rest")));
    await page.fill(at("search"), ":53");
    check("sockets: the search of the other list is its own", page.texts("[data-sockets-peer] code").join() === "[fd00::53]:53", page.texts("[data-sockets-peer] code").join());
    await page.click('[data-sockets-tab="ports"]');
    check("sockets: and does not touch the ports", page.value(at("search")) === "" && shown().split(",").length === 7, shown());

    // Root спрашивается о новом порте, а не каждый раз; закрывшийся порт назван.
    const before = asks();
    await page.wake();
    await calm();
    await page.wake();
    await calm();
    check("sockets: root is not asked again while the ports are the same", asks() === before && server.argsOf("read_sockets").length > reads, `${asks() - before}`);
    server.sockets.listeners.push(server.listener("0.0.0.0", 8000));
    server.socketOwners.programs.push({ socket: "tcp 0.0.0.0 8000", name: "python3", pids: [900], unit: null, container: null });
    await page.wake();
    await until(() => cell("8000 TCP", "program") === "python3", "the program of the new port");
    check("sockets: a new port appears by itself with its program", asks() === before + 1, `${asks() - before}`);
    await pick("8000 TCP");
    socketRemoved(8000);
    await page.wake();
    await until(() => page.count(at("closed")) === 1, "the closed port");
    check("sockets: a port that closed is called closed and shows no old connections", page.text(at("closed")).includes("Port 8000 TCP is no longer open") && page.count(at("selection")) === 0, page.text(at("closed")));
    await page.click(at("clear"));

    // Сбой обновления: показанное остаётся.
    server.next.read_sockets = () => { throw { kind: "message", message: "timed out" }; };
    await refresh();
    check("sockets: a failed refresh keeps the ports and says when they were read", page.count(at("stale")) === 1 && shown().split(",").length === 7, page.text(at("stale")));

    // Отказ sudo: порты на месте, причина названа, сам не повторяется.
    server.socketOwners = { status: "unknown", reason: "passwordRejected", detail: "" };
    await refresh();
    check("sockets: without root the ports stay and the reason is told", page.text(at("gap")).includes("sudo did not accept") && cell("5432 TCP", "program") === "only root can see it" && cell("80 TCP", "program") === "nginx.service", page.text(at("gap")));
    const refused = asks();
    server.socketOwners = { status: "read", programs: [] };
    server.next.read_socket_owners = () => { throw { kind: "message", message: "broken pipe" }; };
    await page.click(at("gap-again"));
    await calm();
    check("sockets: a failed reading is not called a lack of rights", page.text(at("gap")).includes("broken pipe") && cell("5432 TCP", "program") === "not read", cell("5432 TCP", "program"));
    server.sockets.listeners.push(server.listener("0.0.0.0", 8001));
    await page.wake();
    await calm();
    check("sockets: a sudo that did not work is not repeated by itself", asks() === refused + 1 && shown().includes("8001"), `${asks() - refused}`);
    server.sockets.listeners.at(-1).unit = { name: "web.service", user: true };
    server.socketOwners = { status: "read", programs: [{ socket: "tcp 0.0.0.0 8001", name: "python3", pids: [901], unit: null, container: null }] };
    await page.click(at("gap-again"));
    await calm();
    check("sockets: the user can ask again", page.count(at("gap")) === 0 && cell("8001 TCP", "program") === "python3", cell("8001 TCP", "program"));

    await refresh();
    await pick("8001 TCP");
    check("sockets: a service of a user is not looked for among the services of the system", fact("unit").includes("web.service: a service of the user") && page.count(at("open-service")) === 0, fact("unit"));

    // Переходы: контейнер по порту, служба по имени, файрвол.
    await pick("8080 TCP");
    check("sockets: the port of a container says where it leads", fact("container") === "Docker, port 80 inside the container", fact("container"));
    await page.click(at("open-container"));
    await until(() => page.count("[data-containers-row]") > 0, "the containers");
    await calm();
    check("sockets: the container of the port is found by the port", page.count("[data-containers-row]") === 1 && page.text("[data-containers-row]").includes("shop-web-1"), String(page.count("[data-containers-row]")));
    await page.click('[data-section="sockets"]');
    await calm();
    await pick("80 TCP");
    await page.click(at("open-service"));
    await until(() => page.count('[data-section="services"][aria-selected=true]') === 1, "the services");
    await calm();
    check("sockets: the service is opened by its name", page.value('[data-services="search"]') === "nginx.service", page.value('[data-services="search"]'));
    await page.click('[data-section="sockets"]');
    await calm();
    await page.click(at("open-firewall"));
    check("sockets: the firewall is one step away", page.count('[data-section="firewall"][aria-selected=true]') === 1);
    await page.click('[data-section="sockets"]');
    await calm();
    check("sockets: the choice is kept on return", page.text(at("selected")) === "80 TCP", page.text(at("selected")));

    // Две вкладки: опоздавший ответ одного сервера не показан под именем другого.
    server.hold("read_sockets");
    server.next.read_sockets = () => ({ ...structuredClone(server.sockets), listeners: [server.listener("0.0.0.0", 6666)] });
    await page.click(at("refresh"));
    await page.click('[data-tab="s2"]');
    await until(() => page.count('[data-shell="connect"]') === 1, "the second server");
    server.release("read_sockets");
    await page.click('[data-shell="connect"]');
    await until(() => page.count('[data-sockets-server="s2"]') === 1 && page.count(at("table")) === 1, "the ports of the second server");
    await calm();
    check("sockets: the second server starts afresh and shows only its own ports", !shown().includes("6666") && page.count(at("selection")) === 0 && page.value(at("search")) === "", shown());
    page.close();
  }

  /**
   * Туннели: состояние словами, причина сбоя, форма и её отказы, согласие на
   * открытый порт, переход из портов, вопрос при закрытии вкладки и падение
   * туннеля, пока экран не виден.
   */
  async function tunnelsScenarios() {
    const page = await openFrame("tunnels", '[data-shell="connect"]');
    const { fake: server } = page;
    const at = (name) => `[data-tunnels="${name}"]`;
    const field = (name) => `[data-tunnels-field="${name}"]`;
    const nameOf = { t1: "Database", t2: "<b>Proxy</b>", t3: "Preview" };
    const row = (id) => `[data-tunnels-row="${nameOf[id]}"]`;
    const fact = (name) => page.text(`[data-tunnels-fact="${name}"]`).replace(/\s+/g, " ").trim();
    const names = () => page.texts("[data-tunnels-row] [data-tunnels=name]").join();
    const calm = async () => { await until(() => server.busy() === 0, "the backend to answer"); await pause(60); };
    const pick = async (id) => { if (page.text(at("selected")) !== nameOf[id]) await page.click(row(id)); };
    const sent = (command) => server.argsOf(command).length;
    const yes = () => page.click('[data-shell="confirm-yes"]');
    const no = () => page.click('[data-shell="confirm-no"]');

    // Список из базы не прочитан: это не «туннелей нет».
    server.next.get_tunnels = () => { throw { kind: "message", message: "<b>database</b> is locked" }; };
    await page.click('[data-shell="connect"]');
    await until(() => page.count(at("failed")) === 1, "the failed first reading");
    check("tunnels: a failed reading is shown as it came and is not an empty list", page.text(at("failed")).includes("<b>database</b>") && page.count(at("none")) === 0, page.text(at("failed")));
    await page.click(at("retry"));
    await until(() => page.count(row("t1")) === 1, "the tunnels");
    await calm();
    check("tunnels: a name is plain text and every tunnel is stopped", page.text(row("t2")).includes("<b>Proxy</b>") && page.count(`${row("t2")} b`) === 0 && [..."123"].every((id) => page.text(row(`t${id}`)).includes("stopped")), page.text(row("t2")));
    check("tunnels: the way of each tunnel is seen in the list", page.text(row("t1")).includes("localhost:5432 → 127.0.0.1:5432") && page.text(row("t2")).includes("wherever the program asks"), page.text(row("t1")));

    // Запуск: ход виден, готовность не раньше ответа.
    await pick("t1");
    check("tunnels: the address for programs is given", fact("use").startsWith("localhost:5432"), fact("use"));
    server.hold("start_tunnel");
    await page.click(at("start"));
    server.setTunnel("t1", { status: "starting" });
    await pause(60);
    check("tunnels: a tunnel that starts is not called running", page.text(row("t1")).includes("starting") && page.count(at("stop")) === 1, page.text(row("t1")));
    server.release("start_tunnel");
    await calm();
    check("tunnels: a running tunnel says since when", fact("state").startsWith("running, since") && fact("connections") === "0", fact("state"));
    server.setTunnel("t1", server.runningTunnel({ connections: 3, lastRefusal: { at: 1798200060000, target: "127.0.0.1:5432", reason: "unreachable", detail: "" } }));
    await pause(60);
    check("tunnels: a closed target is told while the tunnel runs", fact("connections") === "3" && fact("refusal").includes("could not connect to 127.0.0.1:5432"), fact("refusal"));
    server.setTunnel("t1", { status: "reconnecting", failure: server.tunnelFailure("lost"), retryAt: 1798200090000 });
    await pause(60);
    check("tunnels: a lost connection is not called running and names the next attempt", fact("state").includes("reconnecting, next attempt at") && fact("state").includes("is lost"), fact("state"));
    server.setTunnel("t1", server.runningTunnel());

    // Причина сбоя остаётся на виду; обратный туннель говорит, где слушает.
    server.tunnelOutcomes.Preview = { status: "failed", failure: server.tunnelFailure("remoteRefused", { target: "0.0.0.0:8080", detail: "" }) };
    await pick("t3");
    check("tunnels: a tunnel on the server has no address for programs here", page.count('[data-tunnels-fact="use"]') === 0 && page.count(at("open")) === 1);
    await page.click(at("start"));
    await calm();
    check("tunnels: the refusal of the server is told where the tunnel is", fact("state").includes("not working") && fact("state").includes("refused to listen on 0.0.0.0:8080") && page.count(at("start")) === 1, fact("state"));
    server.tunnelOutcomes.Preview = server.runningTunnel({ listens: ["127.0.0.1"], narrowed: true });
    await page.click(at("start"));
    await calm();
    check("tunnels: a port narrower than asked is not called open", fact("place").includes("only the server itself") && fact("place").includes("GatewayPorts") && page.count(at("open")) === 0, fact("place"));
    server.setTunnel("t3", server.runningTunnel());
    await pause(60);
    check("tunnels: what is not known about the addresses is told so", fact("place").includes("could not be found out"), fact("place"));

    // Поиск.
    await page.fill(at("search"), "1080");
    check("tunnels: the search looks at the ports", page.count("[data-tunnels-row]") === 1 && page.count(row("t2")) === 1);
    await page.fill(at("search"), "zzz");
    check("tunnels: an empty search names what was asked", page.text(at("empty")).includes("“zzz”"), page.text(at("empty")));
    await page.fill(at("search"), "");

    // Форма: отказ у своего поля, введённое на месте, закрытие спрашивает.
    await page.click(at("add"));
    check("tunnels: the form accepts only on this computer by default", page.value(field("bindHost")) === "localhost");
    await page.click(at("save"));
    await calm();
    check("tunnels: a refusal stands at its field", page.text('[data-tunnels-error="name"]') === "Fill in this field." && page.attr(field("name"), "aria-invalid") === "true", page.text('[data-tunnels-error="name"]'));
    await page.fill(field("name"), "Admin panel");
    check("tunnels: a corrected field is no longer called wrong", page.text('[data-tunnels-error="name"]') === "");
    await page.fill(field("bindPort"), "80a");
    await page.click(at("save"));
    await calm();
    check("tunnels: a text is not a port", page.text('[data-tunnels-error="bind"]').includes("1 to 65535") && page.value(field("bindPort")) === "80a", page.text('[data-tunnels-error="bind"]'));
    await page.fill(field("bindPort"), "5432");
    check("tunnels: a port another tunnel has is mentioned at once", page.text(at("neighbour")).includes("“Database”"), page.text(at("neighbour")));
    await page.click('[data-section="overview"]');
    check("tunnels: the section does not change behind an open form", page.count(at("form")) === 1);
    await page.click(at("cancel"));
    check("tunnels: what was typed is not dropped without asking", page.count('[data-shell="confirm-no"]') === 1);
    await no();
    check("tunnels: and it is still there", page.value(field("name")) === "Admin panel");

    // Порт для других компьютеров — только с согласия.
    const saves = sent("save_tunnel");
    await page.fill(field("bindPort"), "9000");
    await page.fill(field("bindHost"), "0.0.0.0");
    await page.fill(field("targetHost"), "10.0.0.5");
    await page.fill(field("targetPort"), "443");
    await page.click(at("save-start"));
    await no();
    await calm();
    check("tunnels: without consent an open port is not saved", sent("save_tunnel") === saves && page.count(at("form")) === 1 && page.value(field("targetHost")) === "10.0.0.5");
    await page.click(at("save-start"));
    await yes();
    await until(() => page.count(at("form")) === 0, "the form to close");
    await calm();
    check("tunnels: a saved tunnel is chosen and started", page.text(at("selected")) === "Admin panel" && fact("state").startsWith("running") && page.text(at("open")).includes("Other computers"), fact("state"));

    // Прокси другим компьютерам не открывается вовсе.
    await page.click(at("add"));
    await page.click('[data-tunnels-kind="socks"]');
    check("tunnels: a proxy has no target", page.count(field("targetHost")) === 0);
    await page.fill(field("name"), "Open proxy");
    await page.fill(field("bindHost"), "0.0.0.0");
    await page.fill(field("bindPort"), "1081");
    await page.click(at("save"));
    await calm();
    check("tunnels: a proxy is never opened to others", page.text('[data-tunnels-error="bind"]').includes("no password") && page.count('[data-shell="confirm-yes"]') === 0, page.text('[data-tunnels-error="bind"]'));
    await page.click(at("cancel"));
    await yes();

    // Правка работающего туннеля запускает его заново.
    await pick("t1");
    await page.click(at("edit"));
    check("tunnels: a running tunnel can only be saved with a restart", page.count(at("save")) === 0 && page.text(at("save-start")).includes("restart"), page.text(at("save-start")));
    await page.fill(field("targetPort"), "5433");
    const starts = sent("start_tunnel");
    await page.click(at("save-start"));
    await until(() => page.count(at("form")) === 0, "the form to close");
    await calm();
    check("tunnels: the change is in force", sent("start_tunnel") === starts + 1 && fact("target") === "127.0.0.1:5433", fact("target"));

    // Туннель упал, пока пользователь занят другим.
    await page.click('[data-section="sockets"]');
    await until(() => page.count("[data-sockets-row]") > 0, "the ports");
    await calm();
    server.setTunnel("t3", { status: "failed", failure: server.tunnelFailure("needsUser") });
    await pause(60);
    if (page.count('[data-shell="operation-list"]') === 0) await page.click('[data-shell="operations"]');
    check("tunnels: a tunnel that fell behind the user's back is reported", page.texts("[data-result]").join(" ").includes("“Preview” stopped"), page.texts("[data-result]").join(" "));
    await page.click('[data-shell="close-operations"]');

    // Туннель к порту сервера — из «Портов», для TCP.
    await page.click('[data-sockets-row="53 UDP"]');
    check("tunnels: a UDP port has no way into a tunnel", page.count('[data-sockets="open-tunnel"]') === 0);
    await page.click('[data-sockets-row="80 TCP"]');
    await page.click('[data-sockets="open-tunnel"]');
    await until(() => page.count(at("form")) === 1, "the form of the new tunnel");
    check("tunnels: the port of the server is already the target", page.value(field("targetHost")) === "127.0.0.1" && page.value(field("targetPort")) === "80" && page.value(field("bindPort")) === "8080", page.value(field("bindPort")));
    await page.click(at("cancel"));
    check("tunnels: nothing is created without consent", page.count(at("form")) === 0 && server.tunnels.length === 4, String(server.tunnels.length));

    // Удаление и остановка.
    await pick("t1");
    await page.click(at("remove"));
    await no();
    check("tunnels: a refusal to delete changes nothing", server.tunnels.length === 4);
    await page.click(at("stop"));
    await calm();
    check("tunnels: a stopped tunnel can be started again", fact("state") === "stopped" && page.count(at("start")) === 1, fact("state"));
    server.next.delete_tunnel = () => { throw { kind: "message", message: "disk is full" }; };
    await page.click(at("remove"));
    await yes();
    await calm();
    check("tunnels: a failed deletion is told and the tunnel stays", page.text(at("notice")).includes("disk is full") && page.count(row("t1")) === 1, page.text(at("notice")));
    await page.click(at("dismiss-notice"));
    await page.click(at("remove"));
    await yes();
    await calm();
    check("tunnels: a deleted tunnel is gone", page.count(row("t1")) === 0 && page.count(at("selection")) === 0, names());

    // Закрытие вкладки остановит туннель, и об этом спрашивают.
    await page.click('[data-tab="s1"] .close');
    check("tunnels: closing the tab names the tunnels it would stop", page.text("[data-shell=confirm]").includes("Admin panel"), page.text("[data-shell=confirm]"));
    await no();
    await page.click('[data-tab="s2"]');
    await page.click('[data-shell="connect"]');
    await until(() => page.count(at("none")) === 1, "the second server");
    check("tunnels: the second server has its own tunnels", page.count("[data-tunnels-row]") === 0 && page.text(at("none")).includes("SOCKS5"));
    page.close();
  }

  /**
   * Сохранённые команды: список, вывод по ходу, каждый исход, остановка, согласие
   * перед запуском, форма, терминал и чей это вывод.
   */
  async function commandsScenarios() {
    const page = await openFrame("commands", '[data-shell="connect"]');
    const { fake: server } = page;
    const at = (name) => `[data-commands="${name}"]`;
    const field = (name) => `[data-commands-field="${name}"]`;
    const row = (name) => `[data-commands-row="${name}"]`;
    const flat = (selector) => page.text(selector).replace(/\s+/g, " ").trim();
    const calm = async () => { await until(() => server.busy() === 0, "the backend to answer"); await pause(60); };
    const pick = async (name) => { if (page.text(at("selected")) !== name) await page.click(row(name)); };
    const runs = () => server.argsOf("run_saved_command");
    const yes = () => page.click('[data-shell="confirm-yes"]');
    const no = () => page.click('[data-shell="confirm-no"]');
    const outcome = () => flat(at("outcome"));

    // Список из базы не прочитан: это не «команд нет».
    server.next.get_saved_commands = () => { throw { kind: "message", message: "<b>database</b> is locked" }; };
    await page.click('[data-shell="connect"]');
    await until(() => page.count(at("failed")) === 1, "the failed first reading");
    check("commands: a failed reading is shown as it came and is not an empty list", page.text(at("failed")).includes("<b>database</b>") && page.count(at("none")) === 0, page.text(at("failed")));
    await page.click(at("retry"));
    await until(() => page.count(row("Clean up")) === 1, "the commands");
    await calm();
    check("commands: a name is plain text, a shared command is told from its own", page.count(`${row("<b>Disk</b>")} b`) === 0 && flat(row("Clean up")).includes("All servers") && flat(row("<b>Disk</b>")).includes("This server only"), flat(row("Clean up")));
    check("commands: only the first line stands in the list, and it says so", flat(row("Clean up")).includes("docker system prune -f …"), flat(row("Clean up")));

    // Вывод по ходу.
    await pick("<b>Disk</b>");
    check("commands: the whole text is seen before a run, and nothing runs by itself", page.text(at("full-text")) === "df -h" && runs().length === 0 && page.text(at("run")).includes("Run on Test"), page.text(at("run")));
    server.hold("run_saved_command");
    await page.click(at("run"));
    await until(() => runs().length === 1, "the command to start");
    server.print("one <i>\n\u001b[31mtw");
    server.print("o\u001b[0m\n10%\r20%");
    await pause(60);
    check("commands: the output is seen while the command runs, as plain text", page.text(at("output")) === "one <i>\ntwo\n20%" && page.count(`${at("output")} i`) === 0, JSON.stringify(page.text(at("output"))));
    check("commands: a running command says so and can only be stopped", outcome().startsWith("Running for") && page.count(at("run")) === 0 && page.count(at("stop")) === 1 && flat(row("<b>Disk</b>")).includes("running"), outcome());
    server.next.run_saved_command = undefined;
    server.commandRuns["<b>Disk</b>"] = { output: "one <i>\ntwo\n20%\nlast\n", outcome: { status: "finished", exitCode: 3, background: 2 } };
    delete server.next.run_saved_command;
    server.release("run_saved_command");
    await calm();
    check("commands: a code is an outcome with its output, not a failure of the app", outcome().includes("Ended with code 3.") && outcome().includes("2 processes are still running") && page.text(at("output")).endsWith("last\n") && page.count(at("notice")) === 0, outcome());

    // Остальные исходы.
    const ends = async (run) => { server.commandRuns["<b>Disk</b>"] = run; await page.click(at("run")); await calm(); };
    await ends({ output: "", outcome: { status: "finished", exitCode: 0, background: 0 } });
    check("commands: a silent success is told", outcome().startsWith("Done.") && page.count(at("no-output")) === 1 && page.count(at("output")) === 0, outcome());
    await ends({ output: "x\n", outcome: { status: "finished", exitCode: 137, background: 0 } });
    check("commands: a code of a signal is explained", outcome().includes("killed by the signal KILL"), outcome());
    await ends({ output: "begun\n", outcome: { status: "unknown" } });
    check("commands: a lost connection leaves the outcome unknown and the output in place", outcome().includes("outcome is unknown") && page.text(at("output")) === "begun\n" && runs().length === 4, outcome());
    await ends({ output: "tail\n", dropped: 3 * 1024 * 1024, outcome: { status: "finished", exitCode: 0, background: 0 } });
    check("commands: a cut output says how much is gone", flat(at("cut")).includes("3 MB"), flat(at("cut")));
    server.next.run_saved_command = () => { throw { kind: "commandFailed", reason: "passwordRejected", field: null, detail: "" }; };
    await page.click(at("run"));
    await calm();
    check("commands: a command that was not run is told from one that failed", outcome().includes("was not run") && flat(row("<b>Disk</b>")).includes("not run"), outcome());

    // Остановка — после согласия, и названа не раньше ответа сервера.
    await pick("Follow the log");
    server.hold("run_saved_command");
    await page.click(at("run"));
    await until(() => runs().length === 7, "the endless command to start");
    server.print("GET /\n");
    await page.click(at("stop"));
    await no();
    check("commands: a refusal keeps the command running", server.argsOf("cancel_operation").length === 0 && page.count(at("stop")) === 1);

    // Вторая команда того же сервера ждёт, и её можно убрать без вопроса.
    await pick("<b>Disk</b>");
    await page.click(at("run"));
    check("commands: the next command waits and says for what", outcome().includes("Waiting for the earlier long work") && runs().length === 7, outcome());
    await page.click(at("stop"));
    check("commands: a waiting command leaves without a trace", page.count('[data-shell="confirm"]') === 0 && page.count(at("run")) === 1 && page.count(at("last-run")) === 0 && runs().length === 7);
    await pick("Follow the log");
    await page.click(at("stop"));
    await yes();
    check("commands: a command being stopped is not called stopped yet", page.text(at("stop")).includes("Stopping") && server.argsOf("cancel_operation").length === 1 && outcome().startsWith("Running"), page.text(at("stop")));
    server.commandRuns["Follow the log"] = { output: "GET /\n", outcome: { status: "stopped", remains: true } };
    server.release("run_saved_command");
    await calm();
    check("commands: what stayed after a stop is told", outcome().includes("some of its processes are still running") && page.text(at("output")) === "GET /\n", outcome());

    // Вопрос перед запуском.
    await pick("Clean up");
    await page.click(at("run"));
    check("commands: the question names the command, the server and root", ["Clean up", "Test", "as root", "docker system prune -f"].every((part) => page.text('[data-shell="confirm"]').includes(part)), page.text('[data-shell="confirm"]'));
    await no();
    await calm();
    check("commands: without consent nothing is sent", runs().length === 7);
    await page.click(at("terminal"));
    check("commands: the terminal asks the same question", page.count('[data-shell="confirm"]') === 1 && page.text('[data-shell="confirm"]').includes("docker system prune -f"));
    await no();
    await calm();
    check("commands: and opens nothing without consent", server.argsOf("start_terminal").length === 0 && page.count(at("run")) === 1);
    await page.click(at("run"));
    await yes();
    await calm();
    check("commands: after consent the shown text goes to the server as root", runs().at(-1).command === "docker system prune -f\necho done" && runs().at(-1).asRoot === true && runs().at(-1).serverId === "s1", JSON.stringify(runs().at(-1)));

    // Форма.
    await page.click(at("add"));
    await page.click(at("save"));
    await calm();
    check("commands: a refusal stands at its field", page.text('[data-commands-error="name"]') === "Fill in this field.", page.text('[data-commands-error="name"]'));
    await page.fill(field("name"), "Uptime");
    await page.click(at("save"));
    await calm();
    check("commands: the next field is named in its turn, the first stays typed", page.text('[data-commands-error="command"]') === "Fill in this field." && page.text('[data-commands-error="name"]') === "" && page.value(field("name")) === "Uptime");
    await page.fill(field("command"), "sudo uptime");
    check("commands: sudo in the text gets a hint", page.count(at("sudo-hint")) === 1);
    await page.click(field("asRoot"));
    check("commands: and loses it when the command runs as root anyway", page.count(at("sudo-hint")) === 0);
    await page.click(at("cancel"));
    await no();
    check("commands: what was typed is not dropped without asking", page.value(field("command")) === "sudo uptime");
    await page.click(at("save"));
    await until(() => page.count(at("form")) === 0, "the form to close");
    await calm();
    check("commands: a saved command is chosen and not run", page.text(at("selected")) === "Uptime" && flat(at("marks")).includes("as root") && runs().length === 8, flat(at("marks")));

    // Правка: прежний вывод остаётся со своим текстом.
    await pick("<b>Disk</b>");
    await ends({ output: "old\n", outcome: { status: "finished", exitCode: 0, background: 0 } });
    await page.click(at("edit"));
    check("commands: a command of one server does not warn about others", page.count(at("shared")) === 0);
    await page.fill(field("command"), "df -i");
    await page.click(at("save"));
    await until(() => page.count(at("form")) === 0, "the form to close");
    await calm();
    check("commands: the old output says which text made it", page.text(at("full-text")) === "df -i" && page.text(at("was")).includes("df -h") && page.text(at("output")) === "old\n", page.text(at("was")));
    await pick("Clean up");
    await page.click(at("edit"));
    check("commands: the form of a shared command says so", page.count(at("shared")) === 1);
    await page.click(at("cancel"));

    // Поиск и удаление.
    await page.fill(at("search"), "NGINX");
    check("commands: the search looks into the text", page.count("[data-commands-row]") === 1 && page.count(row("Follow the log")) === 1);
    await page.fill(at("search"), "zzz");
    check("commands: an empty search names what was asked", page.text(at("empty")).includes("“zzz”"), page.text(at("empty")));
    await page.fill(at("search"), "");
    await pick("Clean up");
    await page.click(at("remove"));
    check("commands: deleting a shared command warns about every server", page.text('[data-shell="confirm"]').includes("every server"), page.text('[data-shell="confirm"]'));
    await yes();
    await calm();
    check("commands: a deleted command is gone", page.count(row("Clean up")) === 0 && page.count(at("selection")) === 0);

    // Выбранная строка видна и тогда, когда список длинный, а вывод его укоротил.
    for (let i = 10; i < 30; i += 1) server.commands.push({ ...server.commands[0], id: `many-${i}`, name: `Many ${i}`, serverId: "s1", asRoot: false, ask: false });
    await page.click(at("add"));
    await page.fill(field("name"), "Zebra");
    await page.fill(field("command"), "id");
    await page.click(at("save"));
    await until(() => page.count(at("form")) === 0 && page.text(at("selected")) === "Zebra", "the last command");
    const inView = () => { const box = page.rect(".commands .scroll"); const line = page.rect(row("Zebra")); return line.top >= box.top && line.bottom <= box.bottom + 1; };
    await pause(60);
    check("commands: a new command is seen in a long list", inView());
    await page.click(at("run"));
    await calm();
    check("commands: and stays seen when its output takes the place", inView() && page.count(at("last-run")) === 1);

    // Команда закончилась, пока пользователь смотрел на другой сервер.
    await pick("<b>Disk</b>");
    server.hold("run_saved_command");
    server.commandRuns["<b>Disk</b>"] = { output: "behind the back\n", outcome: { status: "finished", exitCode: 0, background: 0 } };
    await page.click(at("run"));
    await page.click('[data-tab="s2"]');
    await page.click('[data-shell="connect"]');
    await until(() => page.count('[data-commands-server="s2"]') === 1 && page.count(at("none")) === 1, "the second server");
    server.print("half\n");
    server.release("run_saved_command");
    await calm();
    check("commands: the output of one server is not shown under another", !page.text('[data-commands-server="s2"]').includes("behind") && page.count("[data-commands-row]") === 0);
    await page.click('[data-tab="s1"]');
    await until(() => page.count(at("output")) === 1, "the first server");
    check("commands: and waits under its own", page.text(at("output")) === "behind the back\n" && outcome().startsWith("Done."), page.text(at("output")));

    // Терминал получает тот же текст. Вопрос sudo приходит один раз, и потерять
    // его нельзя, даже если он пришёл раньше ответа о том, что терминал открыт.
    server.next.start_terminal = async ({ request }) => {
      server.emit("terminal-output", { sessionId: request.sessionId, data: "[sudo] password for ops: ", size: 24 });
      return null;
    };
    await page.click(at("terminal"));
    await until(() => server.argsOf("start_terminal").length > 0, "the terminal");
    await pause(400);
    check("commands: the first output of the terminal is not lost", page.text(".xterm-rows").includes("password for ops"), JSON.stringify(page.text(".xterm-rows").trim().slice(0, 80)));
    check("commands: the commands stay on the screen beside the terminal", page.count("[data-commands-server]") === 1);
    server.emit("terminal-closed", { sessionId: server.argsOf("start_terminal").at(-1).request.sessionId, end: { kind: "exited", status: 2 } });
    await pause(100);
    check("commands: a finished command tells its code and is not run again by one button", page.text('[data-terminal="end"]').includes("code 2") && page.count('[data-terminal="again"]') === 0, page.text('[data-terminal="end"]'));
    check("commands: the terminal gets the same text", server.argsOf("start_terminal").at(-1).request.command === "df -i", JSON.stringify(server.argsOf("start_terminal").at(-1)));
    page.close();
  }

  /** Процессы: список, нагрузка, поиск, сведения, завершение, отказы и смена сервера. */
  async function processesScenarios() {
    const page = await openFrame("processes", '[data-shell="connect"]');
    const { fake: server } = page;
    const at = (name) => `[data-processes="${name}"]`;
    const row = (name) => `[data-processes-row="${name}"]`;
    const flat = (selector) => page.text(selector).replace(/\s+/g, " ").trim();
    const calm = async () => { await until(() => server.busy() === 0, "the backend to answer"); await pause(60); };
    const names = () => page.texts(`${at("name")} .text`).join();
    const cell = (name, column) => flat(`${row(name)} ${at(column)}`);
    const fact = (name) => flat(`[data-processes-fact="${name}"]`);
    const signals = () => server.argsOf("signal_process");
    const question = () => page.text('[data-shell="confirm"]').replace(/\s+/g, " ");
    const yes = () => page.click('[data-shell="confirm-yes"]');
    const no = () => page.click('[data-shell="confirm-no"]');
    const refresh = async () => { await page.click(at("refresh")); await calm(); };

    // Не прочитано — не «процессов нет».
    server.next.list_processes = () => { throw { kind: "message", message: "<b>proc</b> is not readable" }; };
    await page.click('[data-shell="connect"]');
    await until(() => page.count(at("failed")) === 1, "the failed first reading");
    check("processes: a failed reading is not an empty list", page.text(at("failed")).includes("<b>proc</b>") && page.count(at("empty")) === 0, page.text(at("failed")));
    await page.click(at("retry"));
    await until(() => page.count(row("sshd")) === 1, "the processes");
    await calm();
    check("processes: the first reading already knows the load, the largest is first", names().startsWith("nginx,nginx") && cell("nginx", "cpu") === "90%" && server.argsOf("list_processes").at(-1).twice === true, `${names()} ${cell("nginx", "cpu")}`);
    check("processes: a name and a command are plain text", page.count(`${row("<b>odd</b> app")} b`) === 0 && flat(row("<b>odd</b> app")).includes("<i>odd</i> --flag"), flat(row("<b>odd</b> app")));
    check("processes: what the server did not tell is not a zero", cell("defunct", "memory") === "no data" && cell("<b>odd</b> app", "user") === "1234", `${cell("defunct", "memory")} ${cell("<b>odd</b> app", "user")}`);
    check("processes: the scale and the cores are explained", flat(at("scale")).includes("100% is one core") && flat(at("scale")).includes("400%") && flat(at("headline")) === "6 processes", `${flat(at("headline"))} ${flat(at("scale"))}`);
    check("processes: kernel threads are hidden and counted", page.count(row("kthreadd")) === 0 && flat(at("kernel")) === "Kernel threads (1)", flat(at("kernel")));
    await page.click(at("kernel"));
    check("processes: and can be shown", page.count(row("kthreadd")) === 1);
    await page.click(at("kernel"));

    // Следующее чтение сравнивается с этим.
    for (const one of server.processes.processes) { one.earlierCpuTicks = null; if (one.pid === 81) one.cpuTicks += 500; }
    server.processes.uptimeSeconds += 5;
    // Чтение, которому меньше секунды, для сравнения не годится.
    await pause(1100);
    await refresh();
    check("processes: the next load is counted since the reading before", cell("nginx", "cpu") === "100%" && server.argsOf("list_processes").at(-1).twice === false, cell("nginx", "cpu"));

    // Порядок и поиск.
    await page.click('[data-processes-sorting="memory"]');
    check("processes: the order follows the choice", names().startsWith("<b>odd</b> app,nginx") && names().endsWith("defunct"), names());
    await page.fill(at("search"), "www-data");
    check("processes: the search looks for the user too", names() === "nginx", names());
    await page.fill(at("search"), "zzz");
    check("processes: an empty search names what was asked", page.text(at("empty")).includes("“zzz”"), page.text(at("empty")));
    await page.fill(at("search"), "");

    // Сведения.
    await page.click(`${row("nginx")}`);
    await calm();
    check("processes: the details name the unit, the folder and the children", fact("unit") === "nginx.service" && fact("program") === "/usr/sbin/nginx" && fact("children") === "1" && page.text(at("command")).includes("daemon on"), `${fact("unit")} ${fact("program")} ${fact("children")}`);
    server.processes.processes.reverse();
    await page.click('[data-processes-sorting="name"]');
    await refresh();
    check("processes: the choice stays with the process when the list moves", page.text(at("selected")) === "nginx (80)", page.text(at("selected")));

    // Завершение.
    await page.click(at("end"));
    check("processes: the question names the process, the user and the unit", ["nginx (80)", "user root", "nginx.service", "TERM"].every((part) => question().includes(part)), question());
    await no();
    await calm();
    check("processes: without consent nothing is sent", signals().length === 0);
    server.next.signal_process = () => "running";
    await page.click(at("end"));
    await yes();
    await calm();
    check("processes: a deaf process is told to be running, and forcing is offered", page.text(at("notice")).includes("still running") && page.count(at("kill")) === 1 && signals().at(-1).force === false && signals().at(-1).startedTicks === 1080, page.text(at("notice")));
    await page.click(at("kill"));
    check("processes: forcing asks on its own", question().includes("KILL"), question());
    await yes();
    await calm();
    check("processes: the ended process stays on the page as ended", page.text(at("notice")).includes("has ended") && page.count(at("ended")) === 1 && page.count(at("end")) === 0 && signals().at(-1).force === true, page.text(at("notice")));

    // Номер занял другой процесс, пока был открыт вопрос.
    await page.click(row("<b>odd</b> app"));
    await calm();
    await page.click(at("end"));
    server.processes.processes = server.processes.processes.map((one) => (one.pid === 90 ? { ...one, name: "newcomer", startedTicks: 99999 } : one));
    await yes();
    await calm();
    check("processes: a signal does not go to the one who took the number", page.text(at("notice")).includes("no such process") && page.count(row("newcomer")) === 1, page.text(at("notice")));

    // Кому сигнал не положен.
    await page.click(row("systemd"));
    await calm();
    check("processes: the first process cannot be ended", page.text(at("untouchable")).includes("first process") && page.count(at("end")) === 0, page.text(at("untouchable")));
    await page.click(row("defunct"));
    await calm();
    check("processes: a zombie is explained, not killed", page.text(at("untouchable")).includes("already ended") && page.count(at("kill")) === 0, page.text(at("untouchable")));
    await page.click(row("sshd"));
    await calm();
    await page.click(at("end"));
    check("processes: the way of the connection is asked about as dangerous", question().includes("lose access") && page.attr('[data-shell="confirm-no"]', "class").includes("primary"), `${question()} ${page.attr('[data-shell="confirm-no"]', "class")}`);
    server.next.signal_process = () => { throw { kind: "message", message: "socket closed" }; };
    await yes();
    await calm();
    check("processes: a lost connection leaves the outcome unknown", signals().at(-1).accessLossAccepted === true && page.text(at("notice")).includes("not known whether"), page.text(at("notice")));
    server.next.signal_process = () => { throw { kind: "processFailed", reason: "passwordRejected", detail: "" }; };
    await page.click(row("newcomer"));
    await calm();
    await page.click(at("end"));
    await yes();
    await calm();
    check("processes: a refused password is named", page.text(at("notice")).includes("did not accept the saved password"), page.text(at("notice")));

    // Чужих процессов не видно.
    server.processes.ownOnly = true;
    await refresh();
    check("processes: hidden foreign processes are told", page.text(at("truncated")).includes("only their own"), page.text(at("truncated")));

    // Другой сервер: ни чужих строк, ни чужого выбора.
    server.hold("list_processes");
    await page.click(at("refresh"));
    await page.click('[data-tab="s2"]');
    server.release("list_processes");
    server.processes.processes = [server.process(5, "busybox")];
    await page.click('[data-shell="connect"]');
    await until(() => page.count('[data-processes-server="s2"]') === 1 && page.count(row("busybox")) === 1, "the second server");
    check("processes: another server shows only its own", names() === "busybox" && page.count(at("selection")) === 0, names());

    // Служба процесса открывается в своём разделе.
    await page.click('[data-tab="s1"]');
    server.processes.processes = [server.process(80, "nginx")];
    await until(() => page.count(at("refresh")) === 1, "the first server");
    await refresh();
    await page.click(row("nginx"));
    await calm();
    await page.click(at("open-service"));
    await until(() => page.count('[data-section="services"][aria-selected=true]') === 1, "the services");
    check("processes: the unit opens among the services", page.value('[data-services="search"]') === "nginx.service", page.value('[data-services="search"]'));
    page.close();
  }

  /** «Место на диске»: диски, измерение, дерево, неполнота, удерживаемые файлы, контейнеры. */
  async function diskScenarios() {
    const page = await openFrame("disk", '[data-shell="connect"]');
    const { fake: server } = page;
    const at = (name) => `[data-disk="${name}"]`;
    const row = (name) => `[data-disk-row="${name}"]`;
    const entry = (name) => `[data-disk-entry-row="${name}"]`;
    const flat = (selector) => page.text(selector).replace(/\s+/g, " ").trim();
    const calm = async () => { await until(() => server.busy() === 0, "the backend to answer"); await pause(60); };
    const mounts = () => page.texts('[data-disk="name"] .text').join();
    const entries = () => page.texts('[data-disk-entry="name"] .text').join();
    const cell = (name, column) => flat(`${entry(name)} [data-disk-entry="${column}"]`);
    const measures = () => server.argsOf("measure_folder");
    const gaps = () => page.texts(at("gap")).join(" ").replace(/\s+/g, " ");

    // Не прочитано — не «дисков нет».
    server.next.list_file_systems = () => { throw { kind: "message", message: "<b>df</b> is broken" }; };
    await page.click('[data-shell="connect"]');
    await until(() => page.count(at("failed")) === 1, "the failed first reading");
    check("disk: a failed reading is told as text", page.text(at("failed")).includes("<b>df</b>"), page.text(at("failed")));
    await page.click(at("retry"));
    await until(() => page.count(row("/")) === 1, "the disks");
    await calm();
    check("disk: every disk is one row, those in memory are hidden and counted", mounts() === "/,/data,/mnt/dead,/mnt/closed" && flat(at("memory")) === "In memory (1)", `${mounts()} ${flat(at("memory"))}`);
    check("disk: nothing is measured by itself", measures().length === 0 && page.count(at("invite")) === 1);
    check("disk: a silent folder and an unknown size are told in words", flat(`${row("/mnt/dead")} ${at("used")}`) === "Does not respond" && flat(`${row("/mnt/closed")} ${at("used")}`) === "no data" && flat(`${row("/data")} ${at("inodes")}`) === "no data", `${flat(row("/mnt/dead"))} ${flat(row("/mnt/closed"))}`);
    check("disk: the space kept for root is named", flat(at("reserved")).includes("2 GB is kept for root"), flat(at("reserved")));
    await page.click(at("memory"));
    check("disk: file systems in memory can be shown", page.count(row("/run")) === 1);
    await page.click(row("/run"));
    check("disk: and are not measured", page.count(at("measure")) === 0 && flat(at("details")).includes("take no disk space"), flat(at("details")));
    await page.click(at("memory"));
    await page.click(row("/mnt/dead"));
    check("disk: a silent folder is explained and not measured", page.count(at("measure")) === 0 && flat(at("warning")).includes("did not answer in time"), flat(at("warning")));
    await page.click(row("/data"));
    check("disk: a full disk is marked in words", flat(at("warning")).includes("More than 90%"), flat(at("warning")));

    // Измерение идёт, а раздел работает; отмена ничего не портит.
    await page.click(row("/"));
    server.hold("measure_folder");
    await page.click(at("measure"));
    check("disk: the measuring is told with its folder", flat(at("measuring")).includes("Measuring /.") && page.count(at("cancel")) === 1, flat(at("measuring")));
    await page.click(at("refresh"));
    await pause(120);
    check("disk: the disks are read while a folder is measured", server.argsOf("list_file_systems").length >= 3);
    await page.click(at("cancel"));
    server.next.measure_folder = () => { throw { kind: "cancelled", message: "cancelled" }; };
    server.release("measure_folder");
    await calm();
    check("disk: a cancelled measuring leaves no error", page.count(at("measure-failed")) === 0 && page.count(at("result")) === 0 && server.argsOf("cancel_operation").length === 1 && page.count(at("measure")) === 1);

    server.next.measure_folder = () => { throw { kind: "message", message: "the <i>link</i> is lost" }; };
    await page.click(at("measure"));
    await calm();
    check("disk: a failure names the folder", page.text(at("measure-failed")).includes("/ was not measured") && page.text(at("measure-failed")).includes("<i>link</i>"), page.text(at("measure-failed")));

    // Результат.
    await page.click(at("measure"));
    await until(() => page.count(at("result")) === 1, "the result");
    await calm();
    check("disk: the server is told how much to expect", measures().at(-1).folder === "/" && measures().at(-1).expectedBytes === 30 * 1024 ** 3, JSON.stringify(measures().at(-1)));
    check("disk: a folder goes from large to small with the rest at the end", entries() === "var,home,swap.img,A name with a line break, starts with “odd”,Small and not shown", entries());
    check("disk: a sparse file shows what it takes and its length", cell("swap.img", "size") === "2 GB" && flat(entry("swap.img")).includes("length 8 GB"), flat(entry("swap.img")));
    check("disk: a name with a line break cannot be opened", page.count(`${entry("A name with a line break, starts with “odd”")} [data-disk-entry="open"] button`) === 0 && page.count(`${entry("Small and not shown")} [data-disk-entry="open"] button`) === 0);
    check("disk: used, found and held are added up and the rest is explained", ["Used 30 GB", "found 22 GB", "held by deleted files 3 GB"].every((part) => flat(at("account")).includes(part)) && flat(at("unexplained")).startsWith("5 GB is not explained") && flat(at("account")).includes("folders that could not be read"), flat(at("account")));
    check("disk: the unread folders are counted", gaps().includes("2 folders could not be read"), gaps());
    check("disk: the rights are named", flat(at("rights")).includes("sudo rejected the stored password"), flat(at("rights")));

    // Дерево.
    await page.click(`${entry("var")} button`);
    await page.click(`${entry("lib")} button`);
    check("disk: a click opens a folder, spaces and markup stay as they are", entries() === "two spaces <b>x.bin,Small and not shown" && page.text('[data-disk-entry="name"] .text').startsWith("two  spaces") && page.count(`${at("path")} [aria-current]`) === 1 && page.text(`${at("path")} [aria-current]`) === "lib", `${entries()} ${flat(at("path"))}`);
    await page.click(at("measure-folder"));
    await calm();
    check("disk: a folder is measured again on its own", measures().at(-1).folder === "/var/lib" && measures().at(-1).expectedBytes === 12 * 1024 ** 3 && page.count(at("refreshed")) === 1 && entries() === "left.bin", `${JSON.stringify(measures().at(-1))} ${entries()}`);
    await page.click('[data-disk-part="/"]');
    check("disk: and the folders above it follow", cell("var", "size") === "5 GB", cell("var", "size"));
    server.next.measure_folder = () => ({ status: "noFolder" });
    await page.click(`${entry("var")} button`);
    await page.click(`${entry("lib")} button`);
    await page.click(at("measure-folder"));
    await calm();
    check("disk: a folder that is gone leaves the tree", page.text(at("notice")).includes("/var/lib does not exist") && page.text(`${at("path")} [aria-current]`) === "var" && page.count(entry("lib")) === 0, `${page.text(at("notice"))} ${entries()}`);
    await page.click(at("dismiss-notice"));

    // Файлы и удерживаемые.
    await page.click(at("measure"));
    await calm();
    await page.click('[data-disk-tab="files"]');
    check("disk: the largest files of every depth are listed", page.texts('[data-disk-file="name"] .text').join() === "/var/lib/two spaces <b>x.bin,/swap.img", page.texts('[data-disk-file="name"] .text').join());
    await page.click('[data-disk-tab="held"]');
    check("disk: a deleted file is shown with what holds it", flat('[data-disk-tab="held"]') === "Deleted but open (1)" && flat('[data-disk-held="process"]') === "nginx (80)81and 21 more" && page.text(at("result")).includes("comes back when the process closes the file"), flat('[data-disk-held="process"]'));

    // Прерванный обход.
    server.next.measure_folder = () => server.measured("/", { entries: [server.diskEntry("/var/lib/app", 6, "folder"), server.diskEntry("/usr", 3, "folder")], cut: true, capped: true, gap: null, held: [] });
    await page.click(at("measure"));
    await calm();
    await page.click('[data-disk-tab="held"]');
    check("disk: no deleted files is said in words", page.count(at("no-held")) === 1);
    await page.click('[data-disk-tab="folders"]');
    await page.click('[data-disk-part="/"]');
    check("disk: a walk that was cut says so and gives no size to what it did not finish", gaps().includes("incomplete") && gaps().includes("largest entries") && cell("var", "size") === "not measured in full" && page.count(at("account")) === 0 && page.count(entry("Small and not shown")) === 0, `${gaps()} ${cell("var", "size")}`);

    // Другое место того же диска.
    await page.click(row("/data"));
    check("disk: another disk has its own result", page.count(at("result")) === 0 && page.count(at("invite")) === 1);
    await page.click('[data-disk-place="/srv/data"]');
    server.next.measure_folder = () => server.measured("/srv/data", { entries: [], whole: false, gap: null, held: [], unread: 0 });
    await page.click(at("measure"));
    await calm();
    check("disk: any place of a disk can be measured", measures().at(-1).folder === "/srv/data" && page.count(at("empty")) === 1, JSON.stringify(measures().at(-1)));

    // Контейнеры.
    check("disk: the space of containers is read only when asked", server.argsOf("get_container_disk_usage").length === 0);
    server.next.get_container_disk_usage = () => { throw { kind: "containerFailed", reason: "unavailable", target: "", detail: "docker: not running", container: null }; };
    await page.click(at("containers-read"));
    await calm();
    check("disk: a refusal of Docker is named and the rest works", page.text(at("containers-failed")).includes("docker: not running") && page.count(row("/")) === 1, page.text(at("containers-failed")));
    await page.click(at("containers-read"));
    await calm();
    check("disk: the sizes are the words of the program", flat('[data-disk-usage-row="Images"] [data-disk-usage="size"]') === "1.2GB" && flat('[data-disk-usage-row="Build cache"] [data-disk-usage="count"]') === "no data" && page.text(at("containers-note")).includes("only images without a name"), flat('[data-disk-usage-row="Images"]'));
    await page.click('[data-disk-usage-row="Images"] button');
    await until(() => page.count('[data-section="images"][aria-selected=true]') === 1, "the images");
    check("disk: the images open in their section", true);

    // Переходы в «Процессы» и «Файлы».
    /** Возвращается в раздел дисков. */
    const back = async () => { await page.click('[data-section="disk"]'); await until(() => page.count(row("/")) === 1, "the disks again"); await calm(); };
    await back();
    await page.click(row("/"));
    await page.click(at("measure"));
    await calm();
    await page.click('[data-disk-tab="held"]');
    await page.click('[data-disk-process="80"]');
    await until(() => page.count('[data-processes="search"]') === 1, "the processes");
    check("disk: the process opens among the processes", page.value('[data-processes="search"]') === "80", page.value('[data-processes="search"]'));
    await back();
    check("disk: the result waits while the user is away", page.count(at("result")) === 1);
    await page.click('[data-disk-tab="files"]');
    await page.click('[data-disk-file-row="/swap.img"] [data-disk-file="open"] button');
    await until(() => page.count('[data-files="path"]') === 1, "the files");
    await calm();
    check("disk: a file opens in Files, in its folder", server.argsOf("list_remote_folder").at(-1).request.path === "/", JSON.stringify(server.argsOf("list_remote_folder").at(-1).request));
    await back();

    // Измерение одного сервера не показано у другого.
    server.hold("measure_folder");
    await page.click(at("measure"));
    await page.click('[data-tab="s2"]');
    await page.click('[data-shell="connect"]');
    await until(() => page.count('[data-disk-server="s2"]') === 1 && page.count(row("/")) === 1, "the second server");
    server.release("measure_folder");
    await calm();
    check("disk: another server has no result of the first", page.count(at("result")) === 0 && page.count(at("measuring")) === 0);
    await page.click('[data-tab="s1"]');
    await until(() => page.count('[data-disk-server="s1"]') === 1, "the first server");
    check("disk: which waits on its own tab", page.count(at("result")) === 1 && page.count(at("measuring")) === 0);
    page.close();
  }

  /** Обслуживание: срок, чужой план, риск для доступа, ожидание сервера и очистки. */
  async function maintenanceScenarios() {
    const page = await openFrame("maintenance", '[data-shell="connect"]');
    const { fake: server } = page;
    const at = (name) => `[data-maintenance="${name}"]`;
    const flat = (selector) => page.text(selector).replace(/\s+/g, " ").trim();
    const calm = async () => { await until(() => server.busy() === 0, "the backend to answer"); await pause(60); };
    const refresh = async () => { await page.click(at("refresh")); await calm(); };
    const disabled = (name) => page.attr(at(name), "disabled") !== null;
    const notes = () => page.texts("[data-maintenance-note]").join(" ");
    const cleanup = (kind, part) => `[data-maintenance-cleanup="${kind}"] ${at(part)}`;
    const changes = () => server.argsOf("change_power");
    /** Открывает вопрос и ждёт проверки доступа. */
    const ask = async (kind) => { await page.click(at(`ask-${kind}`)); await calm(); };

    server.next.get_power_state = () => { throw { kind: "message", message: "<b>no</b> answer" }; };
    await page.click('[data-shell="connect"]');
    await until(() => page.count(at("failed")) === 1, "the failed first reading");
    check("maintenance: a failed reading is told as text", page.text(at("failed")).includes("<b>no</b>"), page.text(at("failed")));
    await page.click(at("retry"));
    await until(() => page.count(at("power")) === 1, "the state");
    await calm();
    check("maintenance: nothing planned is said, sizes and access are not read by themselves", flat(at("no-plan")) === "Nothing is planned." && server.argsOf("get_cleanup_sizes").length === 0 && server.argsOf("check_access_after_reboot").length === 0 && page.count(at("sizes-invite")) === 1);
    check("maintenance: without a sign the need of a reboot is not denied", flat(at("reboot-need")).includes("does not say so for certain") && flat(at("reboot-need")).includes("6.1.0-9-amd64"), flat(at("reboot-need")));
    server.power.reboot = { state: "needed", running: "6.1.0-9-amd64", reason: { kind: "newerKernel", installed: "6.1.0-59-amd64" } };
    await refresh();
    check("maintenance: a newer kernel is named", flat(at("reboot-need")).includes("6.1.0-59-amd64 is installed"), flat(at("reboot-need")));

    // Вопрос: что известно до согласия.
    server.power.people = [{ name: "ann", terminal: "pts/0", from: "" }, { name: "ann", terminal: "pts/1", from: "" }, { name: "root", terminal: "tty1", from: "" }];
    server.power.holders = [{ who: "<b>backup</b>", why: "nightly copy" }];
    server.power.interrupted = true;
    await refresh();
    server.hold("check_access_after_reboot");
    await page.click(at("ask-reboot"));
    check("maintenance: consent waits for the check of the access", page.count(at("forecast-reading")) === 1 && disabled("accept"));
    server.release("check_access_after_reboot");
    await calm();
    check("maintenance: the question names the server and what is known", flat(`${at("dialog")} h2`) === "Reboot Test?" && flat(at("forecast-safe")).includes("ssh.service starts with the server"), flat(at("dialog")));
    check("maintenance: people and programs are named once, as text", notes().includes("now: ann, root.") && notes().includes("<b>backup</b> (nightly copy)") && notes().includes("cut short") && page.count(`${at("dialog")} b`) === 0, notes());
    check("maintenance: the shortest delay is ten minutes and it is chosen first", page.count(`${at("delay-10")}:checked`) === 1 && flat(at("delay")).includes("Less than ten minutes cannot be planned") && flat(at("accept")) === "Plan the reboot", flat(at("accept")));
    check("maintenance: the section cannot be left while the question is open", (await page.click('[data-section="disk"]'), page.count(at("dialog"))) === 1);
    await page.click(at("delay-custom"));
    await page.fill(at("delay-minutes"), "5");
    check("maintenance: a shorter one cannot be sent", disabled("accept") && page.attr(at("delay-minutes"), "aria-invalid") === "true");
    await page.click(at("decline"));
    check("maintenance: a refusal sends nothing", page.count(at("dialog")) === 0 && changes().length === 0);

    // Срок, отмена и чужой план.
    Object.assign(server.power, { people: [], holders: [], interrupted: false });
    await refresh();
    await ask("reboot");
    await page.click(at("accept"));
    await calm();
    check("maintenance: a delay is sent in minutes", JSON.stringify(changes().at(-1).request) === JSON.stringify({ kind: "reboot", minutes: 10, accessLossAccepted: false }), JSON.stringify(changes().at(-1)));
    check("maintenance: the plan is shown with the time left, and nothing else is offered", flat(at("plan")).includes("A reboot is planned") && /(9|10) minutes left/.test(flat(at("plan-time"))) && flat(at("plan-message")).includes("Scheduled by servmgrbox") && page.count(at("ask-reboot")) === 0 && page.count(at("ask-power-off")) === 0, flat(at("plan")));
    server.power.plan.plan.atMicros += 5;
    await page.click(at("cancel-plan"));
    await calm();
    check("maintenance: a plan that changed is not cancelled", flat(at("notice")).includes("no longer the one that was shown") && page.attr(at("notice"), "role") === "alert" && page.count(at("plan")) === 1, flat(at("notice")));
    await page.click(at("cancel-plan"));
    await calm();
    check("maintenance: the shown one is", flat(at("notice")).includes("is cancelled") && page.count(at("plan")) === 0, flat(at("notice")));
    server.power.plan = { state: "planned", plan: { kind: null, word: "kexec", atMicros: (server.power.serverTime + 200) * 1e6, message: "<i>by hand</i>" } };
    server.power.loginClosed = true;
    await refresh();
    check("maintenance: a plan of someone else is shown in its words", flat(at("plan")).includes("Planned: kexec") && flat(at("plan-message")).includes("<i>by hand</i>") && page.count(`${at("plan")} i`) === 0 && flat(at("login-closed")).includes("no longer lets ordinary users in"), flat(at("plan")));
    server.power.plan = { state: "nothing" };
    server.power.loginClosed = false;
    await refresh();
    await ask("power-off");
    server.next.change_power = () => { throw { kind: "powerFailed", reason: "held", detail: "Access denied" }; };
    await page.enter(at("accept"));
    await calm();
    check("maintenance: Enter does not agree to a shutdown", page.count(at("dialog")) === 1 && changes().length === 1, JSON.stringify(changes()));
    check("maintenance: a shutdown is told apart and its main button is the refusal", flat(at("dialog")).includes("The app cannot turn it on again") && page.attr(at("decline"), "class").includes("primary") && !page.attr(at("accept"), "class").includes("primary"));
    await page.click(at("accept"));
    await calm();
    check("maintenance: a refusal of the server is named with its words", flat(at("notice")).includes("a program asks not to shut it down") && flat(at("notice")).includes("Access denied"), flat(at("notice")));

    // Риск для доступа.
    server.forecast = { config: { state: "invalid", detail: "/etc/ssh/sshd_config: line 7: <b>Bad</b> option" }, accessUnit: "ssh.service", autostart: "no" };
    await ask("reboot");
    check("maintenance: a risk is named with the words of sshd", flat(at("risk")).includes("mistake in the SSH settings") && flat(at("risk")).includes("ssh.service does not start") && flat(at("risk")).includes("line 7: <b>Bad</b>") && page.count(`${at("risk")} b`) === 0, flat(at("risk")));
    check("maintenance: and needs a consent of its own", disabled("accept") && page.attr(at("decline"), "class").includes("primary"));
    await page.click(at("consent"));
    await page.click(at("accept"));
    await calm();
    check("maintenance: which goes to the server", changes().at(-1).request.accessLossAccepted === true, JSON.stringify(changes().at(-1)));
    await page.click(at("cancel-plan"));
    await calm();
    server.next.check_access_after_reboot = () => { throw { kind: "powerFailed", reason: "needsRoot", detail: "sudo: no" }; };
    await ask("reboot");
    check("maintenance: without root nothing can be sent", flat(at("forecast-failed")).includes("needs root rights") && disabled("accept"), flat(at("forecast-failed")));
    server.forecast = { config: { state: "unknown" }, accessUnit: null, autostart: "unknown" };
    await page.click(at("forecast-again"));
    await calm();
    check("maintenance: what is not known is said and does not forbid", page.count(at("forecast-unknown")) === 2 && page.count(at("risk")) === 0 && !disabled("accept"));
    await page.click(at("decline"));

    // После отказа ответить на вопрос проверку предлагают повторить; перезагрузка снаружи закрывает вопрос.
    server.forecast = { config: { state: "valid" }, accessUnit: "ssh.service", autostart: "yes" };
    server.next.check_access_after_reboot = () => { throw { kind: "hostKeyUnknown", host: "localhost", port: 2221, keyType: "Ed25519", fingerprint: "SHA256:POWER" }; };
    await page.click(at("ask-reboot"));
    await page.click(refuse);
    await calm();
    check("maintenance: a cancelled check is offered again and nothing can be sent", page.count(at("forecast-cancelled")) === 1 && page.count(at("forecast-reading")) === 0 && disabled("accept"), flat(at("dialog")));
    await page.click(at("forecast-again"));
    await calm();
    check("maintenance: and gives an answer then", page.count(at("forecast-safe")) === 1 && !disabled("accept"));
    server.power.boot = { bootId: "outside", initStarted: "5" };
    await page.wake();
    await calm();
    check("maintenance: a question about the previous boot is closed", page.count(at("dialog")) === 0 && flat(at("notice")).includes("has booted again"), flat(at("notice")));
    await refresh();
    check("maintenance: and does not come back by itself", page.count(at("dialog")) === 0);
    server.power.boot = { bootId: "one", initStarted: "5" };
    await refresh();

    // Без logind — только сразу; занятый менеджер — никак.
    server.forecast = { config: { state: "valid" }, accessUnit: "ssh.service", autostart: "yes" };
    Object.assign(server.power, { keepsTime: false, plan: { state: "unknown" }, work: { status: "busy", program: "apt-get" } });
    await refresh();
    check("maintenance: a server that keeps no time says so", flat(at("no-timer")).includes("only be rebooted or shut down at once"), flat(at("no-timer")));
    await ask("reboot");
    check("maintenance: working packages forbid a reboot", disabled("accept") && notes().includes("half installed") && page.count(at("delay")) === 0 && flat(at("accept")) === "Reboot", notes());
    await page.click(at("decline"));
    server.power.work = { status: "idle" };
    await refresh();

    // Очистки.
    await page.click(at("read-sizes"));
    await calm();
    check("maintenance: every cleanup has its size", flat(cleanup("journal", "taken")) === "900 MB taken" && flat(cleanup("packages", "taken")) === "50 MB taken" && flat(cleanup("containers", "taken")) === "2 images without a name, build cache 49.15kB", page.texts(at("taken")).join());
    await page.click(cleanup("journal", "clean"));
    check("maintenance: the question tells what stays", flat('[data-shell="confirm"]').includes("larger than 200 MB") && flat('[data-shell="confirm"]').includes("newest records always stays") && flat('[data-shell="confirm"]').includes("deleted for good"), flat('[data-shell="confirm"]'));
    await page.click('[data-shell="confirm-no"]');
    check("maintenance: a refusal cleans nothing", server.argsOf("run_cleanup").length === 0);
    await page.click(cleanup("journal", "clean"));
    server.hold("run_cleanup");
    await page.click('[data-shell="confirm-yes"]');
    check("maintenance: one cleanup at a time", flat(cleanup("journal", "cleaning")) === "Cleaning up…" && page.attr(cleanup("packages", "clean"), "disabled") !== null);
    // Приложение ещё работает на сервере: сразу перезагрузить нельзя.
    await ask("reboot");
    check("maintenance: a reboot at once waits for the work of the app", disabled("accept") && notes().includes("still doing other work"), notes());
    await page.click(at("decline"));
    server.release("run_cleanup");
    await calm();
    check("maintenance: the freed space is measured", flat(cleanup("journal", "clean-outcome")) === "700 MB freed. 200 MB left." && flat(cleanup("journal", "taken")) === "200 MB taken" && server.argsOf("run_cleanup").at(-1).job.keepMegabytes === 200, flat(cleanup("journal", "clean-outcome")));
    server.next.run_cleanup = () => ({ outcome: "measured", beforeBytes: 4096, afterBytes: 4096 });
    await page.click(cleanup("packages", "clean"));
    await page.click('[data-shell="confirm-yes"]');
    await calm();
    check("maintenance: a cleanup without a gain is not a success", flat(cleanup("packages", "clean-outcome")).startsWith("No space was freed"), flat(cleanup("packages", "clean-outcome")));
    server.next.run_cleanup = () => { throw { kind: "cleanupFailed", reason: "busy", detail: "unattended-upgr" }; };
    await page.click(cleanup("packages", "clean"));
    await page.click('[data-shell="confirm-yes"]');
    await calm();
    check("maintenance: a refusal is named", flat(cleanup("packages", "clean-failed")).includes("nothing was deleted") && flat(cleanup("packages", "clean-failed")).includes("unattended-upgr"), flat(cleanup("packages", "clean-failed")));
    await page.click(cleanup("containers", "clean"));
    check("maintenance: what of the images stays is told", flat('[data-shell="confirm"]').includes("Named images, containers, volumes and networks stay") && flat('[data-shell="confirm"]').includes("next build will take longer"), flat('[data-shell="confirm"]'));
    await page.click('[data-shell="confirm-yes"]');
    await calm();
    check("maintenance: the words of Docker are kept and the sizes read again", flat(cleanup("containers", "clean-outcome")).includes("The images freed 12.5MB") && flat(cleanup("containers", "taken")).startsWith("0 images") && server.argsOf("get_cleanup_sizes").length === 2, flat(cleanup("containers", "clean-outcome")));
    server.next.run_cleanup = () => ({ outcome: "unknown", detail: "broken pipe" });
    await page.click(cleanup("containers", "clean"));
    await page.click('[data-shell="confirm-yes"]');
    await calm();
    check("maintenance: a lost answer is unknown and nothing is sent again", flat(cleanup("containers", "clean-outcome")).includes("is unknown") && server.argsOf("run_cleanup").length === 5, flat(cleanup("containers", "clean-outcome")));
    server.cleanup = { gap: { reason: "needsRoot", detail: "sudo: no" }, journalBytes: null, manager: "", packagesBytes: null, containers: null, containersClosed: false, containersDetail: "docker: <b>down</b>" };
    await page.click(at("read-sizes"));
    await calm();
    check("maintenance: what was not read is not empty", flat(at("sizes-gap")).includes("needs root rights") && page.text(at("containers-silent")).includes("<b>down</b>") && page.count(at("no-cleanups")) === 0 && page.count(at("clean")) === 0, flat(at("cleanup")));
    Object.assign(server.cleanup, { containersClosed: true, containersDetail: "" });
    await page.click(at("read-sizes"));
    await calm();
    check("maintenance: a Docker closed for the user is told so", flat(at("containers-closed")).includes("answers only root") && page.count(at("containers-silent")) === 0, flat(at("cleanup")));

    // Перезагрузка сразу: ожидание у своего сервера и новая загрузка.
    await ask("reboot");
    await page.click(at("accept"));
    await calm();
    check("maintenance: the app waits for the server that left", page.attr(at("away"), "data-maintenance-phase") === "waiting" && page.count(at("power")) === 0, flat(at("away")));
    const reads = server.argsOf("get_power_state").length;
    await page.click('[data-tab="s2"]');
    await page.click('[data-shell="connect"]');
    await until(() => page.count('[data-maintenance-server="s2"]') === 1 && page.count(at("power")) === 1, "the second server");
    check("maintenance: another server is not waited for", page.count(at("away")) === 0);
    await until(() => server.argsOf("probe_boot").length >= 1, "the first question to the server", 9000);
    await page.click('[data-tab="s1"]');
    await until(() => page.count('[data-maintenance-server="s1"]') === 1, "the first server");
    check("maintenance: the same boot is not a return", page.attr(at("away"), "data-maintenance-phase") === "waiting" && server.argsOf("probe_boot").every(({ serverId }) => serverId === "s1") && server.argsOf("get_power_state").filter(({ serverId }) => serverId === "s1").length <= reads);
    server.power.boot = { bootId: "one", initStarted: "77" };
    await until(() => page.count(at("power")) === 1, "the server to come back", 9000);
    check("maintenance: a new boot is", flat(at("notice")).includes("has booted again") && page.count(at("away")) === 0, flat(at("notice")));

    // Не ждать; выключение; связь по просьбе.
    await ask("reboot");
    await page.click(at("accept"));
    await calm();
    await page.click(at("away-stop"));
    server.next.probe_boot = () => { throw server.connectionFailure("timeout", "s1", "timed out"); };
    await page.click(at("away-check"));
    await calm();
    check("maintenance: a silent server is told as silent", page.attr(at("away"), "data-maintenance-phase") === "stopped" && flat(at("away-silent")).includes("does not answer"), flat(at("away-silent")));
    await page.click(at("away-check"));
    await calm();
    check("maintenance: the old boot answers and is called so", flat(at("notice")).includes("has not booted again") && page.count(at("away")) === 1, flat(at("notice")));
    await page.click(at("away-back"));
    await calm();
    check("maintenance: and the section can be opened again", page.count(at("power")) === 1 && page.count(at("away")) === 0, flat(at("body")));
    await ask("reboot");
    await page.click(at("accept"));
    await calm();
    await page.click(at("away-stop"));
    check("maintenance: before an answer there is nothing to go back to", page.count(at("away-back")) === 0);
    server.power.boot = { bootId: "two", initStarted: "5" };
    await page.click(at("away-check"));
    await calm();
    check("maintenance: a check finds the new one", page.count(at("power")) === 1, flat(at("body")));
    await ask("power-off");
    await page.click(at("accept"));
    await calm();
    check("maintenance: a server that is turned off is not waited for", page.attr(at("away"), "data-maintenance-phase") === "off" && page.count(at("away-wait")) === 0 && flat(at("away-text")).includes("When it is turned on again"), flat(at("away")));
    server.power.boot = { bootId: "three", initStarted: "5" };
    await page.click(at("away-check"));
    await calm();
    await page.click(at("to-services"));
    await until(() => page.count('[data-section="services"][aria-selected=true]') === 1, "the services");
    check("maintenance: services are restarted in their own section", true);
    page.close();
  }

  /** «Обновления безопасности»: чему верить, что ставить, что перезапустить и ставится ли само. */
  async function securityScenarios() {
    const page = await openFrame("security", '[data-shell="connect"]');
    const { fake: server } = page;
    const at = (name) => `[data-security="${name}"]`;
    const flat = (selector) => page.text(selector).replace(/\s+/g, " ").trim();
    const calm = async () => { await until(() => server.busy() === 0, "the backend to answer"); await pause(60); };
    const refresh = async () => { await page.click(at("refresh")); await calm(); };
    const verdict = () => page.attr("[data-security-verdict]", "data-security-verdict");
    const said = () => flat("[data-security-verdict]");
    const warnings = () => page.attrs("[data-security-warning]", "data-security-warning").join();
    const problems = () => page.attrs("[data-security-problem]", "data-security-problem").join();
    const auto = () => page.attr("[data-security-auto]", "data-security-auto");
    const plans = () => server.argsOf("plan_package_change");
    const { updates } = server.security;
    const day = 86400;

    server.next.get_security_state = () => { throw { kind: "message", message: "<b>no</b> answer" }; };
    await page.click('[data-shell="connect"]');
    await until(() => page.count(at("failed")) === 1, "the failed first reading");
    check("security: a failed reading is told as text", page.text(at("failed")).includes("<b>no</b>"), page.text(at("failed")));
    await page.click(at("retry"));
    await until(() => page.count(at("fixes")) === 1, "the state");
    await calm();

    // Исправления, которые ждут.
    check("security: waiting fixes are named with both versions", verdict() === "waiting" && said() === "2 security fixes are waiting to be installed" && page.attrs("[data-security-fix]", "data-security-fix").join() === "libssl3,mysql-server" && flat('[data-security-fix="libssl3"]').includes("3.0.14 → 3.0.15"), flat(at("fixes")));
    check("security: a held one is told apart, other updates are counted", flat('[data-security-fix="mysql-server"]').includes("held by the administrator") && !flat('[data-security-fix="libssl3"]').includes("held") && flat(at("others")) === "Besides them: 5 updates. They are not about security.", flat(at("others")));
    check("security: a live source and fresh lists are not warned about", warnings() === "" && page.count(at("lists")) === 1, warnings());

    // «Их нет» — только с основанием.
    updates.fixes = [];
    updates.others = 0;
    await refresh();
    check("security: no fixes is said calmly", verdict() === "none" && said() === "All fixes the server knows about are installed" && page.attr("[data-security-verdict]", "class").includes("calm") && page.count(at("install")) === 0 && page.count(at("others")) === 0, said());
    updates.listsUpdatedAt = server.security.now - 40 * day;
    updates.sourceChangedAt = server.security.now - 41 * day;
    await refresh();
    check("security: old lists are warned about, but the source is not blamed", warnings() === "lists" && !page.attr("[data-security-verdict]", "class").includes("calm"), warnings());
    updates.listsUpdatedAt = server.security.now;
    await refresh();
    check("security: a source that stopped changing is", warnings() === "source" && flat('[data-security-warning="source"]').includes("have probably stopped"), flat('[data-security-warning="source"]'));
    updates.sourceChangedAt = server.security.now - day;
    for (const [answer, words] of [["noLists", "has never loaded the repository lists"], ["noSource", "no source of security fixes"], ["unread", "did not answer about updates"]]) {
      updates.answer = answer;
      updates.detail = answer === "unread" ? "E: <i>Malformed</i> entry" : "";
      updates.listsUpdatedAt = answer === "noLists" ? null : server.security.now;
      await refresh();
      check(`security: '${answer}' is not called zero`, verdict() === answer && said().includes(words) && !said().includes("are installed"), said());
    }
    Object.assign(updates, { answer: "noSource", others: 12 });
    await refresh();
    check("security: without a source other updates are not called harmless", flat(at("others")) === "12 updates", flat(at("others")));
    updates.others = 5;
    check("security: the words of the manager are shown as text", flat(at("detail")).includes("<i>Malformed</i>") && page.count(`${at("detail")} i`) === 0, flat(at("detail")));
    updates.detail = "";
    updates.answer = "known";
    await refresh();

    // Программы со старыми файлами.
    const programs = () => page.attrs("[data-security-program]", "data-security-program").join();
    check("security: programs with old files start with the services", programs() === "nginx,crond,<b>bash</b>,systemd" && page.count("[data-security-program] b") === 0, programs());
    check("security: only a service of the system has a way to it", page.count(at("to-service")) === 1 && flat('[data-security-program="systemd"]').includes("only a reboot") && flat('[data-security-program="crond"]').includes("restart it yourself"), flat(at("outdated")));
    check("security: a service is named with its program and files", flat('[data-security-program="nginx"]').includes("nginx.service") && flat('[data-security-program="nginx"]').includes("nginx, 3 processes") && flat('[data-security-program="nginx"]').includes("/usr/lib/a.so, /usr/lib/b.so, /usr/lib/c.so and 1 more"), flat('[data-security-program="nginx"]'));
    server.outdated = { complete: false, gap: { reason: "passwordMissing", detail: "" }, programs: [] };
    await refresh();
    check("security: what root did not read is not called clean", flat(at("gap")).includes("no saved sudo password") && page.count(at("none-seen")) === 1 && page.count(at("no-outdated")) === 0, flat(at("outdated")));
    server.outdated = { complete: false, gap: null, programs: [] };
    await page.click(at("outdated-again"));
    await calm();
    check("security: neither is a part that the server did not let be read", flat(at("gap")).includes("Not all processes"), flat(at("gap")));
    server.outdated = { complete: true, gap: null, programs: [] };
    await page.click(at("outdated-again"));
    await calm();
    check("security: a whole answer without programs is", page.count(at("no-outdated")) === 1 && page.count(at("gap")) === 0, flat(at("outdated")));
    server.next.get_outdated_programs = () => { throw { kind: "message", message: "timed out" }; };
    await page.click(at("outdated-again"));
    await calm();
    check("security: a failed check says so and keeps the rest of the screen", page.count(at("outdated-failed")) === 1 && page.count(at("fixes")) === 1, flat(at("outdated")));

    // Автоматические обновления.
    check("security: what is in the way of automatic updates is named", auto() === "blocked" && problems() === "switchedOff,timerOff" && flat('[data-security-problem="timerOff"]').includes("apt-daily-upgrade.timer") && page.count(at("auto-off")) === 0, problems());
    await page.click(at("auto-on"));
    check("security: turning on asks first and tells about reboots", page.text('[data-shell="confirm"]').includes("does not reboot by itself") && server.argsOf("set_auto_updates").length === 0, page.text('[data-shell="confirm"]'));
    await page.click('[data-shell="confirm-no"]');
    check("security: a refusal sends nothing", server.argsOf("set_auto_updates").length === 0);
    await page.click(at("auto-on"));
    await page.click('[data-shell="confirm-yes"]');
    await calm();
    check("security: settings without a schedule are not a success", page.attr(at("notice"), "role") === "alert" && flat(at("notice")).includes("will not be installed yet") && flat(at("notice")).includes("apt-daily-upgrade.timer") && problems() === "timerOff", flat(at("notice")));
    server.security.autoUpdates.problems = [];
    server.security.autoUpdates.reboots = true;
    server.security.autoUpdates.rebootTime = "02:00";
    await refresh();
    check("security: working updates are told with the last run and the reboot", auto() === "works" && flat(at("auto-reboot")).includes("by itself at 02:00") && flat(at("last-run")).includes("last finished without errors") && page.count(at("auto-on")) === 0, flat(at("auto")));
    Object.assign(server.security.autoUpdates, { skippedSources: ["noble-apps-security"], skippedPackages: ["linux-", "<b>"] });
    await refresh();
    const limits = () => page.texts(at("auto-limit")).join(" | ");
    check("security: what the program leaves out is told", auto() === "works" && limits().includes("noble-apps-security") && limits().includes("linux-, <b>") && page.count(`${at("auto-limit")} b`) === 0, limits());
    Object.assign(server.security.autoUpdates, { problems: [{ kind: "sourcesExcluded" }], skippedPackages: [] });
    await refresh();
    check("security: a program without an allowed source does not work", auto() === "blocked" && problems() === "sourcesExcluded" && page.count(at("auto-limit")) === 0 && page.count(at("auto-on")) === 0, flat(at("auto")));
    Object.assign(server.security.autoUpdates, { problems: [], skippedSources: [] });
    server.autoOverride = "/etc/apt/apt.conf.d/99local";
    await page.click(at("auto-off"));
    await page.click('[data-shell="confirm-yes"]');
    await calm();
    check("security: the file that cancels the setting is named", flat(at("notice")).includes("99local cancels it") && auto() === "works", flat(at("notice")));
    server.autoOverride = null;
    server.next.set_auto_updates = () => { throw { kind: "securityFailed", reason: "needsRoot", detail: "ann is not in the <b>sudoers</b> file" }; };
    await page.click(at("auto-off"));
    await page.click('[data-shell="confirm-yes"]');
    await calm();
    check("security: a refusal is named with the words of the server", flat(at("notice")).includes("Only root can change") && flat(at("notice")).includes("<b>sudoers</b>"), flat(at("notice")));
    await page.click(at("auto-off"));
    await page.click('[data-shell="confirm-yes"]');
    await calm();
    check("security: turning off is told by what was read", flat(at("notice")).includes("Automatic updates are off") && auto() === "blocked", flat(at("notice")));

    // Выпуск, перезагрузка, другие менеджеры.
    check("security: without a date from the server none is named", page.attr("[data-security-support]", "data-security-support") === "unknown");
    server.security.support = { release: "Debian GNU/Linux 12 (bookworm)", ends: "2026-07-11", extendedEnds: "2028-06-30" };
    server.security.reboot = { state: "needed", running: "6.1.0-9-amd64", reason: { kind: "flag", packages: ["libc6"] } };
    await refresh();
    check("security: extended support is told from regular", flat("[data-security-support]") === "Regular support ended on July 11, 2026, extended support lasts until June 30, 2028." && page.attr("[data-security-support]", "data-security-support") === "extended", flat("[data-security-support]"));
    server.security.support = { release: "Ubuntu 25.10", ends: "2026-07-09", extendedEnds: null };
    await refresh();
    check("security: an unsupported release is told so", flat("[data-security-support]").includes("only with paid support"), flat("[data-security-support]"));
    check("security: a needed reboot is told", flat(at("reboot")).includes("libc6") && page.count(at("to-maintenance")) === 1, flat(at("reboot")));
    const known = structuredClone(server.security);
    Object.assign(server.security, { manager: "apk", managerName: "apk", autoUpdates: null, updates: { ...updates, answer: "untold", others: 5, sourceChangedAt: null } });
    await refresh();
    check("security: Alpine tells the count and that nothing more is known", verdict() === "untold" && flat(at("others")) === "5 updates" && page.count(at("auto")) === 0 && page.count(at("install")) === 0, flat(at("fixes")));
    Object.assign(server.security, { manager: null, managerName: "dnf", updates: null });
    await refresh();
    check("security: another manager is named, and the programs are still shown", verdict() === "unsupported" && said().includes("dnf") && page.count(at("outdated")) === 1, said());
    Object.assign(server.security, known);

    // Установка идёт через «Пакеты»: план, согласие, исход.
    server.security.updates.fixes = [{ name: "libssl3", from: "3.0.14", to: "3.0.15", held: false }, { name: "mysql-server", from: "8.0", to: "8.4", held: true }];
    server.outdated = { complete: true, gap: null, programs: [{ owner: { kind: "service", unit: { name: "nginx.service", user: false } }, name: "nginx", processes: 1, files: ["/usr/lib/a.so"] }] };
    await refresh();
    await page.click(at("install"));
    await until(() => page.count('[data-packages="plan"]') === 1, "the plan of the fixes");
    await calm();
    check("security: installing the fixes asks in the packages section with a plan", JSON.stringify(plans().at(-1).change) === JSON.stringify({ kind: "upgradeSecurity" }) && plans().length === 1 && page.text('[data-packages="plan"] h2') === "Install the security fixes?" && server.argsOf("run_package_change").length === 0, JSON.stringify(plans()));
    check("security: the plan has only the fixes and names the held one", page.attrs("[data-packages-planned]", "data-packages-planned").join() === "libssl3" && page.text('[data-packages="staying"]').includes("mysql-server (held)"), page.text('[data-packages="plan"]'));
    await page.click('[data-packages="accept"]');
    await calm();
    check("security: the outcome is told there", page.text('[data-packages="notice"]').includes("The fixes are installed: 1 package is updated."), page.text('[data-packages="notice"]'));
    await page.click('[data-section="security"]');
    await calm();
    const reads = server.argsOf("get_outdated_programs").length;
    await page.click('[data-section="packages"]');
    await calm();
    check("security: the question does not come back with the section", page.count('[data-packages="plan"]') === 0 && plans().length === 1);
    await page.click('[data-section="security"]');
    await calm();
    check("security: coming back reads the programs again", server.argsOf("get_outdated_programs").length === reads + 1);
    server.security.autoUpdates = { installed: false, switchedOn: false, problems: [{ kind: "programMissing" }], lastRunAt: null, reboots: false, rebootTime: null, skippedSources: [], skippedPackages: [], onlyPackages: [] };
    await refresh();
    check("security: without the program there is nothing to turn on", page.count(at("auto-on")) === 0 && page.count(at("auto-reboot")) === 0 && flat(at("last-run")).includes("no record"), flat(at("auto")));
    await page.click(at("auto-install"));
    await until(() => page.count('[data-packages="plan"]') === 1, "the plan of the program");
    check("security: the missing program is installed by a plan too", plans().at(-1).change.kind === "install" && plans().at(-1).change.name === "unattended-upgrades", JSON.stringify(plans().at(-1)));
    await page.click('[data-packages="decline"]');
    await page.click('[data-section="security"]');
    await calm();
    await page.click(at("to-service"));
    await until(() => page.count('[data-section="services"][aria-selected=true]') === 1, "the services");
    await calm();
    check("security: a service opens in its own section with a search", page.value('[data-services="search"]') === "nginx.service", page.value('[data-services="search"]'));

    // Другой сервер: опоздавший ответ первого не показан.
    await page.click('[data-section="security"]');
    await calm();
    server.hold("get_security_state");
    await page.click(at("refresh"));
    await page.click('[data-tab="s2"]');
    await until(() => page.count('[data-shell="connect"]') === 1, "the second tab");
    server.release("get_security_state");
    await page.click('[data-shell="connect"]');
    await until(() => page.count('[data-security-server="s2"]') === 1, "the second server");
    await calm();
    check("security: every server has its own screen", page.count(at("notice")) === 0 && server.argsOf("get_security_state").at(-1).serverId === "s2");
    page.close();
  }

  /** Нижняя панель: вкладки, вид, высота, вопросы при закрытии, терминал и журналы. */
  async function dockScenarios() {
    const page = await openFrame("dock", '[data-shell="connect"]');
    const { fake: server } = page;
    const calm = async () => { await until(() => server.busy() === 0, "the backend to answer"); await pause(120); };
    const shell = (name) => `[data-shell="${name}"]`;
    const pane = (kind, name) => `[data-${kind}="pane"]:not([style*="none"]) [data-${kind}="${name}"]`;
    const titles = () => page.texts("[data-dock-tab]").join(" | ");
    // Второй терминал в наборе закрывается, поэтому сеанс — первый, а не последний.
    const session = () => server.argsOf("start_terminal")[0].request.sessionId;
    const print = async (data) => { server.emit("terminal-output", { sessionId: session(), data, size: data.length }); await pause(80); };
    const log = async (text, dropped = 0) => { server.emit("log-stream-output", { sessionId: server.logs.session, text, dropped }); await pause(80); };
    const lines = () => page.texts(pane("logs", "line"));
    const keydown = async (key, init = {}) => { page.window.dispatchEvent(new KeyboardEvent("keydown", { key, bubbles: true, cancelable: true, ...init })); await pause(); };
    const paste = async (text) => {
      const event = new Event("paste", { bubbles: true, cancelable: true });
      event.clipboardData = { getData: () => text };
      page.find(`${pane("terminal", "screen")} textarea`).dispatchEvent(event);
      await pause();
    };
    const typed = () => server.argsOf("terminal_input").map(({ data }) => data).join("");
    await page.click(shell("connect"));
    await calm();

    // Терминал: раздел остаётся на месте, вывод подтверждён, скрытый терминал ничего не теряет.
    await page.click('[data-section="terminal"]');
    await until(() => page.count(".xterm-rows") === 1 && server.argsOf("start_terminal").length === 1, "the terminal");
    await calm();
    check("dock: the terminal opens under the section", page.count('[data-section="overview"][aria-selected=true]') === 1 && titles() === "Terminal" && page.text('[data-section="terminal"] [data-shell="opened"]') === "1", titles());
    await print("first line\r\n");
    check("dock: shown output is confirmed", server.argsOf("terminal_seen").at(-1)?.size === 12, JSON.stringify(server.argsOf("terminal_seen")));
    await page.click(shell("dock-collapse"));
    check("dock: a collapsed panel leaves its count in the bottom line", page.find(shell("dock")).offsetHeight === 0 && page.text(shell("dock-toggle")).includes("1"));
    await print("printed while hidden\r\n");
    check("dock: hidden output is confirmed too, or the program would stop", server.argsOf("terminal_seen").length === 2);
    await keydown("`", { code: "Backquote", ctrlKey: true });
    await pause(150);
    check("dock: Ctrl+` brings the panel back with everything printed", page.text(".xterm-rows").includes("first line") && page.text(".xterm-rows").includes("printed while hidden"), page.text(".xterm-rows").trim());

    // Вставка: несколько строк сначала показаны.
    await paste("ls -la");
    check("dock: one pasted line goes at once", typed() === "ls -la", typed());
    await paste("rm -r build\necho done\n");
    check("dock: several lines are shown before they run", page.text(shell("confirm")).includes("rm -r build") && typed() === "ls -la", page.text(shell("confirm")));
    await page.click(shell("confirm-no"));
    check("dock: refused lines are not sent", typed() === "ls -la");
    await print("\u001b[?2004h");
    await paste("a\nb");
    check("dock: a program that knows a paste gets it as it is", typed().includes("\u001b[200~a") && page.count(shell("confirm")) === 0, JSON.stringify(typed()));

    // Буфер обмена: меню по правому щелчку, клавиши, отказ системы, программа с мышью.
    const { select, rightClick, item, reason, selected } = terminalMouse(page);
    const clipboard = server.clipboard;
    const failure = () => page.text(pane("terminal", "clipboard-failed"));
    const clipboardCalls = () => server.calls.filter(({ command }) => command.startsWith("plugin:clipboard-manager|")).length;
    await print("\u001b[?2004l");
    await rightClick("first line");
    check("dock: a right click opens the menu of the terminal", page.texts("[data-terminal=menu] [data-menu-item]").length === 4 && page.text(`${item("copy")} kbd`) === "Ctrl+Shift+C" && page.text(`${item("paste")} kbd`) === "Ctrl+Shift+V", page.text("[data-terminal=menu]"));
    check("dock: without a selection the menu says why nothing can be copied", reason("copy") === "Nothing is selected" && page.attr(item("copy"), "aria-disabled") === "true" && selected() === 0, reason("copy"));
    await page.click(item("copy"));
    check("dock: and copies nothing", clipboardCalls() === 0 && page.count("[data-terminal=menu]") === 1);
    await page.key("[data-terminal=menu]", "Escape");
    check("dock: Escape closes the menu and the input goes to the terminal again", page.count("[data-terminal=menu]") === 0 && page.find(".xterm-helper-textarea").matches(":focus"));
    await select("first line");
    await rightClick("printed while hidden");
    check("dock: a right click keeps the selection", selected() > 0 && reason("copy") === "", reason("copy"));
    await page.click(item("copy"));
    check("dock: the menu copies the selection and leaves it", clipboard.text === "first" && selected() > 0 && page.count("[data-terminal=menu]") === 0, clipboard.text);
    clipboard.text = "";
    const copyKeys = () => page.find(".xterm-helper-textarea").dispatchEvent(new KeyboardEvent("keydown", { key: "C", code: "KeyC", ctrlKey: true, shiftKey: true, bubbles: true, cancelable: true }));
    copyKeys(); await pause();
    check("dock: Ctrl+Shift+C copies the same", clipboard.text === "first", clipboard.text);
    clipboard.refused = true;
    copyKeys(); await pause();
    check("dock: a refused copy is told", failure().startsWith("Could not copy"), failure());
    await rightClick("first line");
    await page.click(item("paste"));
    check("dock: a refused paste is told", failure().startsWith("Could not paste"), failure());
    clipboard.refused = false;
    let sent = typed().length;
    clipboard.text = "uname -a";
    await rightClick("first line");
    await page.click(item("paste"));
    check("dock: the menu pastes, and the failure is gone", typed().slice(sent) === "uname -a" && failure() === "", JSON.stringify(typed().slice(sent)));
    sent = typed().length;
    clipboard.text = "rm -r build\necho done\n";
    await rightClick("first line");
    await page.click(item("paste"));
    check("dock: several lines pasted from the menu are shown before they run", page.text(shell("confirm")).includes("rm -r build") && typed().length === sent, page.text(shell("confirm")));
    await page.click(shell("confirm-no"));
    await rightClick("first line");
    await page.click(item("selectAll"));
    await rightClick("first line");
    await page.click(item("copy"));
    check("dock: everything can be selected from the menu", clipboard.text.includes("first line") && clipboard.text.includes("printed while hidden"), clipboard.text);
    await print("\u001b[?1000h\u001b[?1006h");
    sent = typed().length;
    await rightClick("first line");
    check("dock: a program with the mouse does not get the right click", page.count("[data-terminal=menu]") === 1 && typed().length === sent, JSON.stringify(typed().slice(sent)));
    await page.key("[data-terminal=menu]", "Escape");
    await select("printed while hidden", { altKey: true, shiftKey: true });
    await rightClick("first line");
    await page.click(item("copy"));
    check("dock: with the key held down its text is selected and copied", clipboard.text === "printed" && typed().length === sent, `${clipboard.text} ${JSON.stringify(typed().slice(sent))}`);
    await print("\u001b[?1000l\u001b[?1006l");
    const calls = clipboardCalls();
    await print("\u001b]52;c;c3RvbGVu\u0007\u001b]52;c;?\u0007");
    check("dock: a program on the server cannot reach the clipboard", clipboardCalls() === calls && clipboard.text === "printed" && typed().length === sent, JSON.stringify(typed().slice(sent)));

    // Высота: стрелки, мышь, пределы, развернуть.
    const height = () => page.rect(shell("dock")).height;
    const before = height();
    await page.key(shell("dock-edge"), "ArrowUp");
    check("dock: the arrow makes the panel taller and the height is saved", Math.round(height() - before) === 24 && server.settings.dockHeight === Math.round(height()), `${before} → ${height()}, saved ${server.settings.dockHeight}`);
    const edge = page.find(shell("dock-edge"));
    edge.setPointerCapture = () => undefined;
    const pointer = (type, y) => edge.dispatchEvent(new PointerEvent(type, { bubbles: true, button: 0, pointerId: 1, clientY: y }));
    pointer("pointerdown", 400); pointer("pointermove", 460); await pause(); pointer("pointerup", 460); await pause();
    check("dock: the mouse moves the edge", Math.round(before + 24 - height()) === 60, `${height()}`);
    pointer("pointerdown", 400); pointer("pointermove", -4000); await pause(); pointer("pointerup", -4000); await pause();
    check("dock: the section always keeps its place", page.rect(".screen").height >= 119, String(page.rect(".screen").height));
    await page.click(shell("dock-maximize"));
    check("dock: maximized, it takes the place of the section", page.find(".screen").offsetHeight === 0 && height() > 500, String(height()));
    await page.click('[data-section="overview"]');
    check("dock: going to a section uncovers it", page.find(".screen").offsetHeight > 0 && page.count("[data-dock-tab]") === 1);

    // Закрытие: простаивающая оболочка закрывается сразу, о программе спрашивают один раз.
    await page.click(shell("dock-new"));
    await until(() => server.argsOf("start_terminal").length === 2, "the second terminal");
    await calm();
    check("dock: another terminal of the same server is told apart", titles() === "Terminal | Terminal 2", titles());
    await page.click("[data-dock-tab]:last-child .close");
    await calm();
    check("dock: an idle shell closes without a question", titles() === "Terminal" && server.argsOf("close_terminal").length === 1, titles());
    server.terminalJob = { state: "running", name: "vim" };
    await page.click("[data-dock-tab] .close");
    await calm();
    check("dock: a running program is named before it is interrupted", page.text(shell("confirm")).includes("vim"), page.text(shell("confirm")));
    await page.click(shell("confirm-no"));
    check("dock: the refusal keeps it running", titles() === "Terminal" && server.argsOf("close_terminal").length === 1);

    // Другой сервер: его панель пуста, а терминал первого работает и ничего не теряет.
    const focused = () => page.window.document.activeElement;
    const inTerminal = () => focused()?.classList.contains("xterm-helper-textarea") ?? false;
    const elsewhere = `${shell("dock-elsewhere")} button`;
    const otherTabs = () => page.attrs(`${shell("dock-elsewhere")} [data-menu-item]`, "aria-label").join(" | ");
    const typedBefore = typed().length;
    const seen = server.argsOf("terminal_seen").length;
    page.find(tab("s2")).focus();
    await page.key(tab("s2"), "Enter");
    await calm();
    check("dock: another server shows no terminal of the first one", page.count("[data-dock-tab]") === 0 && page.find(shell("dock")).offsetHeight === 0 && page.count(shell("dock-toggle")) === 0);
    check("dock: and says how many are open elsewhere", page.text(elsewhere).trim() === "On other servers: 1", page.text(elsewhere));
    await print("built meanwhile\r\n");
    check("dock: the output of a terminal on another server is confirmed", server.argsOf("terminal_seen").length === seen + 1);
    page.find(tab("s1")).focus();
    await page.key(tab("s1"), "Enter");
    await pause(100);
    check("dock: coming back shows the same terminal with everything printed", titles() === "Terminal" && page.text(".xterm-rows").includes("built meanwhile") && page.count(elsewhere) === 0, titles());
    check("dock: going to a server does not take the input into its terminal", focused() === page.find(tab("s1")) && typed().length === typedBefore, focused()?.className);
    await page.click("[data-dock-tab]");
    await pause(100);
    check("dock: the terminal the user chooses takes the input", inTerminal(), focused()?.className);
    // Через палитру: окно палитры возвращает фокус в терминал раньше, чем тот скрыт.
    const palette = async (query) => {
      await keydown("K", { code: "KeyK", ctrlKey: true, shiftKey: true });
      await page.fill("dialog[open] input", query);
      await page.key("dialog[open] input", "Enter");
    };
    const hiddenInput = focused();
    let lost = 0;
    hiddenInput.addEventListener("blur", () => { lost += 1; });
    const blurred = [];
    hiddenInput.blur = function blur() { blurred.push(page.attr(tab("s2"), "aria-selected")); page.window.HTMLElement.prototype.blur.call(this); };
    await palette("Other");
    check("dock: leaving through the palette takes the input from the terminal at once, without waiting for the browser", page.attr(tab("s2"), "aria-selected") === "true" && !inTerminal() && blurred.length === 1 && lost > 0, `${blurred.length} ${lost} ${focused()?.className}`);
    delete hiddenInput.blur;
    await page.click(tab("s1"));
    await page.click('[data-section="terminal"]');
    await pause(100);
    check("dock: the terminal chosen in the tree takes the input", inTerminal(), focused()?.className);
    // Вопрос о вставке не переживает ухода: строки не должны выполниться там, где их не видно.
    server.emit("terminal-output", { sessionId: session(), data: "\u001b[?2004l", size: 8 });
    await pause(80);
    const beforePaste = typed().length;
    await paste("rm -r build\nls\n");
    await palette("Other");
    const left = page.attr(tab("s2"), "aria-selected") === "true";
    await page.click(shell("confirm-yes"));
    await pause(100);
    check("dock: agreed lines are not pasted into a terminal that is no longer shown", left && typed().length === beforePaste, `${left} ${JSON.stringify(typed().slice(beforePaste))}`);
    await page.click(tab("s1"));
    await page.click("[data-dock-tab]");
    await pause(100);
    await keydown("`", { code: "Backquote", ctrlKey: true });
    page.find(tab("s1")).focus();
    await keydown("`", { code: "Backquote", ctrlKey: true });
    await pause(100);
    check("dock: Ctrl+` brings the panel back together with the input", inTerminal(), focused()?.className);

    // Свёрнута она только у своего сервера, а список ведёт прямо к терминалу.
    await page.click(shell("dock-collapse"));
    await page.click(tab("s2"));
    await page.click('[data-section="terminal"]');
    await until(() => server.argsOf("start_terminal").length === 3, "the terminal of the second server");
    await calm();
    check("dock: the panel collapsed on one server is open on another", page.find(shell("dock")).offsetHeight > 0 && page.text(`${pane("terminal", "screen")}`) !== "" && page.text('[data-terminal="pane"]:not([style*="none"]) .where strong') === "Other", page.text('[data-terminal="pane"]:not([style*="none"]) .where'));
    // Высоту меняют на другом сервере: терминал первого узнаёт новый размер, когда его покажут.
    const rowsOf = (sessionId) => server.argsOf("terminal_resize").filter((args) => args.sessionId === sessionId).at(-1)?.size.rows;
    const rowsBefore = page.count(`${pane("terminal", "screen")} .xterm-rows > div`);
    for (let less = 0; less < 3; less += 1) await page.key(shell("dock-edge"), "ArrowDown");
    await pause(150);
    const rowsAfter = page.count(`${pane("terminal", "screen")} .xterm-rows > div`);
    await page.click(tab("s1"));
    check("dock: and is still collapsed on the first", page.find(shell("dock")).offsetHeight === 0 && page.text(shell("dock-toggle")).includes("1"));
    await page.click(tab("s2"));
    await page.click(elsewhere);
    const list = page.rect(`${shell("dock-elsewhere")} [role=menu]`);
    check("dock: the list names the server of every tab and does not cover its button", otherTabs() === "Test · Terminal" && list.bottom <= page.rect(elsewhere).top && list.top >= 0, `${otherTabs()} ${list.bottom} / ${page.rect(elsewhere).top}`);
    await page.key(`${shell("dock-elsewhere")} [role=menu]`, "Escape");
    check("dock: Escape closes the list and gives the focus back", page.count(`${shell("dock-elsewhere")} [role=menu]`) === 0 && focused() === page.find(elsewhere));
    await page.click(elsewhere);
    await page.click(`${shell("dock-elsewhere")} [data-menu-item]`);
    await pause(100);
    check("dock: a terminal shown again learns the height changed on another server", rowsAfter < rowsBefore && rowsOf(session()) === rowsAfter, `${rowsBefore} → ${rowsAfter}, sent ${rowsOf(session())}`);
    for (let more = 0; more < 3; more += 1) await page.key(shell("dock-edge"), "ArrowUp");
    check("dock: a line of the list goes to the server, raises its panel and takes the input", page.attr(tab("s1"), "aria-selected") === "true" && titles() === "Terminal" && page.find(shell("dock")).offsetHeight > 0 && page.text(".xterm-rows").includes("built meanwhile") && inTerminal(), `${titles()} ${focused()?.className}`);
    await page.click('[data-shell="server-list"]');
    check("dock: the list of servers has no panel but leads to what is open", page.find(shell("dock")).offsetHeight === 0 && page.text(elsewhere).trim() === "Terminals and logs: 2", page.text(elsewhere));
    await page.click(elsewhere);
    check("dock: there the list has both servers", otherTabs() === "Test · Terminal | Other · Terminal", otherTabs());
    await page.key(`${shell("dock-elsewhere")} [role=menu]`, "Escape");
    await page.click(tab("s2"));

    // Открыт редактор: список виден, но от несохранённого текста не уводит и говорит почему.
    await page.click('[data-section="files"]');
    await page.click('[data-files-entry="etc"] [data-files="name"]');
    await page.dblclick('[data-files-entry="app.conf"] [data-files="name"]');
    await until(() => page.count('[data-files="editor-text"]') === 1, "the editor");
    await calm();
    await page.click(elsewhere);
    const held = `${shell("dock-elsewhere")} [data-menu-item]`;
    check("dock: with the editor open the list says why it leads nowhere", page.attr(held, "aria-disabled") === "true" && page.text(held).includes("Close the open window first"), page.text(held));
    await page.click(held);
    check("dock: and the editor stays", page.attr(tab("s2"), "aria-selected") === "true" && page.count('[data-files="editor-text"]') === 1);
    await page.key(`${shell("dock-elsewhere")} [role=menu]`, "Escape");
    await page.click('[data-files="editor-close"]');
    await page.click('[data-section="overview"]');
    await calm();

    server.terminalJob = { state: "idle" };
    await page.click("[data-dock-tab] .close");
    await calm();
    check("dock: closing the last tab of one server leaves those of another", page.count("[data-dock-tab]") === 0 && page.text(elsewhere).trim() === "On other servers: 1" && server.argsOf("close_terminal").length === 2, page.text(elsewhere));
    // Дальше второй сервер подключат заново, и на нём не будет Docker.
    await page.click(".server-button");
    await page.click('[data-menu-item="disconnect"]');
    await calm();
    server.terminalJob = { state: "unknown" };
    await page.click(tab("s1"));
    await page.click(`${tab("s1")} .close`);
    await calm();
    check("dock: closing the tab of the server asks too when nothing is known", page.count(shell("confirm")) === 1 && page.text(shell("confirm")).includes("unknown"), page.text(shell("confirm")));
    await page.click(shell("confirm-no"));
    server.terminalJob = { state: "idle" };

    // Конец терминала: причина словами, прежний текст, новая оболочка в той же вкладке.
    await print("\u001b[?1003h\u001b[?1006hlast words\r\n");
    server.emit("terminal-closed", { sessionId: session(), end: { kind: "lost", detail: "" } });
    await pause(100);
    check("dock: a lost connection is told and the text stays", page.text(pane("terminal", "end")).includes("connection to the server is lost") && page.text(".xterm-rows").includes("first line"), page.text(pane("terminal", "end")));
    await rightClick("first line");
    check("dock: a terminal that has ended says why nothing can be pasted", reason("paste") === "The terminal is not open.", reason("paste"));
    await page.key("[data-terminal=menu]", "Escape");
    await page.click(pane("terminal", "again"));
    await until(() => server.argsOf("start_terminal").length === 4, "the new shell");
    await calm();
    check("dock: a new shell opens in the same tab under the old text", page.count(pane("terminal", "end")) === 0 && page.text(".xterm-rows").includes("first line") && titles() === "Terminal");
    const fresh = server.argsOf("start_terminal").at(-1).request;
    const sizes = server.argsOf("terminal_resize").filter(({ sessionId }) => sessionId === fresh.sessionId).map(({ size }) => size);
    check("dock: the new shell learns the size the screen took after the notice was gone", sizes.at(-1)?.rows > fresh.size.rows, `${JSON.stringify(sizes)} after ${fresh.size.rows} rows`);
    server.emit("terminal-output", { sessionId: fresh.sessionId, data: "$ fresh", size: 7 });
    await pause(100);
    const rows = [...page.find(".xterm-rows").children].map((row) => row.textContent.trimEnd()).filter(Boolean);
    check("dock: the new shell writes under the old text, not over it", rows.at(-1) === "$ fresh" && rows.at(-2) === "last words", rows.join(" | "));
    check("dock: and does not get the clicks of the program that is gone", !page.find(".xterm").classList.contains("enable-mouse-events"));

    // Журнал: строки, разметка, поиск, уровень, пауза, пропуски, обрыв.
    await page.click('[data-section="logs"]');
    await until(() => lines().length === 2, "the lines");
    check("dock: the system log says what it is", page.text(pane("logs", "origin")) === "systemd journal" && page.count(pane("logs", "level")) === 1 && page.count(pane("logs", "partial")) === 0, page.text(pane("logs", "origin")));
    await log("<img src=x onerror=alert(1)>\n\u001b[31mred\u001b[0m\n");
    check("dock: lines are shown as text", lines()[2] === "<img src=x onerror=alert(1)>" && lines()[3] === "red" && page.count(".log-text img") === 0, lines().join("|"));
    await page.fill(pane("logs", "search"), "ERROR");
    await pause();
    check("dock: the search counts what is found among the received lines", page.text(pane("logs", "found")).startsWith("2") && lines().length === 2, `${page.text(pane("logs", "found"))}: ${lines().join("|")}`);
    await page.fill(pane("logs", "search"), "");
    await page.click(pane("logs", "pause"));
    await log("while paused 1\nwhile paused 2\n");
    check("dock: a pause stops the showing, not the reading", lines().length === 4 && page.text(pane("logs", "pause")).includes("2 lines waiting"), page.text(pane("logs", "pause")));
    await page.click(pane("logs", "pause"));
    check("dock: and shows everything afterwards", lines().length === 6 && lines().at(-1) === "while paused 2", lines().join("|"));
    await log("after the gap\n", 40);
    check("dock: skipped lines are named", page.text('[data-logs-mark="dropped"]').startsWith("40 lines skipped"), page.text('[data-logs-mark="dropped"]'));
    await log(Array.from({ length: 500 }, (_, index) => `row ${index}`).join("\n") + "\n");
    await pause(100);
    const box = page.find(pane("logs", "text"));
    /** Последняя строка, которую видно целиком: за краем нарисован ещё запас. */
    const lastSeen = () => {
      const bottom = box.getBoundingClientRect().top + box.clientHeight + 1;
      return [...box.querySelectorAll('[data-logs="line"]')].filter((line) => line.getBoundingClientRect().bottom <= bottom).at(-1)?.textContent;
    };
    check("dock: the end of a long log is followed, and only what is seen is drawn", lastSeen() === "row 499" && lines().length < 120, `${lastSeen()}, ${lines().length} rows`);
    await log("row 500\nrow 501\n");
    await pause(100);
    check("dock: every next portion is followed too", lastSeen() === "row 501", lastSeen());
    box.scrollTop = 19 * 100;
    box.dispatchEvent(new Event("scroll"));
    await pause(100);
    const place = lines()[0];
    await log("newer\n");
    check("dock: new lines do not move what is being read", lines()[0] === place && box.scrollTop === 1900 && page.count(pane("logs", "to-end")) === 1, `${place} → ${lines()[0]}, ${box.scrollTop}`);
    await page.click(pane("logs", "to-end"));
    await pause(100);
    check("dock: the button goes to the last lines", lastSeen() === "newer", lastSeen());
    server.emit("log-stream-closed", { sessionId: server.logs.session, end: { kind: "lost", detail: "" } });
    await pause(100);
    const followed = server.argsOf("start_log_stream").length;
    check("dock: a lost log does not start again on its own", page.text(pane("logs", "end")).includes("lost") && followed === 1, page.text(pane("logs", "end")));
    await page.click(pane("logs", "resume"));
    await calm();
    await pause(100);
    check("dock: after it is continued the place is marked", page.count('[data-logs-mark="resumed"]') === 1 && server.argsOf("start_log_stream").length === 2);
    page.find(pane("logs", "level")).value = "error";
    page.find(pane("logs", "level")).selectedIndex = 2;
    page.find(pane("logs", "level")).dispatchEvent(new Event("change", { bubbles: true }));
    await calm();
    check("dock: the level is asked from the server", server.argsOf("start_log_stream").at(-1).request.log.level === "error" && lines().length === 2, JSON.stringify(server.argsOf("start_log_stream").at(-1).request.log));

    // Выбор журнала: службы, файлы, путь, причины.
    await page.click(pane("logs", "choose"));
    await keydown("`", { code: "Backquote", ctrlKey: true });
    check("dock: the panel does not collapse with its own window open", page.find('[data-logs="dialog"]').offsetHeight > 0);
    await page.click('[data-logs-kind="service"]');
    await until(() => page.count("[data-logs-choice]") === 2, "the services");
    await page.fill('[data-logs="typed"]', "nginx");
    await page.enter('[data-logs="typed"]');
    await calm();
    check("dock: a service is chosen in the same tab", JSON.stringify(server.argsOf("start_log_stream").at(-1).request.log) === '{"source":{"kind":"service","name":"nginx.service"},"lines":300,"since":null,"level":null}' && titles().includes("nginx.service"), JSON.stringify(server.argsOf("start_log_stream").at(-1).request.log));
    await page.click(pane("logs", "choose"));
    await page.click('[data-logs-kind="file"]');
    await until(() => page.count("[data-logs-choice]") === 2, "the files");
    check("dock: a file tells its size, and which one only root can read", page.texts("[data-logs-choice]")[0].includes("20 KB") && page.texts("[data-logs-choice]")[1].includes("only root") && page.count('[data-logs="incomplete"]') === 1, page.texts("[data-logs-choice]").join("|"));
    server.next.start_log_stream = () => { throw { kind: "logFailed", reason: "notFound", detail: "" }; };
    await page.fill('[data-logs="typed"]', "/srv/no.log");
    await page.enter('[data-logs="typed"]');
    await calm();
    check("dock: a file that is not there is not an empty log", page.text(pane("logs", "end")).includes("no such log") && page.count(pane("logs", "empty")) === 0 && page.count(pane("logs", "level")) === 0, page.text(pane("logs", "end")));
    // Неполный журнал не выдаёт себя за пустой.
    server.logs.partial = true;
    server.logs.text = "";
    await page.click(pane("logs", "choose"));
    await page.click('[data-logs-kind="system"]');
    await page.enter('[data-logs="submit"]');
    await calm();
    check("dock: a partial log says that the rest is not visible", page.count(pane("logs", "partial")) === 1 && page.text(pane("logs", "empty")).includes("not visible"), page.text(pane("logs", "empty")));

    // Отключение закрывает всё, что панель держала для этого сервера.
    await page.click('[data-section="overview"]');
    await page.click(".server-button");
    await page.click('[data-menu-item="disconnect"]');
    await calm();
    check("dock: a disconnected server leaves nothing in the panel", page.count("[data-dock-tab]") === 0 && page.find(shell("dock")).offsetHeight === 0 && page.count(shell("dock-toggle")) === 0);
    // Просьба открыть журнал подключает сервер.
    await page.click('[data-section="logs"]');
    await until(() => page.count("[data-dock-tab]") === 1, "the log of a disconnected server");
    check("dock: asking for a log connects the server", page.count(`${tab("s1")} .status-dot.connected`) === 1);

    // Источник, которого на сервере нет, виден вместе с причиной.
    Object.assign(server.capabilities, { docker: false, podman: false });
    await page.click(tab("s2"));
    await page.click('[data-section="logs"]');
    await until(() => page.count("[data-dock-tab]") === 1 && page.text(elsewhere).includes("1"), "the log of the second server");
    await calm();
    await page.click(pane("logs", "choose"));
    check("dock: a source the server does not have cannot be chosen, and the reason is told", page.find('[data-logs-kind="container"]').disabled && page.text('[data-logs="dialog"]').includes("Docker"), page.text('[data-logs="dialog"]'));
    await page.click('[data-logs="cancel"]');

    // Длинное имя журнала не растягивает вкладку, а сервер назван над журналом.
    server.containers = [{ name: "very-long-container-name-of-the-payment-gateway-worker-17", image: "nginx:1" }];
    Object.assign(server.capabilities, { docker: true });
    await page.click(tab("s1"));
    await page.click('[data-section="logs"]');
    await page.click(pane("logs", "choose"));
    await page.click('[data-logs-kind="container"]');
    await page.click("[data-logs-choice]");
    await calm();
    const above = page.find('[data-logs="pane"]:not([style*="none"]) .facts strong');
    check("dock: a long name of a log stays within its tab, and the server is named above the log", above.textContent === "Test" && above.clientWidth >= above.scrollWidth && page.rect("[data-dock-tab][aria-selected=true]").width <= 261, `${above.textContent}, ${page.rect("[data-dock-tab][aria-selected=true]").width}`);

    // Новый терминал открывается на показанном сервере, и кнопка его называет.
    await page.click(tab("s2"));
    check("dock: the new terminal button names the shown server", page.attr(shell("dock-new"), "aria-label") === "New terminal: Other", page.attr(shell("dock-new"), "aria-label"));

    // Закрытие приложения: один вопрос на программы всех серверов, и зависший ответ его не отменяет.
    const destroyed = () => server.calls.filter((call) => call.command === "plugin:window|destroy").length;
    const sessionOf = (serverId) => server.argsOf("start_terminal").filter(({ request }) => request.serverId === serverId).at(-1).request.sessionId;
    await page.click(shell("dock-new"));
    await until(() => server.argsOf("start_terminal").at(-1).request.serverId === "s2", "the terminal of the second server");
    await calm();
    await page.click(tab("s1"));
    await page.click('[data-section="terminal"]');
    await until(() => server.argsOf("start_terminal").at(-1).request.serverId === "s1", "the terminal of the first server");
    await calm();
    server.terminalJobs = { [sessionOf("s1")]: { state: "running", name: "vim" }, [sessionOf("s2")]: { state: "running", name: "top" } };
    server.emit("tauri://close-requested", null);
    await until(() => page.count(shell("confirm")) === 1, "the question before closing the app");
    const programs = page.text(shell("confirm"));
    check("dock: closing the app asks once and names the programs with their servers", programs.includes("vim (Test)") && programs.includes("top (Other)") && destroyed() === 0, programs);
    await page.click(shell("confirm-no"));
    check("dock: the refusal keeps the app and the terminals", destroyed() === 0 && page.count("[data-dock-tab]") === 2 && page.text(elsewhere).includes("2") && page.count(shell("confirm")) === 0);
    server.terminalJobs = {};
    server.emit("tauri://close-requested", null);
    await until(() => page.count(shell("confirm")) === 1, "the question about the connections");
    check("dock: idle shells are not named, only the connections", !/vim|top/.test(page.text(shell("confirm"))) && ["Test", "Other"].every((name) => page.text(shell("confirm")).includes(name)), page.text(shell("confirm")));
    await page.click(shell("confirm-no"));
    server.quitBySystem = true;
    server.emit("tauri://close-requested", null);
    await until(() => destroyed() === 1, "the app to close");
    check("dock: idle shells do not hold the end of the session", page.count(shell("confirm")) === 0);
    server.quitBySystem = false;

    // Наименьшее окно и много вкладок: всё достижимо и не вылезает за край.
    for (let more = 0; more < 8; more += 1) { await page.click(shell("dock-new")); await calm(); }
    // Терминал третьего сервера: дальше открытое есть на всех трёх.
    await page.click('[data-shell="server-list"]');
    await page.click('[data-server-open="s3"]');
    await calm();
    await page.click('[data-section="terminal"]');
    await until(() => server.argsOf("start_terminal").at(-1).request.serverId === "s3", "the terminal of the third server");
    await calm();
    await page.click(tab("s1"));
    page.window.frameElement.style.width = "640px";
    page.window.frameElement.style.height = "480px";
    await pause(400);
    const inside = (selector) => { const { left, right, top, bottom } = page.rect(selector); return left >= 0 && right <= 640 && top >= 0 && bottom <= 480; };
    const wide = page.window.document.documentElement.scrollWidth;
    check("dock: in the smallest window ten tabs and the buttons of the panel are within reach", page.count("[data-dock-tab]") === 10 && wide <= 640 && [shell("dock"), "[data-dock-tab][aria-selected=true]", shell("dock-new"), shell("dock-maximize"), shell("dock-collapse")].every(inside), `${page.count("[data-dock-tab]")} tabs, ${wide} px`);
    check("dock: the section over the panel keeps its place there and scrolls", page.rect(".screen").height >= 100 && page.rect(shell("dock")).height >= 100, `${page.rect(".screen").height} over ${page.rect(shell("dock")).height}`);
    // Идёт операция, и в нижней строке тесно: отмена и список остаются доступны.
    server.hold("get_overview");
    await page.click(tab("s2"));
    await until(() => page.count(shell("cancel-operation")) === 1, "the slow reading to show up", 6000);
    check("dock: a running operation can be cancelled there next to both buttons of the panel", [shell("cancel-operation"), elsewhere, shell("dock-toggle")].every(inside), page.text(".operation-bar"));
    await page.click(elsewhere);
    const long = page.find(`${shell("dock-elsewhere")} [role=menu]`);
    const small = long.getBoundingClientRect();
    const owners = [...new Set(otherTabs().split(" | ").map((name) => name.split(" · ")[0]))].join();
    check("dock: there a long list of two other servers scrolls and does not cover its button", owners === "Test,Third" && long.scrollHeight > long.clientHeight && small.top >= 0 && small.bottom <= page.rect(elsewhere).top && small.right <= 640 && page.window.document.documentElement.scrollWidth <= 640, `${owners} ${long.scrollHeight}/${long.clientHeight}, ${small.top}..${small.bottom} over ${page.rect(elsewhere).top}`);
    await page.key(`${shell("dock-elsewhere")} [role=menu]`, "End");
    const last = focused().getBoundingClientRect();
    check("dock: its last line is reached from the keyboard", focused().getAttribute("aria-label") === "Third · Terminal" && last.bottom <= small.bottom, `${focused().getAttribute("aria-label")} ${last.bottom}`);
    await page.key(`${shell("dock-elsewhere")} [role=menu]`, "Escape");
    // Журнал ввода не берёт: фокус встаёт на его вкладку, а не пропадает вместе с кнопкой меню.
    await page.click(elsewhere);
    const log1 = [...page.window.document.querySelectorAll(`${shell("dock-elsewhere")} [role=menuitem]`)].find((item) => item.querySelector("span span").textContent !== "Terminal" && !item.textContent.startsWith("Terminal"));
    log1.click();
    await pause(150);
    check("dock: a log chosen in the list gets the focus on its tab", focused().dataset.dockTab !== undefined && focused().getAttribute("aria-selected") === "true" && focused().dataset.dockKind === "logs", focused().outerHTML.slice(0, 120));
    page.close();
  }

  /** Наборы в своём кадре: они не зависят ни друг от друга, ни от общей страницы. */
  /** Форма сервера, хранилище паролей и вопросы операций. */
  async function serversScenarios() {
    const page = await openFrame("servers", '[data-server-open="s1"]');
    const { fake: server } = page;
    const calm = async () => { await until(() => server.busy() === 0, "the backend to answer"); await pause(120); };
    const form = (name) => `[data-server-form="${name}"]`;
    const field = (name) => `[data-server-field="${name}"]`;
    const vault = (name) => `[data-vault="${name}"]`;
    const secret = (name, part) => `[data-server-secret="${name}"] ${part}`;
    const saves = () => server.argsOf("save_server").map(({ draft }) => draft);
    const wrong = () => [...page.find(form("dialog")).querySelectorAll("[aria-invalid=true]")].map((element) => element.dataset.serverField).join();
    const flat = (selector) => page.text(selector).replace(/\s+/g, " ").trim();
    const escape = async () => { page.window.dispatchEvent(new KeyboardEvent("keydown", { key: "Escape", bubbles: true, cancelable: true })); await pause(); };
    /** Щелчок по затемнению: его получает сам <dialog>. */
    const outside = async (selector) => { page.find(selector).closest("dialog").dispatchEvent(new MouseEvent("mousedown", { bubbles: true })); await pause(); };
    /** Выбирает значение списка так, как это сделал бы пользователь. */
    const select = async (selector, value) => { const element = page.find(selector); element.value = value; element.dispatchEvent(new Event("change", { bubbles: true })); await pause(); };
    const act = async (id, action) => { if (!page.count("[data-server]")) await page.click('[data-shell="server-list"]'); await page.click(`[data-server="${id}"] [data-server-action="${action}"]`); await calm(); };
    const open = () => page.count(form("dialog")) === 1;

    // Новый сервер: пустые поля названы у полей, и ничего не отправлено.
    await page.click('[data-shell="add-server"]');
    await calm();
    // Форма выше окна кадра: поля прокручиваются, а кнопки стоят под ними.
    const [fields, footer] = [".content", "footer"].map((part) => page.rect(`${form("dialog")} ${part}`));
    check("server form: the fields scroll and never lie under the buttons", page.find(`${form("dialog")} .content`).scrollHeight > fields.height && fields.bottom <= footer.top + 1 && footer.bottom <= 700, `${fields.bottom} / ${footer.top}..${footer.bottom}`);
    await page.fill(field("port"), "");
    await page.click(form("save"));
    check("server form: every wrong field is named and nothing is sent", wrong() === "name,host,port" && saves().length === 0 && page.window.document.activeElement.dataset.serverField === "name", wrong());
    await page.fill(field("host"), "web");
    check("server form: a corrected field is no longer called wrong", wrong() === "name,port", wrong());

    // Набранное не теряется: щелчок мимо, Escape, отказ бэкенда.
    await outside(form("dialog"));
    check("server form: a click outside keeps a changed form", open() && page.value(field("host")) === "web");
    await escape();
    check("server form: Escape asks about the changes", page.count('[data-shell="confirm"]') === 1);
    await escape();
    check("server form: Escape in the question leaves the form", page.count('[data-shell="confirm"]') === 0 && open() && page.value(field("host")) === "web");
    await page.fill(field("name"), "Web");
    await page.fill(field("port"), "2200");
    server.next.save_server = () => { throw { kind: "serverFailed", reason: "notWritten", field: null, detail: "disk I/O error" }; };
    await page.click(form("save"));
    await calm();
    check("server form: a refused save is explained in the form", open() && flat(form("problem")).includes("Не удалось записать базу") && flat(form("problem")).includes("disk I/O error") && page.value(field("name")) === "Web", flat(form("problem")));
    server.next.get_server_change_effect = () => { throw { kind: "serverFailed", reason: "badHost", field: "host", detail: "" }; };
    await page.click(form("save"));
    await calm();
    check("server form: a field refused by the backend is marked and has the cursor", wrong() === "host" && page.count(form("problem")) === 0 && page.window.document.activeElement.dataset.serverField === "host", wrong());

    // Первый секрет: мастер-пароль придумывают поверх формы, отказ форму не трогает.
    server.vault = { configured: false, setUp: false, password: null };
    await page.fill(secret("password", "input"), "login");
    await page.click(form("save"));
    await until(() => page.count('[data-question="unlock"]') === 1, "the question about a new master password");
    check("vault: the question lies over the form", open() && page.count("dialog[open]") === 2 && page.count('[data-question="repeat"]') === 1 && flat('[data-question="unlock"]').includes("Придумайте мастер-пароль"));
    await outside('[data-question="unlock"]');
    check("vault: a click outside does not answer the question", page.count('[data-question="unlock"]') === 1);
    await page.fill('[data-question="password"]', "short");
    await page.enter('[data-question="password"]');
    const short = flat('[data-question="problem"]');
    await page.fill('[data-question="password"]', "long enough");
    await page.fill('[data-question="repeat"]', "long enougj");
    await page.enter('[data-question="password"]');
    check("vault: a short and a misspelled master password are named", short.includes("не короче восьми") && flat('[data-question="problem"]').includes("не совпадают") && server.argsOf("unlock_credentials").length === 0, `${short} | ${flat('[data-question="problem"]')}`);
    await escape();
    await calm();
    check("vault: a refusal returns to the form with everything typed", open() && page.count('[data-question="unlock"]') === 0 && page.value(field("host")) === "web" && page.count(form("problem")) === 0 && server.servers.length === 3);
    await page.click(form("save"));
    await until(() => page.count('[data-question="unlock"]') === 1, "the question again");
    await page.fill('[data-question="password"]', "long enough");
    await page.fill('[data-question="repeat"]', "long enough");
    await page.enter('[data-question="password"]');
    await calm();
    const created = saves();
    check("server form: a repeated save sends the same server and closes the form", !open() && new Set(created.map(({ id }) => id)).size === 1 && server.servers.length === 4 && created.at(-1).port === 2200 && created.at(-1).secrets.password.value === "login", `${created.length} saves, ${server.servers.length} servers`);
    check("server form: a new server gets a tab and is not connected", page.text(".tab.active .name") === "Web" && server.argsOf("connect_server").length === 0);

    // Правка: секреты названы, но не показаны; меняется только выбранное.
    await act("s1", "edit");
    check("server form: Escape closes an unchanged form at once", open());
    await escape();
    check("server form: and asks nothing", !open() && page.count('[data-shell="confirm"]') === 0);
    await act("s1", "edit");
    check("server form: a saved secret is named and not shown", flat(secret("password", form("secret-state"))) === "Сохранён." && page.count(secret("password", "input")) === 0 && page.count(secret("sudoPassword", "input")) === 0);
    await page.click(secret("sudoPassword", '[data-secret="clear"]'));
    check("server form: a deletion is announced before saving", flat(secret("sudoPassword", form("secret-state"))).includes("Будет удалён"));
    await page.click(secret("password", '[data-secret="set"]'));
    await page.fill(secret("password", "input"), "typed");
    await page.click(secret("password", '[data-secret="keep"]'));
    await page.click(form("save"));
    await calm();
    const kinds = Object.entries(saves().at(-1).secrets).map(([name, { kind }]) => `${name}:${kind}`).join();
    check("server form: only the chosen secret changes", kinds === "password:keep,keyPassphrase:keep,sudoPassword:clear" && server.secrets.s1.password && !server.secrets.s1.sudoPassword, kinds);
    server.locked = true;
    await act("s1", "edit");
    check("server form: with a locked vault it is not known what is saved", flat(secret("password", form("secret-state"))).includes("неизвестно"));
    await page.fill(field("name"), "Test 2");
    await page.click(form("save"));
    await calm();
    check("server form: a new name needs no master password", !open() && page.count('[data-question="unlock"]') === 0 && server.servers[0].name === "Test 2");

    // Ключ: список, вид файла, просьба о фразе, системное окно.
    await act("s2", "edit");
    await page.click('[data-server-auth="privateKey"]');
    await page.click(form("save"));
    check("server form: a login with a key needs a file", wrong() === "keyPath", wrong());
    await select(form("keys"), "/home/u/.ssh/id_ed25519");
    await until(() => page.count(form("key-state")) === 1, "the answer about the key");
    check("server form: an encrypted key is named", flat(form("key-state")).includes("защищённый фразой") && flat(form("key-state")).includes("ssh-ed25519") && page.value(field("keyPath")) === "/home/u/.ssh/id_ed25519" && wrong() === "", flat(form("key-state")));
    server.picked = "/home/u/.ssh/id_ed25519.pub";
    await page.click(form("pick-key"));
    await until(() => flat(form("key-state")).includes("открытый ключ"), "the answer about the picked file");
    check("server form: a public key is explained and can still be saved", !page.find(form("save")).disabled && page.value(field("keyPath")).endsWith(".pub"));
    server.picked = null;

    // Импорт: значения файла, неполная запись, неизвестный промежуточный сервер.
    await select(form("import"), "inside");
    check("server form: an incomplete entry and an unknown jump host are named", page.count(form("import-partial")) === 1 && flat(form("import-jump")).includes("bastion") && page.value(field("host")) === "inside", flat(form("import-jump")));
    await select(form("import"), "web");
    check("server form: an entry fills the connection and keeps the name", page.value(field("host")) === "10.0.0.9" && page.value(field("port")) === "2200" && page.value(field("username")) === "anna" && page.value(field("name")) === "Other" && page.count(form("import-jump")) === 0);
    const [auth, user] = [() => page.find('[data-server-auth="privateKey"]').checked, page.value(field("username"))];
    await select(form("import"), "inside");
    check("server form: another entry does not inherit the user of the previous one", user === "anna" && page.value(field("username")) === "root" && page.value(field("port")) === "22" && page.value(field("host")) === "inside", `${user} -> ${page.value(field("username"))}`);
    check("server form: a server that goes through this one is not offered as its jump host", ![...page.find(field("jump")).options].some((option) => option.value === "s3" || option.value === "s2"));
    await page.click(form("cancel"));
    await page.click('[data-shell="confirm-yes"]');

    // Агент: ключ выбирают из списка, а его сбои не мешают сохранить сервер.
    const keyList = () => [...page.find(field("agentKey")).options].map(({ textContent, disabled }) => `${textContent.trim()}${disabled ? " (off)" : ""}`);
    const agentState = () => flat(form("agent-state"));
    const answered = () => until(() => page.count(form("agent-state")) === 1 && !agentState().includes("Спрашиваем"), "the answer of the agent");
    await act("s2", "edit");
    server.hold("list_agent_keys");
    await page.click('[data-server-auth="agent"]');
    await until(() => agentState().includes("Спрашиваем агента"), "the question to the agent");
    server.release("list_agent_keys");
    await answered();
    check("agent: its keys are listed, a certificate cannot be chosen and names are text", keyList().join("|") === "Выберите ключ|work <b>laptop</b> · ssh-ed25519|signed · ssh-ed25519-cert-v01@openssh.com · сертификат, войти им приложение не умеет (off)" && page.count(`${field("agentKey")} b`) === 0, keyList().join("|"));
    const sentBefore = saves().length;
    await page.click(form("save"));
    check("agent: a login through it needs a key", wrong() === "agentKey" && flat(form("dialog")).includes("Выберите ключ.") && saves().length === sentBefore, wrong());
    await select(field("agentKey"), page.find(field("agentKey")).options[1].value);
    check("agent: a chosen key shows its fingerprint", wrong() === "" && agentState() === "ssh-ed25519 SHA256:workblaptopb", agentState());
    await page.fill(field("agentPath"), "/run/missing.sock");
    await until(() => agentState().includes("Агент недоступен"), "the missing agent");
    check("agent: a missing agent is named and the choice stays", agentState().includes("/run/missing.sock: No such file") && page.find(field("agentKey")).selectedIndex === 1 && page.value(field("agentPath")) === "/run/missing.sock", agentState());
    server.agents["/run/missing.sock"] = { state: "listed", address: "/run/missing.sock", detail: "", keys: [server.agentKey("other")] };
    await page.click(form("agent-refresh"));
    await until(() => agentState().includes("этого ключа у агента нет"), "the answer after a retry");
    check("agent: a key that is not there now stays chosen with its fingerprint", agentState().includes("SHA256:kept") && keyList().some((text) => text.startsWith("other")) && !page.find(form("save")).disabled, agentState());
    server.agents["/run/missing.sock"].state = "silent";
    await page.click(form("agent-refresh"));
    await until(() => agentState().includes("не ответил"), "the silent agent");
    await page.fill(field("agentPath"), "");
    await until(() => agentState() === "ssh-ed25519 SHA256:workblaptopb", "the system agent again");
    server.agents[""].state = "noAddress";
    await page.click(form("agent-refresh"));
    await until(() => agentState().includes("SSH_AUTH_SOCK"), "the missing address");
    server.agents[""].state = "listed";
    await page.click(form("save"));
    await calm();
    const agented = saves().at(-1);
    check("agent: the key is saved whole and no secret is touched", !open() && agented.authMethod === "agent" && agented.agentKey === "ssh-ed25519 AAAAworkblaptopb work <b>laptop</b>" && agented.keyPath === undefined && Object.values(agented.secrets).every(({ kind }) => kind === "keep") && page.count('[data-question="unlock"]') === 0, JSON.stringify(agented));
    await act("s1", "edit");
    await select(form("import"), "agented");
    await until(() => page.count(form("agent-state")) === 1 && agentState().includes("Ключей нет"), "the agent of the entry");
    check("agent: an entry leads to its agent, and an empty list is not called missing keys only", page.find('[data-server-auth="agent"]').checked && page.value(field("agentPath")) === "/run/vault.sock" && agentState().includes("или агент заперт"), agentState());
    await select(form("import"), "web");
    check("agent: a file of a private key wins over the agent of another entry", page.find('[data-server-auth="privateKey"]').checked);
    await page.click(form("cancel"));
    await page.click('[data-shell="confirm-yes"]');

    // Подключение через агент: подсказка, пока ждут, и свои слова у каждого сбоя.
    server.locked = false;
    const failures = [["agentUnavailable", "недоступен"], ["agentKeyMissing", "нет ключа"], ["agentRefused", "не подписал"], ["agentSilent", "не ответил вовремя"]];
    const lost = () => flat('[data-shell="connect-failure"]');
    for (const [index, [step, words]] of failures.entries()) {
      server.next.connect_server = () => { throw server.connectionFailure(step, "s2", `detail ${index}`); };
      if (index === 0) server.hold("connect_server");
      await page.click(index === 0 ? '[data-server-open="s2"]' : '[data-shell="connect"]');
      if (index === 0) {
        await until(() => page.count('[data-shell="connecting"]') === 1, "the connection to start");
        check("agent: while connecting it is said that the agent may ask", flat('[data-shell="connecting"]').includes("попросить подтверждение"), flat('[data-shell="connecting"]'));
        server.release("connect_server");
      }
      await until(() => lost().includes(`detail ${index}`), `the failure ${step}`);
      check(`agent: ${step} is named and is not a rejected login`, lost().includes(words) && !lost().includes("отклонил вход"), lost());
    }
    check("agent: nothing connects again on its own", server.argsOf("connect_server").length === failures.length, String(server.argsOf("connect_server").length));
    await page.click('[data-shell="server-list"]');

    // Копия: до сохранения её нет, секреты берутся у исходного сервера.
    server.locked = false;
    const before = server.servers.length;
    await act("s1", "duplicate");
    check("server form: a copy is a new server with the secrets of the original", page.value(field("name")) === "Test 2 (копия)" && flat(secret("password", form("secret-state"))).includes("у исходного сервера"), flat(form("dialog")).slice(0, 80));
    await escape();
    check("server form: a copy that was not saved leaves nothing", !open() && server.servers.length === before && page.count("[data-server]") === before);
    await act("s1", "duplicate");
    await select(form("import"), "nested");
    check("server form: a known jump host is chosen", page.value(field("jump")) === "s2");
    await page.click(form("save"));
    await calm();
    const copy = saves().at(-1);
    check("server form: a saved copy names whose secrets to take", copy.secretsFrom === "s1" && copy.id !== "s1" && copy.jumpHostId === "s2" && server.secrets[copy.id].password);

    // Соединения: программа в терминале зависимого сервера названа, отказ ничего не закрывает.
    await page.click('[data-shell="server-list"]');
    await page.click('[data-server-open="s3"]');
    await calm();
    await page.click('[data-section="terminal"]');
    await until(() => server.argsOf("start_terminal").length === 1, "the terminal");
    await calm();
    server.terminalJob = { state: "running", name: "vim" };
    const connected = () => page.count(`${tab("s3")} .status-dot.connected`) === 1;
    await act("s2", "edit");
    await page.fill(field("notes"), "only words");
    await page.click(form("save"));
    await calm();
    check("server form: notes close no connections and ask nothing", !open() && page.count('[data-shell="confirm"]') === 0 && connected());
    await act("s2", "edit");
    await page.fill(field("host"), "elsewhere");
    await page.click(form("save"));
    await until(() => page.count('[data-shell="confirm"]') === 1, "the question about the connections");
    check("server form: the question names the program and its server", flat('[data-shell="confirm"]').includes("vim (Inner)") && flat('[data-shell="confirm"]').includes("Other"), flat('[data-shell="confirm"]'));
    const savedBefore = saves().length;
    await page.click('[data-shell="confirm-no"]');
    await calm();
    check("server form: a refusal keeps the form and the connections", open() && page.value(field("host")) === "elsewhere" && saves().length === savedBefore && connected());
    await page.click(form("save"));
    await page.click('[data-shell="confirm-yes"]');
    await calm();
    check("server form: after consent the connections are closed", !open() && !connected() && server.servers.find(({ id }) => id === "s2").host === "elsewhere");

    // Удаление: один вопрос, запертое хранилище не мешает.
    server.locked = true;
    await act("s2", "delete");
    await until(() => page.count('[data-shell="confirm"]') === 1, "the question before the deletion");
    const question = flat('[data-shell="confirm"]');
    check("servers: the question names who loses the way and what stays in the locked vault", question.includes("Inner") && question.includes("Test 2 (копия)") && question.includes("напрямую") && question.includes("заперто"), question);
    await page.click('[data-shell="confirm-yes"]');
    await calm();
    check("servers: a server is deleted without the master password", !page.count('[data-server="s2"]') && page.count('[data-question="unlock"]') === 0 && page.count("[data-server]") === server.servers.length);

    // Хранилище: запирание, смена с ошибкой, сброс без пароля.
    server.locked = false;
    server.vault.password = "long enough";
    const openVault = async () => { await page.click('[data-shell="settings"]'); await page.click('[data-shell="vault"]'); await calm(); };
    await openVault();
    check("vault: the state is told", flat(vault("state")).includes("Хранилище открыто") && page.count("dialog[open]") === 1, flat(vault("state")));
    // Запирание по простою: срок выбирают здесь, а соблюдает его бэкенд.
    const autoLock = `select${vault("auto-lock")}`;
    const chooseDelay = async (value) => { const field = page.find(autoLock); field.value = value; field.dispatchEvent(new Event("change", { bubbles: true })); await pause(150); };
    check("vault: without a choice the usual delay is shown", page.value(autoLock) === "30" && server.settings.vaultLockMinutes === null && page.find(autoLock).options.length === 5, page.value(autoLock));
    check("vault: the delay says what happens to tunnels", flat(vault("dialog")).includes("туннель, который потеряет связь после запирания"));
    await chooseDelay("5");
    check("vault: another delay is saved", server.settings.vaultLockMinutes === 5, String(server.settings.vaultLockMinutes));
    await chooseDelay("0");
    check("vault: the locking can be turned off", server.settings.vaultLockMinutes === 0 && page.find(autoLock).selectedOptions[0].textContent === "Никогда");
    page.window.dispatchEvent(new KeyboardEvent("keydown", { key: "Shift", bubbles: true }));
    await pause();
    check("vault: the backend learns that the app is used", server.argsOf("note_use").length >= 1);
    await page.click(vault("lock"));
    await calm();
    check("vault: locking says that connections go on", server.locked && flat(vault("done")).includes("соединения работают") && page.count(vault("lock")) === 0 && server.argsOf("disconnect_server").length === 0);
    await page.click(vault("change"));
    await page.fill(vault("current"), "mistyped one");
    await page.fill(vault("next"), "another phrase");
    await page.fill(vault("repeat"), "another phrase");
    await page.enter(vault("current"));
    await calm();
    check("vault: a wrong current password is named and nothing typed is lost", flat(vault("problem")).includes("не подошёл") && page.value(vault("next")) === "another phrase" && server.argsOf("disconnect_server").length === 0, flat(vault("problem")));
    await outside(vault("dialog"));
    check("vault: a click outside keeps the form", page.count(vault("change-form")) === 1);
    await page.fill(vault("current"), "long enough");
    await page.enter(vault("current"));
    await calm();
    check("vault: the password is changed", server.vault.password === "another phrase" && flat(vault("done")).includes("сменён") && page.count(vault("change-form")) === 0);
    await page.click(vault("reset"));
    const armed = () => !page.find(vault("submit")).disabled;
    const idleBefore = armed();
    await page.fill(vault("word"), "УДАЛИТЬ ");
    check("vault: a reset waits for the typed word and asks no password", !idleBefore && armed() && page.count(`${vault("reset-form")} input`) === 1);
    await page.click(vault("submit"));
    await calm();
    check("vault: after a reset the servers stay", flat(vault("state")).includes("паролей нет") && page.count(vault("reset")) === 0 && page.count("[data-server]") === server.servers.length);
    await page.click(vault("close"));

    // Вход после запирания: вопрос о пароле, неверный оставляет вопрос на экране.
    server.vault = { configured: true, setUp: false, password: "another phrase" };
    server.locked = true;
    await page.click('[data-server-open="s1"]');
    await until(() => page.count('[data-question="unlock"]') === 1, "the master password question");
    await page.fill('[data-question="password"]', "mistyped one");
    await page.enter('[data-question="password"]');
    await calm();
    check("vault: a wrong password keeps the question open", page.count('[data-question="unlock"]') === 1 && flat('[data-question="problem"]').includes("не подошёл"), flat('[data-question="problem"]'));
    await page.fill('[data-question="password"]', "another phrase");
    await page.enter('[data-question="password"]');
    await until(() => page.count(`${tab("s1")} .status-dot.connected`) === 1, "the connection after the password");
    check("vault: the right password connects the server", page.count("dialog[open]") === 0);

    // Операция спросила пароль поверх окна хранилища: оно показывает новое состояние.
    server.hold("connect_server");
    await page.click('[data-shell="server-list"]');
    await page.click('[data-server-open="s3"]');
    await openVault();
    await page.click(vault("lock"));
    await calm();
    server.release("connect_server");
    await until(() => page.count('[data-question="unlock"]') === 1, "the question over the vault");
    await page.fill('[data-question="password"]', "another phrase");
    await page.enter('[data-question="password"]');
    await calm();
    check("vault: a question answered over the window is seen in it", flat(vault("state")).includes("Хранилище открыто") && page.count(vault("lock")) === 1 && page.count(vault("done")) === 0, flat(vault("state")));
    await page.click(vault("close"));
    await page.click(tab("s1"));
    await calm();

    // Ключ сменился: главная кнопка и фокус — отказ.
    server.next.get_overview = () => { throw { kind: "hostKeyMismatch", host: "localhost", port: 2221, keyType: "Ed25519", oldFingerprints: ["SHA256:OLD"], newFingerprint: "SHA256:NEW" }; };
    await page.click('[data-overview="refresh"]');
    await until(() => page.count('[data-question="host-key"]') === 1, "the question about the changed key");
    check("host keys: refusing a changed key is the main button and has the focus", page.find(refuse).classList.contains("primary") && !page.find(agree).classList.contains("primary") && page.window.document.activeElement === page.find(refuse));
    check("host keys: the question names the server, both fingerprints and both reasons", ["Test 2", "localhost:2221", "SHA256:OLD", "SHA256:NEW", "переустановки", "перехватить"].every((part) => flat('[data-question="host-key"]').includes(part)), flat('[data-question="host-key"]'));
    await outside('[data-question="host-key"]');
    check("host keys: a click outside is not an answer", page.count('[data-question="host-key"]') === 1);
    await page.click(refuse);
    await until(() => page.count('[data-shell="connect"]') === 1, "the connect card after the refusal");
    check("host keys: after a refusal the old key stays", server.argsOf("replace_host_key").length === 0);

    // Список не прочитан: причина и повтор вместо «серверов нет».
    page.close();
    const broken = await openFrame("listFails", '[data-shell="list-failed"]');
    check("servers: a list that could not be read says why", broken.text('[data-shell="list-failed"]').includes("database is locked") && broken.count('[data-shell="add-server"]') === 0, broken.text('[data-shell="list-failed"]'));
    await broken.click('[data-shell="list-failed"] button');
    await until(() => broken.count("[data-server]") === 2, "the list after the second attempt");
    check("servers: the second attempt shows the list", broken.count('[data-shell="list-failed"]') === 0);
    broken.close();
  }

  /** Центр проблем: число и список, переход, отметки, скрытие, сообщение и то, чего проверить не удалось. */
  async function problemsScenarios() {
    const page = await openFrame("problems", '[data-shell="connect"]');
    const server = page.fake;
    const bell = '[data-shell="problems"]';
    const list = '[data-problems="list"]';
    const of = (id) => `[data-problems-server="${id}"]`;
    const problem = (key) => `[data-problem="${key}"]`;
    const flat = (selector) => page.text(selector).replace(/\s+/g, " ").trim();
    const calm = () => until(() => server.busy() === 0, "the checks to finish").then(() => pause(100));
    const asked = (part) => server.argsOf("read_problem_signals").filter((args) => args.part === part);

    await page.click(bell);
    check("problems: without a connected server the list does not say that all is well", flat(list).includes("No server is connected") && asked("system").length === 0, flat(list));
    page.find(list).dispatchEvent(new KeyboardEvent("keydown", { key: "Escape", bubbles: true }));
    await until(() => page.count(list) === 0, "Escape to close the list");
    check("problems: Escape closes the list and returns the focus", page.find(bell) === page.find(bell).ownerDocument.activeElement);

    // Первая проверка идёт сразу после подключения и сообщает о критическом.
    await page.click('[data-shell="connect"]');
    await until(() => page.count("[data-problem-news]") === 1, "the message about the failed service");
    await calm();
    check("problems: every part is checked at once after the connection", ["system", "containers", "updates"].every((part) => asked(part).length === 1), JSON.stringify(server.argsOf("read_problem_signals")));
    check("problems: the message names the server and the problem", ["Test", "nginx.service"].every((word) => flat("[data-problem-news]").includes(word)), flat("[data-problem-news]"));
    check("problems: the message does not take the focus", !page.find("[data-problem-news]").contains(page.find("[data-problem-news]").ownerDocument.activeElement));
    check("problems: notices are not in the count", page.text('[data-problems="count"]') === "3" && page.attr(bell, "aria-label").startsWith("Problems: 3."), page.attr(bell, "aria-label"));
    check("problems: the checks do not disturb the operation bar", page.text(".operation-bar").includes("No operations"), page.text(".operation-bar"));
    check("problems: the tab carries the worst mark", page.attr('[data-tab="s1"] [data-problem-mark]', "data-problem-mark") === "critical" && page.count('[data-tab="s2"] [data-problem-mark]') === 0);
    check("problems: a closed group is marked for its section", page.attr('[data-group="system"] [data-problem-mark]', "data-problem-mark") === "critical" && page.attr('[data-section="disk"] [data-problem-mark]', "data-problem-mark") === "attention" && page.count('[data-group="storage"] [data-problem-mark]') === 0);
    await page.click('[data-group="system"]');
    check("problems: an open group leaves the mark to its section", page.count('[data-group="system"] [data-problem-mark]') === 0 && page.attr('[data-section="services"] [data-problem-mark]', "data-problem-mark") === "critical");
    check("problems: the mark says in words what it means", page.attr('[data-section="services"] [data-problem-mark]', "aria-label") === "There is a critical problem");

    // Список: порядок, слова, непроверенное.
    await page.click(bell);
    check("problems: opening the list takes the message away", page.count("[data-problem-news]") === 0);
    check("problems: critical ones come first, notices last", page.attrs(`${of("s1")} [data-problem]`, "data-problem").join() === "service:nginx.service,disk:/,container:<b>api</b>,fixes", page.attrs(`${of("s1")} [data-problem]`, "data-problem").join());
    check("problems: the level is told in words", flat(problem("service:nginx.service")).startsWith("Critical.") && flat(problem("disk:/")).includes("92% of the space"), flat(of("s1")));
    check("problems: a name from the server stays a text", page.count(`${of("s1")} b b`) === 0 && flat(of("s1")).includes("<b>api</b>"));
    check("problems: what was not checked is named", ["/mnt/nas: the network file system does not answer", "reboot"].every((word) => flat(`${of("s1")} [data-problems="unchecked"]`).includes(word)), flat(`${of("s1")} [data-problems="unchecked"]`));
    check("problems: the time of the check is there", /Checked at \d/.test(flat(`${of("s1")} [data-problems="checked"]`)));

    // Скрытие и возврат.
    await page.click('[data-problem-hide="disk:/"]');
    check("problems: a hidden one leaves the count and the marks", page.text('[data-problems="count"]') === "2" && page.count('[data-section="disk"] [data-problem-mark]') === 0 && flat(`${of("s1")} [data-problems="hidden"]`).includes("Hidden: 1"), flat(of("s1")));
    check("problems: it is saved with its level", JSON.stringify(server.hiddenProblems) === JSON.stringify([{ serverId: "s1", problem: "disk:/", level: "attention" }]), JSON.stringify(server.hiddenProblems));
    await page.click('[data-problem-unhide="disk:/"]');
    check("problems: a returned one is counted again", page.text('[data-problems="count"]') === "3" && server.hiddenProblems.length === 0);

    // Переход: раздел и поиск внутри него.
    await page.click(problem("service:nginx.service"));
    await until(() => page.attr('[aria-selected=true][data-section]', "data-section") === "services", "the services");
    await calm();
    check("problems: a problem that was opened is read among the messages", server.messages.find(({ topic }) => topic === "service:nginx.service").seen && !server.messages.find(({ topic }) => topic.startsWith("container:")).seen);
    check("problems: a problem leads to its section with the search filled in", page.count(list) === 0 && [...page.find("main").querySelectorAll("input")].some((input) => input.value === "nginx.service"));

    // Починили — проверка идёт сразу, ждать минуту не нужно.
    const before = asked("system").length;
    server.signals.s1.system.services.names = [];
    await page.click('[data-services-unit="nginx.service"]');
    await until(() => page.find('[data-services-action="start"]'), "the start button");
    await page.click('[data-services-action="start"]');
    await until(() => asked("system").length > before, "the check after the action");
    await calm();
    check("problems: a repaired service leaves at once", page.count('[data-section="services"] [data-problem-mark]') === 0 && page.text('[data-problems="count"]') === "2", page.text(bell));

    // Второй сервер: проблем нет, но проверено не всё.
    await page.click('[data-tab="s2"]');
    await page.click('[data-shell="connect"]');
    await until(() => page.count('[data-tab="s2"] .status-dot.connected') === 1, "the second server");
    await calm();
    await page.click(bell);
    check("problems: 'none' stands together with what was not checked", flat(`${of("s2")} [data-problems="none"]`) === "No problems found." && flat(`${of("s2")} [data-problems="unchecked"]`).includes("only root"), flat(of("s2")));
    check("problems: both servers are in the list", page.attrs("[data-problems-server]", "data-problems-server").join() === "s1,s2");
    await page.click(problem("disk:/"));
    check("problems: a problem of another server opens its tab", page.count('[data-tab="s1"].active') === 1 && page.attr('[aria-selected=true][data-section]', "data-section") === "disk");

    // Неудачное чтение ничего не снимает.
    await page.click(bell);
    server.next.read_problem_signals = () => { throw { kind: "message", message: "the server is silent" }; };
    await page.click('[data-problems="check"]');
    await calm();
    check("problems: a failed check keeps the problems and says why", page.count(problem("disk:/")) === 1 && flat(list).includes("the server is silent") && flat(problem("disk:/")).includes("Last seen at"), flat(list));

    // Стало хуже: сообщение приходит, а несколько бед дают одно сообщение со списком.
    server.signals.s1.system.disks[0].space.percent = 97;
    server.signals.s1.system.services.names = ["a.service", "b.service"];
    await page.click('[data-problems="check"]');
    await page.click('[data-problems="close"]');
    await until(() => page.count("[data-problem-news]") === 1, "the message about several problems");
    check("problems: several new ones give one message with their number", flat("[data-problem-news]").includes("3 critical problems"), flat("[data-problem-news]"));
    await page.click("[data-problem-news-open]");
    check("problems: it opens the list", page.count(list) === 1 && page.count("[data-problem-news]") === 0);
    await page.click('[data-problems="close"]');
    await calm();

    // Окно экрана держит навигацию: список закрыт, и открыть его нельзя.
    server.signals.s1.system.services.names = ["a.service", "b.service", "c.service"];
    await page.click('[data-section="commands"]');
    await page.click('[data-commands="add"]');
    await until(() => page.count("dialog[open]") === 1, "the form of a command");
    check("problems: the button waits while a dialog holds the navigation", page.find(bell).closest("[inert]") !== null);
    page.close();
  }

  /**
   * Сообщения о серверах: что было, пока никто не смотрел. Первая часть — список
   * прошлого запуска, вторая — проверки при невидимом окне.
   */
  async function messagesScenarios() {
    const page = await openFrame("messages", '[data-shell="connect"]');
    const { fake: server } = page;
    const bell = '[data-shell="problems"]';
    const row = (topic) => `[data-message="${topic}"]`;
    const messagesTab = '[data-problems-tab="messages"]';
    const flat = (selector) => page.text(selector).replace(/\s+/g, " ").trim();
    const calm = async () => { await until(() => server.busy() === 0, "the backend to answer"); await pause(120); };
    const label = () => page.attr(bell, "aria-label");
    const openList = async () => { if (!page.count('[data-problems="list"]')) await page.click(bell); await page.click(messagesTab); };
    /** Скрывает или показывает окно кадра. */
    const show = async (visible) => {
      Object.defineProperty(page.window.document, "visibilityState", { configurable: true, get: () => (visible ? "visible" : "hidden") });
      await page.wake();
      await calm();
    };
    let shift = 0;
    const realNow = page.window.Date.now.bind(page.window.Date);
    page.window.Date.now = () => realNow() + shift;
    /** Проходит столько минут при невидимом окне: таймеры стоят, приходят только толчки. */
    const pass = async (minutes) => {
      for (let step = 0; step < minutes * 4; step += 1) {
        shift += 15_000;
        server.emit("watch-pulse", null);
        await until(() => server.busy() === 0, "the hidden check");
        await pause(5);
      }
      await calm();
    };
    const asked = (id, part = "system") => server.argsOf("read_problem_signals").filter((args) => args.serverId === id && args.part === part);

    // Проблем сейчас нет, а новое есть: кнопка говорит об этом, и открываются сообщения.
    check("messages: the button tells of the new ones apart from the problems", page.count('[data-problems="count"]') === 0 && page.count('[data-problems="unseen"]') === 1 && label() === "Problems. New messages: 3", label());
    check("messages: nobody is checked and no pulse is asked for without a connection", server.argsOf("read_problem_signals").length === 0 && server.pulse === false);
    await page.click(bell);
    await until(() => page.count('[data-problems="messages"]') === 1, "the messages");
    check("messages: with new ones and no problems the list opens on them", page.attr(messagesTab, "aria-selected") === "true" && page.count("[data-message]") === 100, String(page.count("[data-message]")));
    check("messages: the beginning, the end and the repetitions are told", /4 times\. From .+ to .+/.test(flat(`${row("service:nginx.service")} [data-message-when]`)) && flat(row("service:nginx.service")).includes("Test") && flat(row("service:nginx.service")).includes("Critical."), flat(row("service:nginx.service")));
    check("messages: what was going on before the restart is unknown now", page.attr(row("disk:/var"), "data-outcome") === "unknown" && flat(row("disk:/var")).includes("what happened next is unknown"), flat(row("disk:/var")));
    check("messages: a lost network belongs to all the servers and leads nowhere", flat(row("network")).startsWith("All connected servers") && page.count(`${row("network")} button`) === 0 && flat(row("network")).includes("Over by"), flat(row("network")));
    check("messages: a name with markup stays a text", page.count('[data-message^="container:"]') === 1 && page.count('[data-message^="container:"] b b') === 0 && flat('[data-problems="messages"]').includes("<b>api</b> next"));
    await until(() => page.count('[data-problems="unseen"]') === 0, "the messages to be seen");
    check("messages: what was shown is read, and stays marked while the list is open", page.attrs('[data-fresh="true"]', "data-message").join() === "service:nginx.service,disk:/var,network" && label() === "Problems", `${page.attrs('[data-fresh="true"]', "data-message").join()} | ${label()}`);
    await calm();
    check("messages: that they are read is saved", server.messages.filter(({ seen }) => !seen).length === 0);
    await page.fill('[data-messages="filter"]', "s3");
    page.find('[data-messages="filter"]').dispatchEvent(new Event("change", { bubbles: true }));
    await pause();
    check("messages: one server can be chosen, the common one stays", page.count("[data-message]") === 2 && page.count(row("network")) === 1, String(page.count("[data-message]")));
    await page.key('[data-problems="list"]', "Escape");
    check("messages: Escape closes the list and returns the focus", page.count('[data-problems="list"]') === 0 && page.find(bell) === page.window.document.activeElement);

    // Клавиатура и наименьшее окно.
    await page.click(bell);
    check("messages: with nothing new the list opens on the present", page.attr('[data-problems-tab="now"]', "aria-selected") === "true");
    await page.key('[data-problems-tab="now"]', "ArrowRight");
    check("messages: an arrow moves to the other tab with the focus", page.attr(messagesTab, "aria-selected") === "true" && page.find(messagesTab) === page.window.document.activeElement && page.count('[data-fresh="true"]') === 0);
    Object.assign(page.window.frameElement.style, { width: "640px", height: "480px" });
    await pause(200);
    const panel = page.rect('[data-problems="list"]');
    check("messages: in the smallest window the list is inside and scrolls", panel.left >= 0 && panel.right <= 640 && panel.bottom <= 480 && page.find('[role="tabpanel"]').scrollHeight > page.find('[role="tabpanel"]').clientHeight && page.find('[role="tabpanel"]').scrollWidth <= page.find('[role="tabpanel"]').clientWidth, JSON.stringify(panel));
    Object.assign(page.window.frameElement.style, { width: "1100px", height: "700px" });

    // Переход к серверу, у которого нет вкладки: сам он не подключается.
    await page.click(`${row("disk:/var")} button`);
    check("messages: a message opens the tab of its server and connects to nobody", page.count('[data-tab="s2"].active') === 1 && page.count('[data-shell="connect"]') === 1 && server.argsOf("connect_server").length === 0 && page.count('[data-problems="list"]') === 0);

    // Подключились: проблема всё ещё есть, второго сообщения нет.
    server.signals.s2 = { system: { disks: [{ mount: "/var", otherMounts: [], source: "/dev/sdb", fileSystem: "ext4", kind: "disk", silent: false, inodes: null, space: { totalBytes: 100, usedBytes: 96, availableBytes: 4, reservedBytes: 0, percent: 96 } }] } };
    await page.click('[data-shell="connect"]');
    await until(() => page.count('[data-tab="s2"] .status-dot.connected') === 1, "the second server");
    await calm();
    check("messages: a known problem goes on in its old message", server.messages.filter(({ topic }) => topic === "disk:/var").length === 1 && server.messages.find(({ topic }) => topic === "disk:/var").outcome === "going" && server.pulse === true, JSON.stringify(server.messages.filter(({ topic }) => topic === "disk:/var")));
    await page.click('[data-tab="s1"]');
    await page.click('[data-shell="connect"]');
    await until(() => page.count('[data-tab="s1"] .status-dot.connected') === 1, "the first server");
    await calm();

    // Окна не видно: проверки идут по толчкам и не будят редкую часть.
    await openList();
    await show(false);
    const before = { system: asked("s1").length, updates: asked("s1", "updates").length };
    await pass(4);
    check("messages: a hidden window does not check every minute", asked("s1").length === before.system, String(asked("s1").length - before.system));
    server.signals.s1 = { system: { services: { status: "known", names: ["api.service"] } } };
    await pass(2);
    check("messages: five minutes later it checks without the user", asked("s1").length === before.system + 1 && asked("s1").at(-1).unattended === true && asked("s1", "updates").length === before.updates, JSON.stringify(asked("s1").at(-1)));
    check("messages: the new one waits unread even in the open list", page.count(row("service:api.service")) === 1 && label().includes("New messages: 1"), label());
    server.signals.s1 = {};
    await pass(6);
    check("messages: a service that came up again is over", server.messages.find(({ topic }) => topic === "service:api.service")?.outcome === "ended");

    // Один сервер пропал, другой отвечает.
    const lost = server.silent;
    lost.add("s1");
    const answered = asked("s1").length;
    while (asked("s1").length === answered) await pass(0.25);
    check("messages: one failure is not yet a lost connection", server.messages.every(({ topic, serverId }) => topic !== "connection" || serverId !== "s1"));
    await pass(1.5);
    const connection = () => server.messages.find(({ topic }) => topic === "connection");
    check("messages: the second in a row is", connection()?.serverId === "s1" && connection().outcome === "going" && !server.messages.some(({ id, topic }) => topic === "network" && id !== "net"), JSON.stringify(connection()));
    lost.clear();
    await pass(6);
    check("messages: the end of the silence is noted", connection().outcome === "ended");

    // Замолчали оба: сообщение одно.
    lost.add("s1").add("s2");
    await pass(8);
    const network = () => server.messages.find(({ id, topic }) => topic === "network" && id !== "net");
    check("messages: when everybody is silent there is one message", network()?.outcome === "going" && server.messages.filter(({ topic }) => topic === "connection").length === 1 && server.messages.find(({ topic }) => topic === "disk:/var").outcome === "unknown", JSON.stringify(network()));
    lost.clear();
    await pass(6);
    check("messages: it ends when they answer, and the problems go on", network().outcome === "ended" && server.messages.find(({ topic }) => topic === "disk:/var").outcome === "going");

    // Без человека не подключиться: вопросов нет, проверок до его возвращения тоже.
    lost.add("s1");
    server.silence = { kind: "needsPerson", message: "The server cannot be reached again without the user" };
    await pass(6);
    const stopped = asked("s1").length;
    await pass(12);
    check("messages: a server that needs a person is left alone and asks nothing", asked("s1").length === stopped && page.count("dialog[open]") === 0 && page.count('[data-tab="s1"] .status-dot.connected') === 1, String(asked("s1").length - stopped));
    lost.clear();
    await show(true);
    check("messages: the user is back, and it is checked at once", asked("s1").length === stopped + 1 && asked("s1").at(-1).unattended === false);
    await until(() => page.count('[data-problems="unseen"]') === 0, "the messages to be seen after the return");
    check("messages: now the open list counts as read", server.messages.every(({ seen }) => seen));

    // Удаление всех: после вопроса, а нынешняя проблема не возвращает сообщение сама.
    await page.click('[data-messages="clear"]');
    check("messages: deleting asks first", page.count('[data-shell="confirm-yes"]') === 1 && server.messages.length > 0);
    await page.click('[data-shell="confirm-yes"]');
    await openList();
    check("messages: an empty list says what will be here and does not promise that all is well", page.count('[data-messages="empty"]') === 1 && flat('[data-messages="empty"]').includes("There have been no messages yet") && server.messages.length === 0, flat('[data-problems="messages"]'));
    await page.click('[data-problems-tab="now"]');
    await page.click('[data-problems="check"]');
    await calm();
    check("messages: a problem that is still here writes no new one", server.messages.length === 0 && page.text('[data-problems="count"]') === "1");
    await page.click('[data-problems="close"]');

    // Всплывающая строка ждёт возвращения. Её двенадцать секунд в кадре короче.
    const realTimeout = page.window.setTimeout.bind(page.window);
    page.window.setTimeout = (run, ms, ...rest) => realTimeout(run, ms === 12_000 ? 250 : ms, ...rest);
    await show(false);
    server.signals.s1 = { system: { services: { status: "known", names: ["db.service"] } } };
    await pass(6);
    await pause(500);
    check("messages: the pop-up does not leave while nobody sees it", page.count("[data-problem-news]") === 1, String(page.count("[data-problem-news]")));
    await show(true);
    await until(() => page.count("[data-problem-news]") === 0, "the pop-up to leave after the return");
    check("messages: after the return it leaves by itself", label().includes("New messages: 1"), label());

    // Русский язык: прежние сообщения на нём же, имена прежние.
    await page.click('[data-shell="settings"]');
    await page.click('input[name="language"][value="ru"]');
    check("messages: the setting is on until it is switched off", page.find('[data-shell="watch-hidden"]').checked);
    await page.click('[data-shell="watch-hidden"]');
    await calm();
    check("messages: switched off, it asks for no pulse and is saved", server.pulse === false && server.settings.watchWhileHidden === false);
    await page.click('[data-shell="close-settings"]');
    await openList();
    check("messages: they follow the language", flat(row("service:db.service")).includes("Служба db.service в сбое") && flat(row("service:db.service")).includes("продолжается"), flat(row("service:db.service")));
    await page.click('[data-tab="s2"]');
    await openList();
    await page.click(`${row("service:db.service")} button`);
    await until(() => page.attr("[aria-selected=true][data-section]", "data-section") === "services", "the services");
    check("messages: a message of a connected server opens the section with the search filled in", page.count('[data-tab="s1"].active') === 1 && page.count('[data-problems="list"]') === 0 && [...page.find("main").querySelectorAll("input")].some((input) => input.value === "db.service"));
    await page.click('[data-section="commands"]');
    await page.click(bell);
    await page.click('[data-commands="add"]');
    await until(() => page.count("dialog[open]") === 1, "the form of a command");
    check("messages: a dialog closes the list, and nothing leads away from it", page.count('[data-problems="list"]') === 0 && page.find(bell).closest("[inert]") !== null);
    await page.key("dialog[open]", "Escape");
    await until(() => page.count("dialog[open]") === 0, "the form to close");
    await show(false);
    const off = server.argsOf("read_problem_signals").length;
    await pass(12);
    check("messages: switched off, a hidden window checks nothing", server.argsOf("read_problem_signals").length === off);
    await show(true);
    page.close();
  }

  /** Сводка серверов в их списке: нынешнее, прошлое, неизвестное и смена адреса. */
  async function summaryScenarios() {
    const page = await openFrame("summary", '[data-server-open="s1"]');
    const { fake: server } = page;
    const row = (id, rest = "") => `[data-server="${id}"] ${rest}`;
    const flat = (selector) => page.text(selector).replace(/\s+/g, " ").trim();
    const item = (id, name) => flat(row(id, `[data-summary-item="${name}"]`));
    const state = (id) => page.attr(row(id, "[data-summary]"), "data-summary");
    const calm = async () => { await until(() => server.busy() === 0, "the backend to answer"); await pause(120); };
    const list = async () => { if (!page.count("[data-server]")) await page.click('[data-shell="server-list"]'); };
    const recheck = async () => { await page.click('[data-shell="problems"]'); await page.click('[data-problems="check"]'); await calm(); await page.click('[data-problems="close"]'); };
    /** Текст, который собирают из элементов с этими идентификаторами. */
    const referred = (id, name) => page.find(`[data-server-open="${id}"]`).getAttribute(name).split(" ").map((target) => page.window.document.getElementById(target)?.textContent ?? "").join(" ").replace(/\s+/g, " ").trim();
    const order = () => page.attrs("[data-server]", "data-server").join();
    const system = server.signals.s1.system;

    // До подключений: прошлое с временем, неизвестное без нулей, и никто не подключается сам.
    check("summary: the past is shown with its time", state("s2") === "past" && item("s2", "time").startsWith("As of Dec 20, 2026") && item("s2", "memory").startsWith("Memory 61%") && item("s2", "disk").startsWith("Disk /var 93%") && item("s2", "load").startsWith("Load 0.25 on 2 cores"), flat(row("s2")));
    check("summary: the past tells the problems but not the uptime", item("s2", "problems") === "Attention: 1 problem" && page.count(row("s2", '[data-summary-item="uptime"]')) === 0);
    check("summary: a past problem is not counted by the button", page.count('[data-problems="count"]') === 0 && page.attr('[data-shell="problems"]', "aria-label") === "Problems");
    check("summary: a server that was never read has no values", page.count(row("s3", "[data-summary]")) === 0 && !/\d%/.test(flat(row("s3"))), flat(row("s3")));
    check("summary: the list connects to nobody", server.argsOf("connect_server").length === 0 && server.argsOf("read_problem_signals").length === 0);
    check("summary: the button is named by the server and described by the summary", referred("s2", "aria-labelledby").includes("root@localhost:2222") && !referred("s2", "aria-labelledby").includes("Memory") && referred("s2", "aria-describedby").includes("Memory 61%"), referred("s2", "aria-labelledby"));

    // Подключённый сервер: сначала ждём, потом величины и запись с адресом.
    const before = order();
    let answer;
    server.next.read_problem_signals = () => new Promise((resolve) => { answer = resolve; });
    await page.click('[data-server-open="s1"]');
    await until(() => page.count('[data-tab="s1"] .status-dot.connected') === 1, "the first server");
    await until(() => answer, "the first check");
    await list();
    check("summary: before the first answer the row says that it is being read", state("s1") === "waiting" && flat(row("s1", "[data-summary]")) === "Reading the state…", flat(row("s1")));
    answer({ part: "system", memory: { usedBytes: 3, freeBytes: 5, totalBytes: 8, percent: 37.5 }, load: 0.5, cores: 4, uptimeSeconds: 90000, services: { status: "known", names: [] }, ...system });
    await calm();
    check("summary: a connected server shows its values of now", state("s1") === "now" && item("s1", "memory").startsWith("Memory 38%") && item("s1", "load").startsWith("Load 0.50 on 4 cores") && item("s1", "uptime").startsWith("Up 1 day 1 hour") && page.count(row("s1", '[data-summary-item="time"]')) === 0, flat(row("s1")));
    check("summary: the fullest disk is named, a long path keeps its end", item("s1", "disk").includes("postgresql 78%") && item("s1", "disk").includes("…") && page.attr(row("s1", '[data-summary-item="disk"]'), "title") === "/srv/projects/customers/archive/postgresql", item("s1", "disk"));
    check("summary: it is saved with the address", JSON.stringify(server.argsOf("save_server_summary").at(-1).address) === JSON.stringify({ host: "localhost", port: 2221, jumpHostId: null }) && server.summaries.length === 2, JSON.stringify(server.argsOf("save_server_summary").at(-1)));
    check("summary: the order of the servers stays", order() === before, order());

    // Чего сервер не сообщил, то названо неизвестным; величина с проблемой отмечена.
    Object.assign(system, { memory: null, cores: null });
    system.disks[1].space.percent = 97;
    await recheck();
    check("summary: the unknown is called unknown", item("s1", "memory").startsWith("Memory no data") && item("s1", "load").replace(".", "") === "Load 050." , `${item("s1", "memory")} / ${item("s1", "load")}`);
    check("summary: a value with a problem is marked and the level is a word", page.attr(row("s1", '[data-summary-item="disk"] [data-problem-mark]'), "data-problem-mark") === "critical" && page.count(row("s1", '[data-summary-item="memory"] [data-problem-mark]')) === 0 && item("s1", "problems") === "Critical: 1 problem", item("s1", "problems"));

    // Неудачная проверка: величины остались, но уже не нынешние.
    server.next.read_problem_signals = () => { throw { kind: "message", message: "the server is silent" }; };
    await recheck();
    check("summary: after a failed check the values get their time", state("s1") === "past" && item("s1", "time").startsWith("As of ") && item("s1", "disk").includes("97%"), flat(row("s1")));
    await recheck();
    check("summary: a check that succeeded takes the time away", state("s1") === "now");

    // Наименьшее окно и длинный путь: ничего не выходит за край.
    Object.assign(page.window.frameElement.style, { width: "640px", height: "480px" });
    await pause(200);
    const outside = [...page.window.document.querySelectorAll("[data-server] *")].filter((element) => element.getBoundingClientRect().right > page.rect("[data-server]").right + 1 && !element.closest(".visually-hidden"));
    check("summary: in the smallest window the values and the actions are inside", outside.length === 0 && page.window.document.documentElement.scrollWidth <= 640 && page.rect(row("s1", '[data-server-action="delete"]')).right <= 640, outside.map((element) => element.className).join());
    Object.assign(page.window.frameElement.style, { width: "1100px", height: "700px" });

    // Отключение: то же самое, но прошлое.
    await page.click('[data-tab="s1"]');
    await page.click('.side-bar .server-button');
    await page.click('[data-menu-item="disconnect"]');
    await until(() => page.count('[data-shell="connect"]') === 1, "the connect card after disconnecting");
    await list();
    check("summary: a disconnected server keeps the last known, without the uptime and the mark", state("s1") === "past" && item("s1", "disk").includes("97%") && page.count(row("s1", '[data-summary-item="uptime"]')) === 0 && page.count(row("s1", "[data-problem-mark]")) === 0 && item("s1", "problems") === "Critical: 1 problem", flat(row("s1")));

    // Имя сводку не трогает, а за новым адресом может быть другая машина.
    const edit = async (id, name, value) => {
      await page.click(row(id, '[data-server-action="edit"]'));
      await calm();
      await page.fill(`[data-server-field="${name}"]`, value);
      await page.click('[data-server-form="save"]');
      await calm();
      await list();
    };
    await edit("s2", "name", "Renamed");
    check("summary: a new name keeps the summary", flat(row("s2")).includes("Renamed") && state("s2") === "past", flat(row("s2")));
    await edit("s2", "host", "elsewhere");
    check("summary: a new address forgets it, the neighbour keeps its own", page.count(row("s2", "[data-summary]")) === 0 && state("s1") === "past", flat(row("s2")));

    // База не записывает: об этом сказано, а величины обновляются.
    server.next.save_server_summary = () => { throw { kind: "message", message: "disk I/O error" }; };
    Object.assign(system, { memory: undefined, cores: 4 });
    await page.click('[data-server-open="s1"]');
    await until(() => page.count('[data-tab="s1"] .status-dot.connected') === 1, "the first server again");
    await calm();
    await list();
    check("summary: a failed save is told and does not stop the list", page.window.document.body.textContent.includes("disk I/O error") && state("s1") === "now", flat(row("s1")));
    page.close();

    // Длинный список: обновление величин не двигает ни строки, ни прокрутку.
    const many = await openFrame("manyServers", '[data-tab="s1"]');
    await many.click('[data-tab="s1"]');
    await many.click('[data-shell="connect"]');
    await until(() => many.count('[data-tab="s1"] .status-dot.connected') === 1, "the server of the long list");
    await many.click('[data-shell="server-list"]');
    await until(() => many.fake.busy() === 0, "the checks of the long list");
    const scroller = [...many.window.document.querySelectorAll("*")].find((element) => element.contains(many.find("[data-server]")) && element.scrollHeight > element.clientHeight + 50 && ["auto", "scroll"].includes(many.window.getComputedStyle(element).overflowY));
    scroller.scrollTop = 400;
    const rows = many.attrs("[data-server]", "data-server").join();
    const top = many.rect('[data-server="s20"]').top;
    many.fake.signals.s1.system.disks[0].space.percent = 50;
    await many.click('[data-shell="problems"]');
    await many.click('[data-problems="check"]');
    await until(() => many.fake.busy() === 0, "the second check of the long list");
    await many.click('[data-problems="close"]');
    check("summary: an update moves neither the order nor the scroll of a long list", many.count("[data-server]") === 30 && many.attrs("[data-server]", "data-server").join() === rows && scroller.scrollTop === 400 && many.rect('[data-server="s20"]').top === top && many.text('[data-server="s1"] [data-summary-item="disk"]').replace(/\s+/g, " ").includes("50"), `${scroller.scrollTop} ${top} ${many.rect('[data-server="s20"]').top}`);
    many.close();
  }

  /** Справка: откуда открывается, что показывает, поиск, возврат и место рядом с разделом. */
  async function helpScenarios() {
    const page = await openFrame("problems", '[data-shell="help"]');
    const { fake: server } = page;
    const document = page.window.document;
    const help = (name) => `[data-help="${name}"]`;
    const flat = (selector) => page.text(selector).replace(/\s+/g, " ").trim();
    const calm = async () => { await until(() => server.busy() === 0, "the backend to answer"); await pause(120); };
    const f1 = async (target = document.body) => { target.dispatchEvent(new KeyboardEvent("keydown", { key: "F1", code: "F1", bubbles: true, cancelable: true })); await pause(100); };
    const articleOf = () => flat(help("title"));

    // Низ бокового меню: статья о текущем разделе, без подключения к серверу.
    await page.click('[data-shell="help"]');
    await until(() => page.count("[data-help-part]") === 5, "the article about the section");
    check("help: the link in the menu opens the article about the section", articleOf() === "File browser", articleOf());
    check("help: it answers the five questions in order", page.attrs("[data-help-part]", "data-help-part").join() === "shows,changes,root,risks,undo" && page.texts("[data-help-part] > h3")[4] === "How to undo it");
    check("help: it needs no connection", server.argsOf("connect_server").length === 0);
    check("help: the title has the focus", document.activeElement === page.find(help("title")));

    // Рядом с разделом: экран работает, а статья остаётся.
    await page.click('[data-shell="connect"]');
    await until(() => page.count('[data-tab="s1"] .status-dot.connected') === 1, "the server");
    await calm();
    const [panel, main] = [page.rect(help("panel")), page.rect("main")];
    const shownBefore = articleOf();
    check("help: it stands beside the section", panel.left >= main.right - 1 && panel.right <= 1100 && articleOf() === shownBefore, `${main.right} ${panel.left} ${panel.right}`);
    await page.click('[data-section="disk"]');
    await calm();
    check("help: another section does not change the article but is offered", articleOf() === shownBefore && flat(help("current")).includes("Disk usage"), flat(help("current")));
    await page.click(help("current"));
    check("help: the offered article opens and there is a way back", articleOf() !== shownBefore && page.count(help("current")) === 0 && page.count(help("back")) === 1, articleOf());
    const content = page.find(`${help("panel")} .content`);
    content.scrollTop = 120;
    await page.click(help("contents"));
    check("help: the contents follow the menu", articleOf() === "Help" && page.count("[data-help-article]") === 31 && page.attr("[data-help-article]", "data-help-article") === "start", String(page.count("[data-help-article]")));
    await page.click(help("back"));
    check("help: the way back leads to the same place", content.scrollTop === 120, String(content.scrollTop));

    // Поиск.
    await page.fill(`input${help("search")}`, "nftables");
    check("help: a word of the text is found and shown", page.count('[data-help-article="firewall"]') === 1 && flat('[data-help-article="firewall"]').includes("nftables"), flat(help("outcome")));
    await page.fill(`input${help("search")}`, "qqqqqq");
    check("help: nothing found is said and the contents stay", flat(help("outcome")).includes("Nothing found") && page.count("[data-help-article]") === 31, flat(help("outcome")));
    await page.fill(`input${help("search")}`, "firewall");
    await page.click('[data-help-article="firewall"]');
    check("help: a found article opens and the search is cleared", articleOf() === "Firewall" && page.value(`input${help("search")}`) === "", articleOf());
    check("help: the names of buttons come from the interface", page.texts("[data-help-part=changes] strong").includes("Add rule"), page.texts("[data-help-part=changes] strong").join());

    // Escape: сначала поиск, затем сама справка; фокус возвращается.
    await page.fill(`input${help("search")}`, "root");
    page.find(`input${help("search")}`).focus();
    await page.key(`input${help("search")}`, "Escape");
    check("help: Escape first clears the search", page.count(help("panel")) === 1 && page.value(`input${help("search")}`) === "");
    await page.key(`input${help("search")}`, "Escape");
    check("help: the second Escape closes the help", page.count(help("panel")) === 0);

    // F1 и палитра.
    page.find('[data-shell="settings"]').focus();
    await f1(page.find('[data-shell="settings"]'));
    await until(() => page.count("[data-help-part]") === 5, "the article after F1");
    check("help: F1 opens the article about the section", articleOf().includes("Disk"), articleOf());
    await f1(page.find(help("title")));
    check("help: F1 closes it and returns the focus", page.count(help("panel")) === 0 && document.activeElement === page.find('[data-shell="settings"]'));
    await page.click('[data-shell="palette"]');
    await page.click('[data-palette="app:help"]');
    await until(() => page.count(help("panel")) === 1, "the help from the palette");
    check("help: the palette opens it too", articleOf().includes("Disk"), articleOf());
    await page.click('[data-shell="palette"]');
    await page.click('[data-palette="app:settings"]');
    check("palette: the settings open from it", page.count('[data-shell="close-settings"]') === 1 && page.count(".command-palette") === 0);
    await page.click('[data-shell="close-settings"]');

    // Вопрос операции лежит поверх и ждёт ответа, а справка остаётся.
    await page.click('[data-section="commands"]');
    await calm();
    await page.click('[data-commands="add"]');
    await until(() => page.count("dialog[open]") === 1, "a window over the help");
    await f1();
    check("help: a window lies over the help and F1 waits", page.count("dialog[open]") === 1 && page.count(help("panel")) === 1);
    await page.key("dialog[open]", "Escape");
    page.window.dispatchEvent(new KeyboardEvent("keydown", { key: "Escape", bubbles: true, cancelable: true }));
    await until(() => page.count("dialog[open]") === 0, "the window to close");
    check("help: it is still there after the window", page.count(help("panel")) === 1);

    // Наименьшее окно: поверх раздела, в пределах окна, ссылка видна в узком меню.
    Object.assign(page.window.frameElement.style, { width: "640px", height: "480px" });
    await pause(250);
    const small = page.rect(help("panel"));
    const close = page.rect(help("close"));
    check("help: in the smallest window it lies over the section and can be closed", small.left >= 0 && small.right <= 640 && small.bottom <= 480 && close.right <= 640 && close.width > 0 && page.find(`${help("panel")} .content`).scrollHeight > page.find(`${help("panel")} .content`).clientHeight, `${small.left} ${small.right} ${small.bottom}`);
    await page.click(help("close"));
    check("help: the narrow menu keeps the link", page.rect('[data-shell="help"]').width > 0 && page.attr('[data-shell="help"]', "aria-label").includes("Saved commands"), page.attr('[data-shell="help"]', "aria-label"));
    Object.assign(page.window.frameElement.style, { width: "1100px", height: "700px" });

    // Со списка серверов — начало работы; язык меняется вместе с интерфейсом.
    await page.click('[data-shell="server-list"]');
    await page.click('[data-shell="list-help"]');
    await until(() => articleOf() === "Getting started", "the first article");
    await page.click('[data-help-link="vault"]');
    check("help: a link inside an article leads to another one", articleOf() === "Passwords and the vault");
    await page.click('[data-shell="settings"]');
    [...document.querySelectorAll('input[name="language"]')][1].click();
    await until(() => page.text(`${help("panel")} .content`).includes("Мастер-пароль"), "the article in Russian");
    check("help: the language changes and the article stays", articleOf() === "Пароли и хранилище", articleOf());
    page.close();

    // F1 в терминале принадлежит программе на сервере.
    const dock = await openFrame("dock", '[data-shell="connect"]');
    await dock.click('[data-shell="connect"]');
    await until(() => dock.count('[data-tab="s1"] .status-dot.connected') === 1, "the server of the terminal");
    await dock.click('[data-section="terminal"]');
    const keys = await until(() => dock.find(".xterm-helper-textarea"), "the terminal");
    keys.focus();
    const event = new KeyboardEvent("keydown", { key: "F1", code: "F1", keyCode: 112, bubbles: true, cancelable: true });
    keys.dispatchEvent(event);
    await pause(150);
    const sent = dock.fake.argsOf("terminal_input").map((args) => JSON.stringify(args)).join();
    check("help: F1 in a terminal goes to the program on the server", dock.count(help("panel")) === 0 && sent.includes("OP"), sent);
    dock.close();
  }

  /** Меню терминала на macOS: свои клавиши и правый щелчок с Ctrl. */
  async function macTerminalScenarios() {
    const page = await openFrame("macos", '[data-server-open="s1"]');
    await page.click('[data-server-open="s1"]');
    await until(() => page.count('[data-tab="s1"] .status-dot.connected') === 1, "the server of the terminal");
    await page.click('[data-section="terminal"]');
    await until(() => page.fake.argsOf("start_terminal").length === 1 && page.count(".xterm-rows") === 1, "the terminal");
    await until(() => page.fake.busy() === 0, "the backend to answer");
    page.fake.emit("terminal-output", { sessionId: page.fake.argsOf("start_terminal")[0].request.sessionId, data: "alpha beta\r\n", size: 12 });
    await pause(120);
    const { select, rightClick, item, reason, selected } = terminalMouse(page);
    await select("alpha");
    await rightClick("alpha", { button: 0, buttons: 1, ctrlKey: true });
    check("mac terminal: Ctrl and a click open the menu and keep the selection", selected() > 0 && reason("copy") === "" && page.count("[data-terminal=menu]") === 1);
    check("mac terminal: the menu names the keys of the system", page.text(`${item("copy")} kbd`) === "⌘C" && page.text(`${item("paste")} kbd`) === "⌘V", page.text("[data-terminal=menu]"));
    page.fake.clipboard.refused = true;
    await page.click(item("copy"));
    const failure = () => page.count('[data-terminal="clipboard-failed"]');
    check("mac terminal: a refused copy is told and the selection stays", failure() === 1 && selected() > 0, `${failure()} ${selected()}`);
    page.find(".xterm-helper-textarea").dispatchEvent(new Event("copy", { bubbles: true, cancelable: true }));
    await pause();
    check("mac terminal: the message goes after the window has copied", failure() === 0);
    page.close();
  }

  /** Список серверов в файле: выгрузка под паролем, показ содержимого и загрузка только нового. */
  async function listFileScenarios() {
    const page = await openFrame("servers", '[data-server-open="s1"]');
    const { fake: server } = page;
    const calm = async () => { await until(() => server.busy() === 0, "the backend to answer"); await pause(120); };
    const part = (name) => `[data-list-file="${name}"]`;
    const flat = (selector) => page.text(selector).replace(/\s+/g, " ").trim();
    const choose = async (item) => { await page.click(`${part("menu")} button`); await page.click(`[data-menu-item="${item}"]`); await calm(); };
    const errorOf = (name) => page.find(part(name)).closest(".text-field").querySelector(".error").textContent;
    const names = (name) => page.texts(`${part(name)} strong`).join();
    const size = async (width, height) => { Object.assign(page.window.frameElement.style, { width, height }); await pause(100); };
    const fits = (selector) => { const box = page.rect(selector); return box.top >= 0 && box.left >= 0 && box.bottom <= page.window.innerHeight && box.right <= page.window.innerWidth && box.height > 0; };

    // Выгрузка.
    await choose("export");
    check("list file: the export tells what is not in the file and warns about the notes", flat(part("secrets")).includes("Паролей серверов, фраз ключей и паролей sudo в файле не будет") && flat(part("secrets")).includes("в заметках или карточке, уйдёт"), flat(part("secrets")));
    await page.fill(part("password"), "short");
    await page.fill(part("repeat"), "short");
    await page.click(part("submit"));
    check("list file: a short password is refused at its field", errorOf("password").includes("восьми знаков") && server.argsOf("export_server_list").length === 0, errorOf("password"));
    await page.fill(part("password"), "file password");
    await page.fill(part("repeat"), "file pasword");
    await page.click(part("submit"));
    check("list file: a mistyped password is refused at the second field", errorOf("repeat").includes("не совпадают") && server.argsOf("export_server_list").length === 0, errorOf("repeat"));
    await size("640px", "480px");
    check("list file: the export and its buttons fit the smallest window", fits(part("dialog")) && fits(part("submit")));
    await size("1100px", "700px");
    await page.fill(part("repeat"), "file password");
    await page.click(part("submit"));
    await calm();
    check("list file: without a place nothing is written and the password stays", server.argsOf("export_server_list").length === 0 && page.value(part("password")) === "file password" && page.count(part("problem")) === 0);
    server.saveTarget = "/local/list.servmgrbox";
    server.next.export_server_list = () => { throw { kind: "serverListFailed", reason: "notWritten", detail: "No space left on device (os error 28)" }; };
    await page.click(part("submit"));
    await until(() => page.count(part("problem")) === 1, "the reason of the failed export");
    check("list file: a failed export names the reason and keeps the form", flat(part("problem")).includes("прежний, он цел") && flat(part("problem")).includes("No space left on device") && page.count(part("password")) === 1, flat(part("problem")));
    await page.click(part("submit"));
    await until(() => page.count(part("exported")) === 1, "the export");
    const exported = server.argsOf("export_server_list").at(-1);
    check("list file: the export tells how many servers are in the file", exported.path === "/local/list.servmgrbox" && exported.password === "file password" && flat(part("exported")).includes(`${server.servers.length} `), flat(part("exported")));
    await page.click(part("done"));

    // Загрузка.
    await choose("import");
    check("list file: without a file the import does not open", page.count(part("dialog")) === 0);
    server.picked = "/local/photo.png";
    server.listFiles["/local/photo.png"] = { reason: "notList" };
    await choose("import");
    check("list file: another file is named before any password", flat(part("problem")).includes("Это не список серверов") && page.count(part("password")) === 0 && page.count(part("submit")) === 0, flat(part("problem")));
    server.picked = null;
    await page.click(part("another"));
    await calm();
    check("list file: without another file the reason about this one stays", flat(part("problem")).includes("Это не список серверов") && flat(part("path")).includes("photo.png"), flat(part("dialog")));
    server.picked = "/local/newer.servmgrbox";
    server.listFiles["/local/newer.servmgrbox"] = { reason: "tooNew" };
    await page.click(part("another"));
    await calm();
    check("list file: a file of a newer version asks to update the app", flat(part("problem")).includes("Обновите приложение") && page.count(part("password")) === 0, flat(part("problem")));
    const one = (name, change) => ({ name, host: `${name}.example.org`, port: 22, username: "root", ...change });
    server.picked = "/local/list.servmgrbox";
    server.listFiles["/local/list.servmgrbox"] = { password: "file password", preview: { fingerprint: "f1", exportedOn: "2026-12-27", added: [one("<b>web</b>", { host: "web.example.org" }), one("db", { port: 2222 })], known: [{ ...one("gate"), nameHere: "Test", differs: true }, { ...one("Other"), nameHere: "Other", differs: false }], refused: [one("bad", { port: 70000, reason: "badPort", field: "port" }), one("", { reason: "empty", field: "name" })] } };
    await page.click(part("another"));
    await calm();
    await page.fill(part("password"), "wrong password");
    await page.enter(part("password"));
    await calm();
    check("list file: a wrong password can be typed again", errorOf("password").includes("Пароль не подошёл, или файл повреждён") && page.count(part("preview")) === 0 && page.find(part("password")) === page.window.document.activeElement, errorOf("password"));
    const before = server.servers.length;
    await page.fill(part("password"), "file password");
    await page.enter(part("password"));
    await until(() => page.count(part("preview")) === 1, "the content of the file");
    check("list file: new servers are named with their addresses, a name with markup as text", names("added") === "<b>web</b>,db" && page.count(`${part("added")} b`) === 0 && flat(part("added")).includes("root@db.example.org:2222") && flat(part("added")).includes("Будут добавлены 2 сервера"), flat(part("added")));
    check("list file: a server that is here is told apart and is said to stay", flat(part("known")).includes("здесь называется «Test»; в файле он другой, но изменён не будет") && page.texts(`${part("known")} li`)[1] === "Otherroot@Other.example.org", flat(part("known")));
    check("list file: a server that does not fit is named with the reason", flat(part("refused")).includes("root@bad.example.org:70000") && flat(part("refused")).includes("порт не от 1 до 65535") && flat(part("refused")).includes("не заполнено: Название"), flat(part("refused")));
    check("list file: nothing is added before the consent", server.servers.length === before && server.argsOf("import_server_list").length === 0 && flat(part("submit")) === "Добавить 2 сервера", flat(part("submit")));
    server.listFiles["/local/list.servmgrbox"].preview.fingerprint = "f2";
    await page.click(part("submit"));
    await until(() => page.count(part("problem")) === 1, "the refusal of the changed file");
    check("list file: a file changed after the look is not imported", flat(part("problem")).includes("Файл изменился") && page.count(part("preview")) === 0 && server.servers.length === before, flat(part("problem")));
    await page.enter(part("password"));
    await until(() => page.count(part("preview")) === 1, "the new content of the file");
    await page.click(part("submit"));
    await until(() => page.count(part("imported")) === 1, "the import");
    check("list file: the result tells how many were added and that passwords are to be entered", flat(part("dialog")).includes("Добавлены 2 сервера") && flat(part("dialog")).includes("Паролей в файле не было"), flat(part("dialog")));
    await page.click(part("cancel"));
    check("list file: the new servers are in the list and nothing connects to them", page.count('[data-server="loaded-0"]') === 1 && page.count('[data-server="loaded-1"]') === 1 && page.count('[data-server="loaded-0"] b') === 0 && server.argsOf("connect_server").length === 0);

    // Всё уже есть.
    server.listFiles["/local/list.servmgrbox"].preview = { fingerprint: "f3", exportedOn: "2026-12-27", added: [], known: [{ ...one("db"), nameHere: "db", differs: false }], refused: [] };
    await choose("import");
    await page.fill(part("password"), "file password");
    await page.enter(part("password"));
    await until(() => page.count(part("preview")) === 1, "the content of the file");
    check("list file: with nothing new there is no button to import", flat(part("nothing")).includes("Добавлять нечего") && page.count(part("submit")) === 0, flat(part("nothing")));
    await page.click(part("cancel"));

    server.listFiles["/local/list.servmgrbox"].preview = { fingerprint: "f3", exportedOn: "2026-12-27", added: [], known: [], refused: [one("bad", { port: 70000, reason: "badPort", field: "port" })] };
    await choose("import");
    await page.fill(part("password"), "file password");
    await page.enter(part("password"));
    await until(() => page.count(part("preview")) === 1, "the content of the file");
    check("list file: new servers that do not fit are not called absent", flat(part("nothing")).includes("загрузить нельзя") && !flat(part("nothing")).includes("новых серверов в файле нет"), flat(part("nothing")));
    await page.click(part("cancel"));

    // Пятьдесят серверов в самом маленьком окне.
    server.listFiles["/local/list.servmgrbox"].preview = { fingerprint: "f4", exportedOn: "2026-12-27", added: Array.from({ length: 50 }, (_, place) => one(`web-${place}`)), known: [], refused: [] };
    await size("640px", "480px");
    await choose("import");
    await page.fill(part("password"), "file password");
    await page.enter(part("password"));
    await until(() => page.count(`${part("added")} li`) === 50, "fifty servers");
    check("list file: fifty servers scroll and the button stays in sight", fits(part("dialog")) && fits(part("submit")) && flat(part("submit")) === "Добавить 50 серверов");
    server.next.import_server_list = () => { throw { kind: "serverFailed", reason: "notWritten", field: null, detail: "database is locked" }; };
    await page.click(part("submit"));
    await until(() => page.count(part("problem")) === 1, "the reason of the failed import");
    check("list file: the reason of a failure is in sight above a long list", fits(part("problem")) && page.rect(part("problem")).bottom <= page.rect(part("submit")).top && flat(part("problem")).includes("database is locked") && fits(part("submit")), flat(part("problem")));
    page.close();

    // Пустой список: выгружать нечего, а загрузка стоит рядом с добавлением первого сервера.
    const empty = await openFrame("noServers", part("open-import"));
    check("list file: an empty list offers only the import", empty.count(part("menu")) === 0 && empty.text(part("open-import")).includes("Загрузить список из файла"));
    empty.fake.picked = "/local/list.servmgrbox";
    empty.fake.listFiles["/local/list.servmgrbox"] = { password: "file password", preview: { fingerprint: "f1", exportedOn: "2026-12-27", added: [one("web")], known: [], refused: [] } };
    await empty.click(part("open-import"));
    await empty.fill(part("password"), "file password");
    await empty.enter(part("password"));
    await until(() => empty.count(part("preview")) === 1, "the content of the file");
    await empty.click(part("submit"));
    await until(() => empty.count(part("imported")) === 1, "the import into the empty list");
    check("list file: the result stays when the list is not empty any more", empty.count('[data-server="loaded-0"]') === 1 && empty.count(part("dialog")) === 1);
    empty.close();
  }

  /** Переход сервера с пароля на SSH-ключ: выбор, создание, отказы и итог. */
  async function keySwitchScenarios() {
    const at = (name) => `[data-switch="${name}"]`;
    const key = (name) => `[data-switch-key="${name}"]`;
    const start = async (seed) => {
      const page = await openFrame(seed, '[data-shell="connect"]');
      const calm = async () => { await until(() => page.fake.busy() === 0, "the backend to answer"); await pause(120); };
      const flat = (selector) => page.text(selector).replace(/\s+/g, " ").trim();
      const connect = async () => { await page.click('[data-shell="connect"]'); await until(() => page.count('[data-keys="table"]') === 1, "the keys"); await calm(); };
      const open = async () => { await page.click('[data-keys="switch"]'); await until(() => page.count(key("new")) === 1, "the window"); await calm(); };
      return { page, server: page.fake, calm, flat, connect, open, shown: () => page.count(at("dialog")) === 1, sent: () => page.fake.argsOf("switch_to_key") };
    };
    const menu = async (page, action) => { await page.click(".server-button"); await until(() => page.count('[role="menuitem"]') > 0, "the menu"); const items = page.texts('[role="menuitem"]'); const index = items.findIndex((text) => text.includes(action)); if (index >= 0) { page.window.document.querySelectorAll('[role="menuitem"]')[index].click(); await pause(); } return items; };

    // Выбор: каждый ключ с причиной, ни один не выбран за пользователя.
    const first = await start("keySwitch");
    let { page, server, calm, flat, connect, open, shown, sent } = first;
    await connect();
    check("key switch: the section says how the app signs in and offers the switch", flat('[data-keys="offer"]').includes("по паролю") && page.count('[data-keys="switch"]') === 1, flat('[data-keys="offer"]'));
    await open();
    const names = page.attrs("[data-switch-key]", "data-switch-key").join();
    check("key switch: the keys of the computer, of the agent and a new one are offered", names === "lone,locked,old,plain,shared,vault key,signed,new", names);
    check("key switch: nothing is chosen for the user", page.count(".choice input:checked") === 0 && page.attr(at("submit"), "disabled") !== null);
    const closed = [...page.window.document.querySelectorAll("[data-switch-key]:has(input:disabled)")].map((element) => element.dataset.switchKey).join();
    check("key switch: keys that will not do are shown with the reason", closed === "lone,old,signed" && flat(key("lone")).includes(".pub") && flat(key("old")).includes("старый формат") && flat(key("signed")).includes("сертификат"), `${closed} ${flat(key("lone"))}`);
    check("key switch: it is said what will happen and that the password stays", ["пользователю root", "проверит вход", "продолжит работать"].every((part) => flat(".facts").includes(part)), flat(".facts"));
    const [content, footer] = [".content", "footer"].map((part) => page.rect(`${at("dialog")} ${part}`));
    check("key switch: the keys scroll and never lie under the buttons", content.bottom <= footer.top + 1 && footer.bottom <= 700, `${content.bottom} / ${footer.top}..${footer.bottom}`);

    // Фраза: её просят только там, где она нужна, и ошибка стоит у поля.
    await page.click(`${key("shared")} input`);
    check("key switch: a saved passphrase is not asked for", page.count(at("phrase")) === 0 && flat(key("shared")).includes("уже сохранена"));
    await page.click(`${key("locked")} input`);
    await page.fill(at("phrase"), "wrong words");
    await page.click(at("submit"));
    await calm();
    check("key switch: a wrong passphrase is named at its field", page.attr(at("phrase"), "aria-invalid") === "true" && flat(".fields").includes("Фраза не подходит") && page.count(at("problem")) === 0 && shown(), flat(".fields").slice(-200));
    const [field, chosenKey] = [page.rect(at("phrase")), page.rect(key("locked"))];
    check("key switch: the passphrase stands right under its key and has the cursor", field.top >= chosenKey.bottom && field.top < page.rect(key("old")).top && page.window.document.activeElement === page.find(at("phrase")), `${field.top} ${chosenKey.bottom}`);
    await page.click(`${key("plain")} input`);
    await page.click(`${key("locked")} input`);
    check("key switch: another key forgets the passphrase and the reason", page.value(at("phrase")) === "" && page.attr(at("phrase"), "aria-invalid") === "false");

    // Отказы: каждый назван, вход остался по паролю, окно на месте.
    await page.click(`${key("plain")} input`);
    const refused = async (failure) => { server.next.switch_to_key = () => { throw failure; }; await page.click(at("submit")); await calm(); return flat(at("problem")); };
    let words = await refused(server.keyLoginFailure("obstacle", { obstacle: { kind: "pubkeyOff" } }));
    check("key switch: a known obstacle is named and nothing was written", words.includes("PubkeyAuthentication no") && words.includes("Ничего не записано") && words.includes("по-прежнему входит на сервер по паролю"), words);
    words = await refused(server.keyLoginFailure("unfit", { verdict: { kind: "tooShort", required: 3072 } }));
    check("key switch: an unfit key is explained", words.includes("не короче 3072"), words);
    words = await refused(server.keyLoginFailure("restricted", { verdict: { kind: "commandOnly" } }));
    check("key switch: a restricted line of the same key is explained", words.includes("с ограничением") && words.includes("только команду"), words);
    const { kind: _kind, ...connection } = server.connectionFailure("authentication", "s1", "<b>denied</b>", null, { method: "privateKey", key: "/home/u/.ssh/plain" });
    words = await refused(server.keyLoginFailure("loginFailed", { connection, obstacle: { kind: "writable", path: "/home/u" }, left: { path: "/home/u/.ssh/authorized_keys", sure: true } }));
    check("key switch: a rejected login tells the reason, the likely cause and what stayed", ["Войти по этому ключу не удалось", "Вероятная причина", "/home/u может писать", "<b>denied</b>", "Строка ключа осталась на сервере: /home/u/.ssh/authorized_keys"].every((part) => words.includes(part)) && page.count(`${at("problem")} b`) === 0, words);
    words = await refused(server.keyLoginFailure("writeLost", { detail: "socket closed", left: { path: "/home/u/.ssh/authorized_keys", sure: false } }));
    check("key switch: a line that may have stayed is not called certain", words.includes("могла остаться") && words.includes("socket closed"), words);
    words = await refused(server.keyFailure("noSpace", { detail: "write failed" }));
    check("key switch: a refusal of the key file keeps its own words", words.includes("не хватило места") && words.includes("write failed") && words.includes("по-прежнему"), words);
    check("key switch: the buttons stay in sight under a long refusal", page.rect(at("submit")).bottom <= 700 && page.rect(at("submit")).height > 0);
    check("key switch: the server still signs in with the password", server.servers[0].authMethod === "password" && page.count('[data-keys="offer"]') === 1);

    // Отмена и вопрос о работе, которая оборвётся.
    server.hold("switch_to_key");
    await page.click(at("submit"));
    await until(() => page.count(at("stage")) === 1, "the running switch");
    check("key switch: the running switch is told and the keys are closed", flat(at("stage")).includes("проверяем вход") && page.attr(".fields", "disabled") !== null && page.attr(at("submit"), "disabled") !== null);
    server.next.switch_to_key = () => { throw { kind: "cancelled", message: "Operation cancelled" }; };
    await page.click(at("cancel"));
    check("key switch: the button asks the backend to stop", server.argsOf("cancel_operation").length === 1 && shown());
    server.release("switch_to_key");
    await calm();
    check("key switch: a cancelled switch says that nothing changed", flat(at("cancelled")).includes("ничего не изменилось") && page.count(at("problem")) === 0, flat(at("cancelled")));
    page.window.dispatchEvent(new KeyboardEvent("keydown", { key: "Escape", bubbles: true, cancelable: true }));
    await pause(100);
    check("key switch: Escape closes the window", !shown());

    await page.click('[data-section="terminal"]');
    await until(() => page.count("[data-dock-tab]") === 1, "the terminal");
    await calm();
    server.terminalJob = { state: "running", name: "vim" };
    await open();
    await page.click(`${key("plain")} input`);
    const before = sent().length;
    await page.click(at("submit"));
    await until(() => page.count('[data-shell="confirm"]') === 1, "the question about the terminal");
    const question = flat('[data-shell="confirm"]');
    check("key switch: the question names the work and the servers behind this one", question.includes("Перейти на ключ и закрыть соединения?") && question.includes("vim") && question.includes("Inner"), question);
    await page.click('[data-shell="confirm-no"]');
    await calm();
    check("key switch: refusing changes nothing and keeps the choice", sent().length === before && shown() && page.count(`${key("plain")} input:checked`) === 1);

    // Удача: окно закрыто, сервер подключён заново, ключ отмечен, кнопки больше нет.
    await page.click(at("submit"));
    await page.click('[data-shell="confirm-yes"]');
    await until(() => page.count('[data-keys="notice"]') === 1, "the outcome");
    await calm();
    check("key switch: the app connects again with the key", !shown() && server.argsOf("connect_server").length === 2 && page.count('[data-keys="own"]') === 1);
    check("key switch: the outcome names the key and says the password still works", flat('[data-keys="notice"]').includes("по ключу plain") && flat('[data-keys="notice"]').includes("Пароль на сервере по-прежнему работает"), flat('[data-keys="notice"]'));
    check("key switch: the switch is not offered again", page.count('[data-keys="offer"]') === 0 && !(await menu(page, "нет такого")).some((text) => text.includes("Перейти на SSH-ключ")));
    const last = sent().at(-1);
    check("key switch: the path and the known settings are sent, and no passphrase", last.key.path === "/home/u/.ssh/plain" && last.key.phrase === null && last.settings?.requiredRsaSize === 1024, JSON.stringify(last));
    page.close();

    // Ключей нет: окно сразу предлагает создать.
    ({ page, server, calm, flat, connect, open, shown, sent } = await start("noKeys"));
    await connect();
    await open();
    check("key switch: without keys a new one is offered at once", page.count(`${key("new")} input:checked`) === 1 && page.count("[data-switch-key]") === 1 && page.count(at("phrase-new")) === 1 && page.count(at("problem")) === 0);
    await page.click(at("submit"));
    check("key switch: a passphrase is wanted", page.attr(at("phrase-new"), "aria-invalid") === "true" && server.argsOf("create_login_key").length === 0);
    await page.fill(at("phrase-new"), "right words");
    await page.fill(at("phrase-repeat"), "right word");
    await page.click(at("submit"));
    check("key switch: passphrases that differ are named at the second field", page.attr(at("phrase-repeat"), "aria-invalid") === "true" && page.attr(at("phrase-new"), "aria-invalid") === "false" && page.window.document.activeElement === page.find(at("phrase-repeat")) && server.argsOf("create_login_key").length === 0);
    await page.click(at("bare"));
    check("key switch: a key without a passphrase is a choice with a warning", page.count(at("phrase-new")) === 0 && flat(at("bare-warning")).includes("любой, кто получит файл"));
    await page.click(at("bare"));
    await page.fill(at("phrase-new"), "right words");
    await page.fill(at("phrase-repeat"), "right words");

    // Ключ создан, а сервер отказал: второй раз создавать его не нужно.
    server.next.switch_to_key = () => { throw server.keyLoginFailure("noShell"); };
    await page.enter(at("phrase-repeat"));
    await calm();
    check("key switch: a created key stays chosen after a refusal", flat(at("created")).includes("/home/u/.ssh/servmgrbox_ed25519") && page.count(`${key("servmgrbox_ed25519")} input:checked`) === 1 && page.value(at("phrase")) === "right words" && page.count(at("problem")) === 1, flat(at("created")));
    await page.click(at("submit"));
    await until(() => page.count('[data-keys="notice"]') === 1, "the outcome of the second try");
    check("key switch: the second try uses the same key", server.argsOf("create_login_key").length === 1 && sent().length === 2 && sent()[1].key.phrase === "right words" && server.servers[0].authMethod === "privateKey");
    page.close();

    // Меню сервера: сначала подключение, а без него окна нет.
    ({ page, server, calm, flat, shown, sent } = await start("keySwitch"));
    server.next.connect_server = () => { throw server.connectionFailure("timeout", "s1", "timed out"); };
    await menu(page, "Перейти на SSH-ключ");
    await until(() => page.count('[data-shell="connect-failure"]') === 1, "the failed connection");
    check("key switch: without a connection the reason is shown and no window", !shown() && page.count('[data-shell="connect-failure"]') === 1);
    await menu(page, "Перейти на SSH-ключ");
    await until(() => page.count(at("dialog")) === 1, "the window from the menu");
    await calm();
    check("key switch: the menu opens the window over the keys", page.count('[data-keys="table"]') === 1);

    // Ключ агента: сказано о подтверждении, и отправлена его открытая половина.
    await page.click(`${key("vault key")} input`);
    check("key switch: a key of the agent warns about the confirmation", flat(at("agent")).includes("подтверждение") && page.count(at("phrase")) === 0);
    await page.click(at("submit"));
    await until(() => page.count('[data-keys="notice"]') === 1, "the outcome with the agent");
    check("key switch: the public half of the agent is sent", sent().at(-1).key.kind === "agent" && sent().at(-1).key.publicKey.endsWith("vault key") && server.servers[0].authMethod === "agent");
    await calm();
    check("key switch: a server that signs in through the agent gets no offer", page.count('[data-keys="offer"]') === 0 && !(await menu(page, "нет такого")).some((text) => text.includes("Перейти на SSH-ключ")));
    page.close();

    // Наименьшее окно и английский язык: кнопки на месте, поле с ошибкой видно, русских слов нет.
    ({ page, server, calm, flat, connect, open } = await start("keySwitchEnglish"));
    Object.assign(page.window.frameElement.style, { width: "640px", height: "480px" });
    await connect();
    await open();
    await page.click(`${key("new")} input`);
    await page.click(at("submit"));
    const [wrong, buttons, view] = [page.rect(at("phrase-new")), page.rect(at("submit")), page.rect(`${at("dialog")} .content`)];
    check("key switch: in the smallest window the field to correct and the buttons are in sight", buttons.bottom <= 480 && buttons.right <= 640 && wrong.top >= view.top && wrong.bottom <= view.bottom, `${wrong.top}..${wrong.bottom} in ${view.top}..${view.bottom}, ${buttons.bottom}`);
    check("key switch: nothing runs out of the window sideways", page.find(`${at("dialog")} .content`).scrollWidth <= page.find(`${at("dialog")} .content`).clientWidth);
    server.next.create_login_key = () => { throw server.keyLoginFailure("notCreated", { detail: "disk full" }); };
    await page.click(at("bare"));
    await page.click(at("submit"));
    await calm();
    check("key switch: a key that could not be created is explained", flat(at("problem")).includes("could not be created") && flat(at("problem")).includes("disk full") && server.argsOf("switch_to_key").length === 0, flat(at("problem")));
    check("key switch: the English window has no Russian words", !/[а-яё]/iu.test(flat(at("dialog"))), flat(at("dialog")).match(/\S*[а-яё]+\S*/iu)?.[0] ?? "");
    page.close();
  }

  const framed = [macTerminalScenarios, overviewScenarios, filesScenarios, servicesScenarios, cronScenarios, containersScenarios, composeScenarios, keysScenarios, keySwitchScenarios, firewallScenarios, usersScenarios, packagesScenarios, socketsScenarios, tunnelsScenarios, commandsScenarios, processesScenarios, diskScenarios, maintenanceScenarios, securityScenarios, dockScenarios, loginScenarios, cardScenarios, inventoryScenarios, sweepScenarios, quitScenarios, serversScenarios, listFileScenarios, problemsScenarios, messagesScenarios, summaryScenarios, helpScenarios];

  /**
   * Выполняет сценарии. Адрес с `#cron` оставляет один набор в кадре: так его
   * быстрее отлаживать. Перед сдачей нужен полный прогон.
   */
  async function run() {
    try {
      const only = framed.find((scenarios) => scenarios.name === `${location.hash.slice(1)}Scenarios`);
      if (only) return await only();
      // Наборы общей страницы зависят друг от друга, поэтому отдельно от кадров идут только все вместе.
      const wanted = location.hash === "#shared" ? [] : framed;
      await openServer("s1");
      await editorScenarios();
      await keyScenarios();
      await otherServerScenarios();
      await awayScenarios();
      await pathScenarios();
      await hostKeyScenarios();
      await shellScenarios();
      await operationScenarios();
      await backgroundScenarios();
      await connectionScenarios();
      for (const scenarios of wanted) await scenarios();
    } catch (error) {
      results.push(`ERROR ${error instanceof Error ? error.message : String(error)}`);
    } finally {
      report.unmocked = [...new Set(fake.unmocked)];
      report.failed = results.filter((line) => !line.startsWith("ok")).length + report.unmocked.length;
      report.done = true;
      showPanel();
    }
  }

  // В кадре с заданным состоянием работает только интерфейс: проверяет его внешняя страница.
  if (!location.search) window.addEventListener("load", () => { void run(); });
})();
