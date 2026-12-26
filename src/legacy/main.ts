import { invoke } from "@tauri-apps/api/core";
import { icon } from "./icons";
import { runLocal, setPrompts } from "../shared/api/operations";
import { closeAllSessions, closeSession, disconnectSession } from "../shared/api/sessions";
import { errorText } from "../shared/lib/error-text";
import { OperationCancelledError } from "../shared/lib/operation-queue";
import { closeCustomSelects, enhanceSelects, syncCustomSelect } from "./select-controls";
import { connectLegacy, publish, reportConnectionClosed, reportServerSaved } from "./bridge";
import { applyDrafts, captureDrafts, captureFocus, restoreFocus, type FormDraft } from "./form-drafts";
import { escapeHtml } from "./escape";
import type { HostKeyMismatch, HostKeyUnknown, MasterPasswordPromptMode, ModalKind } from "./types";
import type {
  CredentialStatus,
  ServerProfile,
  ServerSaveResult,
  SshConfigEntry,
  SshSources,
} from "../shared/api/models";
import "./styles.css";

/** Узел старого кода. Каркас помещает его в свою область содержимого. */
const root = document.createElement("div");
root.id = "legacy";
root.lang = "en";

let snapshot: { servers: ServerProfile[]; sshKeys: SshSources["keys"]; sshConfigEntries: SshConfigEntry[] } = { servers: [], sshKeys: [], sshConfigEntries: [] };
let loading = true;
let errorMessage = "";
let modal: ModalKind = null;
/**
 * Окна, которые заслонил вопрос о ключе сервера или мастер-пароле, снизу
 * вверх. Вопрос может прийти от фоновой операции, когда открыт редактор или
 * форма: после ответа заслонённое окно возвращается на экран.
 */
let modalsBehind: Exclude<ModalKind, null>[] = [];
/**
 * Формы, в которые пользователь что-то ввёл и ещё не отправил. Набранное в них
 * переживает перерисовку экрана: её может вызвать и чужая фоновая операция.
 */
const changedForms = new Set<string>();
/** Черновики форм, окно которых заслонено вопросом. */
let heldDrafts: FormDraft[] = [];
let editingServer: ServerProfile | null = null;
let credentialStatus: CredentialStatus = { configured: false, unlocked: false };
let masterPasswordPrompt: { mode: MasterPasswordPromptMode; error: string } | null = null;
let masterPasswordWaiter: Promise<string | null> | null = null;
let finishMasterPasswordWaiter: ((value: string | null) => void) | null = null;
let appDialogPrompt: { title: string; message: string; kind: "info" | "warning"; confirmLabel: string; cancelLabel?: string } | null = null;
/** Ответ на вопрос: согласие, вторая кнопка или закрытие окна крестиком и клавишей Escape. */
type AppDialogAnswer = "accept" | "decline" | "dismiss";
let finishAppDialogWaiter: ((value: AppDialogAnswer) => void) | null = null;
/** Вопрос о ключе сервера. `serverId` — сервер операции, которой нужен ответ: открыт может быть другой. */
let hostKeyPrompt: { mismatch?: HostKeyMismatch; unknown?: HostKeyUnknown; error: string; serverId: string } | null = null;
let hostKeyWaiter: Promise<boolean> | null = null;
let finishHostKeyWaiter: ((trust: boolean) => void) | null = null;
let credentialSettingsError = "";
let credentialSettingsNotice = "";
function errorKind(error: unknown): string | null {
  const structured = error !== null && typeof error === "object" ? (error as { kind?: unknown }) : null;
  return structured && typeof structured.kind === "string" ? structured.kind : null;
}

/** Открывает окно вопроса поверх того, что открыто сейчас. */
function openQuestionModal(kind: "host-key" | "master-password"): void {
  if (modal && modal !== kind) modalsBehind.push(modal);
  modal = kind;
}

/** Закрывает окно вопроса и возвращает на экран то, что он заслонил. */
function closeQuestionModal(): void {
  modal = modalsBehind.pop() ?? null;
}

/**
 * Закрывает окно формы после её действия. Действие могло идти долго: за это
 * время форму могли закрыть и открыть другое окно или получить вопрос от
 * другой операции. Чужое окно остаётся на месте; закрыть вопрос значило бы
 * оставить без ответа всех, кто его ждёт.
 */
function closeOwnModal(kind: Exclude<ModalKind, null>): void {
  if (modal === kind) modal = null;
  else modalsBehind = modalsBehind.filter((behind) => behind !== kind);
}

function requestHostKeyDecision(mismatch: HostKeyMismatch, serverId: string): Promise<boolean> {
  if (hostKeyWaiter) return hostKeyWaiter;
  hostKeyPrompt = { mismatch, error: "", serverId };
  openQuestionModal("host-key");
  errorMessage = "";
  hostKeyWaiter = new Promise<boolean>((resolve) => { finishHostKeyWaiter = resolve; });
  render();
  return hostKeyWaiter;
}

function requestHostKeyTrust(unknown: HostKeyUnknown, serverId: string): Promise<boolean> {
  if (hostKeyWaiter) return hostKeyWaiter;
  hostKeyPrompt = { unknown, error: "", serverId };
  openQuestionModal("host-key");
  errorMessage = "";
  hostKeyWaiter = new Promise<boolean>((resolve) => { finishHostKeyWaiter = resolve; });
  render();
  return hostKeyWaiter;
}

function finishHostKeyPrompt(trust: boolean): void {
  const finish = finishHostKeyWaiter;
  finishHostKeyWaiter = null;
  hostKeyWaiter = null;
  hostKeyPrompt = null;
  closeQuestionModal();
  render();
  finish?.(trust);
}

function credentialPromptMode(error: unknown): MasterPasswordPromptMode {
  return errorKind(error) === "masterPasswordSetupRequired" ? "setup" : "unlock";
}

function requestMasterPassword(mode: MasterPasswordPromptMode, error = ""): Promise<string | null> {
  if (masterPasswordWaiter) return masterPasswordWaiter;
  masterPasswordPrompt = { mode, error };
  openQuestionModal("master-password");
  errorMessage = "";
  masterPasswordWaiter = new Promise<string | null>((resolve) => { finishMasterPasswordWaiter = resolve; });
  render();
  window.setTimeout(() => root.querySelector<HTMLInputElement>('form[data-form="master-password"] input')?.focus(), 0);
  return masterPasswordWaiter;
}

function finishMasterPasswordPrompt(value: string | null): void {
  const finish = finishMasterPasswordWaiter;
  finishMasterPasswordWaiter = null;
  masterPasswordWaiter = null;
  masterPasswordPrompt = null;
  closeQuestionModal();
  render();
  finish?.(value);
}

async function unlockForCredentialError(error: unknown): Promise<void> {
  const mode = credentialPromptMode(error);
  let promptError = "";
  while (true) {
    const password = await requestMasterPassword(mode, promptError);
    if (password === null) throw new OperationCancelledError();
    try {
      credentialStatus = await invoke<CredentialStatus>("unlock_credentials", { masterPassword: password });
      return;
    } catch (unlockError) {
      if (errorKind(unlockError) === "masterPasswordInvalid") {
        promptError = "That master password did not unlock the local credential vault. Try again.";
        continue;
      }
      throw unlockError;
    }
  }
}

setPrompts({ unlock: unlockForCredentialError, trustHostKey: requestHostKeyTrust, replaceHostKey: requestHostKeyDecision });

/** Показывает ошибку действия старого кода над экраном каркаса. */
function setError(error: unknown): void {
  if (error instanceof OperationCancelledError || errorText(error).toLowerCase().includes("operation cancelled")) return;
  errorMessage = errorText(error);
  render();
}

function render(): void {
  const captured = captureDrafts(root, changedForms);
  const drafts = [...captured, ...heldDrafts.filter((held) => !captured.some((draft) => draft.form === held.form))];
  const focus = captureFocus(root);
  root.innerHTML = `${modal ? renderModal() : ""}${appDialogPrompt ? renderAppDialog() : ""}`;
  const kept = applyDrafts(root, drafts);
  // Черновик формы, которой на экране нет, хранится, только пока её окно заслонено вопросом.
  heldDrafts = modalsBehind.length ? drafts : [];
  if (!modalsBehind.length) for (const name of changedForms) if (!kept.has(name)) changedForms.delete(name);
  enhanceSelects(root);
  restoreFocus(root, focus);
  publishState();
}

/** Сообщает каркасу всё, что он показывает о старом коде. */
function publishState(): void {
  publish({
    ready: !loading,
    error: errorMessage,
    servers: snapshot.servers,
    dialogOpen: Boolean(modal || appDialogPrompt),
  });
}

function normalizedGroupName(groupName?: string): string {
  return groupName?.normalize("NFKC").replace(/[\u200B-\u200D\uFEFF]/gu, "").trim().replace(/\s+/gu, " ") ?? "";
}

function renderAppDialog(): string {
  const prompt = appDialogPrompt;
  if (!prompt) return "";
  const iconName = prompt.kind === "warning" ? "shield" : "info";
  return `<div class="backdrop app-dialog-backdrop" data-app-dialog><div class="modal modal-small app-dialog" role="alertdialog" aria-modal="true"><div class="modal-head"><div><div class="eyebrow">servmgrbox</div><h2>${escapeHtml(prompt.title)}</h2></div><button class="close-button" data-action="dismiss-app-dialog" aria-label="Close dialog">${icon("close")}</button></div><div class="modal-body form-stack"><div class="app-dialog-message ${prompt.kind}">${icon(iconName)}<p>${escapeHtml(prompt.message)}</p></div><div class="modal-actions"><span></span><div class="modal-actions-right">${prompt.cancelLabel ? `<button class="button button-quiet" data-action="cancel-app-dialog">${escapeHtml(prompt.cancelLabel)}</button>` : ""}<button class="button ${prompt.kind === "warning" ? "button-danger" : "button-primary"}" data-action="accept-app-dialog">${escapeHtml(prompt.confirmLabel)}</button></div></div></div></div></div>`;
}

/** Подписи и вид вопроса в окне приложения. */
interface AppDialogOptions { title?: string; kind?: string; confirmLabel?: string; cancelLabel?: string }

/** Спрашивает согласие в окне приложения; всё, кроме согласия, — отказ. */
async function confirm(messageText: string, options: AppDialogOptions = {}): Promise<boolean> {
  if (finishAppDialogWaiter) return false;
  appDialogPrompt = { title: options.title ?? "Confirm action", message: messageText, kind: options.kind === "warning" ? "warning" : "info", confirmLabel: options.confirmLabel ?? "Continue", cancelLabel: options.cancelLabel ?? "Cancel" };
  const waiter = new Promise<AppDialogAnswer>((resolve) => { finishAppDialogWaiter = resolve; });
  root.insertAdjacentHTML("beforeend", renderAppDialog());
  publishState();
  window.setTimeout(() => root.querySelector<HTMLButtonElement>('[data-action="accept-app-dialog"]')?.focus(), 0);
  return await waiter === "accept";
}

/** Закрывает окно вопроса и передаёт ответ тому, кто спрашивал. */
function finishAppDialog(value: AppDialogAnswer): void {
  const finish = finishAppDialogWaiter;
  finishAppDialogWaiter = null;
  appDialogPrompt = null;
  root.querySelector<HTMLElement>("[data-app-dialog]")?.remove();
  publishState();
  finish?.(value);
}

function renderModal(): string {
  if (modal === "server") return renderServerModal();
  if (modal === "security") return renderSecurityModal();
  if (modal === "master-password") return renderMasterPasswordModal();
  if (modal === "host-key") return renderHostKeyModal();
  if (modal === "change-password") return renderChangePasswordModal();
  return renderResetCredentialsModal();
}

function renderModalShell(title: string, subtitle: string, body: string, size = ""): string {
  return `<div class="backdrop" data-backdrop><div class="modal ${size}" role="dialog" aria-modal="true"><div class="modal-head"><div><div class="eyebrow">servmgrbox</div><h2>${title}</h2><p>${subtitle}</p></div><button class="close-button" data-action="close-modal">${icon("close")}</button></div>${body}</div></div>`;
}

function renderHostKeyModal(): string {
  const prompt = hostKeyPrompt;
  if (!prompt) return "";
  // Вопрос мог понадобиться операции другого сервера, а не того, что открыт.
  const profile = snapshot.servers.find((server) => server.id === prompt.serverId);
  const neededBy = profile ? `Needed to reach <strong data-host-key-server>${escapeHtml(profile.name)}</strong>: ` : "";
  if (prompt.unknown) {
    const unknown = prompt.unknown;
    return renderModalShell(
      "First connection to this server",
      `${neededBy}${escapeHtml(unknown.host)}:${unknown.port} is not yet saved in <code>~/.ssh/known_hosts</code>.`,
      `<div class="modal-body form-stack"><div class="credential-warning">${icon("shield")}<div><strong>Review the server's fingerprint before trusting it.</strong><p>servmgrbox never trusts a first-contact host key silently. Verify this fingerprint through a trusted channel before it is added to your known hosts.</p></div></div>${prompt.error ? `<div class="inline-error">${icon("info")}<span>${escapeHtml(prompt.error)}</span></div>` : ""}<div class="host-key-comparison"><div><span>Key type</span><code>${escapeHtml(unknown.keyType)}</code></div><div><span>Fingerprint</span><code>${escapeHtml(unknown.fingerprint)}</code></div></div><p class="security-footnote">Trusting adds this key to <code>~/.ssh/known_hosts</code>; future changes will be flagged.</p><div class="modal-actions"><button type="button" class="button button-quiet" data-action="reject-host-key">Cancel</button><button type="button" class="button button-danger" data-action="trust-host-key">Trust key &amp; connect</button></div></div>`,
      "modal-security",
    );
  }
  const mismatch = prompt.mismatch;
  if (!mismatch) return "";
  const oldKeys = mismatch.oldFingerprints.length
    ? mismatch.oldFingerprints.map((fingerprint) => `<code>${escapeHtml(fingerprint)}</code>`).join("")
    : `<code>Unavailable</code>`;
  return renderModalShell(
    "SSH host identity changed",
    `${neededBy}${escapeHtml(mismatch.host)}:${mismatch.port} presented a different ${escapeHtml(mismatch.keyType)} host key.`,
    `<div class="modal-body form-stack"><div class="credential-warning">${icon("shield")}<div><strong>Verify this change before continuing.</strong><p>A changed host key can be expected after a server rebuild, but it can also indicate that another machine is intercepting the connection.</p></div></div>${prompt.error ? `<div class="inline-error">${icon("info")}<span>${escapeHtml(prompt.error)}</span></div>` : ""}<div class="host-key-comparison"><div><span>Previously trusted</span>${oldKeys}</div><div><span>Presented now</span><code>${escapeHtml(mismatch.newFingerprint)}</code></div></div><p class="security-footnote">Confirm the new fingerprint through a trusted channel before replacing the saved entry in <code>~/.ssh/known_hosts</code>.</p><div class="modal-actions"><button type="button" class="button button-quiet" data-action="reject-host-key">Cancel</button><button type="button" class="button button-danger" data-action="trust-host-key">Trust new key & connect</button></div></div>`,
    "modal-security",
  );
}

function renderServerModal(): string {
  const server = editingServer;
  const isEdit = Boolean(server);
  const bastions = snapshot.servers.filter((candidate) => candidate.id !== server?.id && !profileRouteContains(candidate, server?.id));
  const route = `<div class="form-divider"><span>Connection route</span></div><label class="field"><span>Bastion host <small>optional</small></span><select name="jumpHostId"><option value="">Direct connection</option>${bastions.map((candidate) => `<option value="${escapeHtml(candidate.id)}" ${server?.jumpHostId === candidate.id ? "selected" : ""}>${escapeHtml(profileRouteLabel(candidate))}</option>`).join("")}</select><small class="field-hint">servmgrbox connects to this profile through the selected bastion. Bastions may use another bastion, creating a secure jump chain.</small></label>`;
  return renderModalShell(isEdit ? "Edit connection" : "Connect a server", isEdit ? "Update the profile without losing its saved secrets." : "Credentials are encrypted locally with your master password.", `<form class="modal-body form-stack" data-form="server"><div class="form-grid"><label class="field"><span>Display name</span><input name="name" required value="${escapeHtml(server?.name ?? "")}" placeholder="Production API"/></label><label class="field"><span>Group</span><input name="groupName" value="${escapeHtml(server?.groupName ?? "")}" placeholder="Production"/></label><label class="field field-wide"><span>Host or IP</span><input name="host" required value="${escapeHtml(server?.host ?? "")}" placeholder="203.0.113.10"/></label><label class="field"><span>Port</span><input name="port" type="number" min="1" max="65535" value="${server?.port ?? 22}"/></label><label class="field"><span>Username</span><input name="username" required value="${escapeHtml(server?.username ?? "root")}" placeholder="ubuntu"/></label></div>${snapshot.sshConfigEntries.length ? `<label class="field"><span>Import from ~/.ssh/config</span><select data-field="ssh-config"><option value="">Choose a saved host alias…</option>${snapshot.sshConfigEntries.map((entry) => `<option value="${escapeHtml(entry.alias)}">${escapeHtml(entry.alias)}${entry.host ? ` · ${escapeHtml(entry.host)}` : ""}</option>`).join("")}</select></label>` : ""}${route}<div class="form-divider"><span>Authentication</span></div><div class="auth-switch"><label class="auth-option"><input type="radio" name="authMethod" value="password" ${!server || server.authMethod === "password" ? "checked" : ""}/><span>${icon("shield")}<strong>Password</strong><small>Encrypted in the local vault</small></span></label><label class="auth-option"><input type="radio" name="authMethod" value="privateKey" ${server?.authMethod === "privateKey" ? "checked" : ""}/><span>${icon("key")}<strong>Private key</strong><small>Use a key from ~/.ssh</small></span></label></div><div class="auth-fields" data-auth-fields>${renderAuthFields(server)}</div><div class="form-divider"><span>Organization & context</span></div><label class="field"><span>Tags <small>comma separated</small></span><input name="tags" value="${escapeHtml(server?.tags.join(", ") ?? "")}" placeholder="production, api, eu-west"/></label><label class="field"><span>Notes <small>stored locally and included in search</small></span><textarea name="notes" rows="5" placeholder="Purpose, provider, URLs, emergency steps…">${escapeHtml(server?.notes ?? "")}</textarea></label><label class="favorite-check"><input type="checkbox" name="favorite" ${server?.favorite ? "checked" : ""}/><span></span>Keep this server near the top</label><div class="modal-actions"><button type="button" class="button button-quiet" data-action="close-modal">Cancel</button><div class="modal-actions-right"><button type="button" class="button button-quiet" data-action="save-and-test">${icon("refresh")} Save & test</button><button type="submit" class="button button-primary">${isEdit ? "Save changes" : "Save connection"}</button></div></div></form>`, "modal-server");
}

function profileRouteContains(profile: ServerProfile, serverId?: string): boolean {
  if (!serverId) return false;
  const seen = new Set<string>();
  let current: ServerProfile | undefined = profile;
  while (current && !seen.has(current.id)) {
    if (current.id === serverId) return true;
    seen.add(current.id);
    current = snapshot.servers.find((candidate) => candidate.id === current?.jumpHostId);
  }
  return false;
}

function profileRouteLabel(profile: ServerProfile): string {
  const names: string[] = [];
  const seen = new Set<string>();
  let current: ServerProfile | undefined = profile;
  while (current && !seen.has(current.id)) {
    names.push(current.name);
    seen.add(current.id);
    current = snapshot.servers.find((candidate) => candidate.id === current?.jumpHostId);
  }
  return names.reverse().join(" → ");
}

function renderAuthFields(server: ServerProfile | null, auth = server?.authMethod ?? "password"): string {
  if (auth === "privateKey") return `<label class="field"><span>Private key</span><select name="keyPath"><option value="">Choose a key…</option>${snapshot.sshKeys.map((key) => `<option value="${escapeHtml(key.path)}" ${server?.keyPath === key.path ? "selected" : ""}>${escapeHtml(key.name)} · ${escapeHtml(key.algorithm ?? "private key")}</option>`).join("")}</select>${snapshot.sshKeys.length ? "" : `<small class="field-hint">No keys detected in ~/.ssh. You can still paste a path below.</small>`}<input name="customKeyPath" value="${escapeHtml(server?.keyPath && !snapshot.sshKeys.some((key) => key.path === server.keyPath) ? server.keyPath : "")}" placeholder="/Users/you/.ssh/id_ed25519"/></label><label class="field"><span>Key passphrase <small>optional · leave blank to keep</small></span><input name="keyPassphrase" type="password" autocomplete="new-password" placeholder="Only if the key is encrypted"/></label><label class="field"><span>Sudo password <small>optional · for protected actions</small></span><input name="sudoPassword" type="password" autocomplete="new-password" placeholder="Leave blank if sudo is passwordless"/></label>`;
  return `<label class="field"><span>Password <small>${server ? "leave blank to keep" : ""}</small></span><input name="password" type="password" autocomplete="current-password" placeholder="SSH password"/></label><label class="field"><span>Sudo password <small>optional · leave blank to use passwordless sudo</small></span><input name="sudoPassword" type="password" autocomplete="new-password" placeholder="Only needed for protected actions"/></label>`;
}

function renderCredentialWarning(): string {
  return `<div class="credential-warning" role="note">${icon("info")}<div><strong>Important: your master password cannot be recovered.</strong><p>Write it down somewhere safe. If you forget it, the only recovery option is a complete reset, which permanently deletes every saved SSH password, key passphrase, and sudo password.</p></div></div>`;
}

function renderSecurityModal(): string {
  const status = !credentialStatus.configured
    ? "Not set up yet"
    : credentialStatus.unlocked
      ? "Unlocked for this session"
      : "Locked until you enter your master password";
  return renderModalShell("Saved passwords", "Manage the credentials encrypted on this device.", `<div class="modal-body security-modal-body"><div class="credential-status-card"><span>Vault status</span><strong>${status}</strong><small>Server names and connection details remain in the local profile database; saved secrets are kept in a separate encrypted file.</small></div>${renderCredentialWarning()}${credentialSettingsNotice ? `<div class="security-notice">${icon("check")}<span>${escapeHtml(credentialSettingsNotice)}</span></div>` : ""}${credentialSettingsError ? `<div class="inline-error">${icon("info")}<span>${escapeHtml(credentialSettingsError)}</span></div>` : ""}<div class="security-actions"><button class="button button-quiet" data-action="change-master-password" ${credentialStatus.configured ? "" : "disabled"}>${icon("key")} Change master password</button><button class="button button-danger" data-action="reset-credentials" ${credentialStatus.configured ? "" : "disabled"}>${icon("trash")} Reset all saved credentials</button></div><p class="security-footnote">Resetting removes saved credentials from this device but leaves your server profiles in place. You will create a new master password the next time you save credentials.</p><div class="modal-actions"><button class="button button-quiet" data-action="close-modal">Close</button></div></div>`, "modal-security");
}

function renderMasterPasswordModal(): string {
  const mode = masterPasswordPrompt?.mode ?? "unlock";
  const setup = mode === "setup";
  const promptError = masterPasswordPrompt?.error;
  return renderModalShell(setup ? "Create a master password" : "Unlock saved credentials", setup ? "Protect your local credential vault before continuing." : "Enter your master password to continue the pending operation.", `<form class="modal-body form-stack" data-form="master-password">${renderCredentialWarning()}${promptError ? `<div class="inline-error">${icon("info")}<span>${escapeHtml(promptError)}</span></div>` : ""}<label class="field"><span>Master password</span><input name="masterPassword" type="password" required autocomplete="${setup ? "new-password" : "current-password"}" placeholder="At least 8 characters"/></label>${setup ? `<label class="field"><span>Confirm master password</span><input name="confirmPassword" type="password" required autocomplete="new-password" placeholder="Enter it again"/></label>` : ""}<div class="modal-actions"><button type="button" class="button button-quiet" data-action="close-modal">Cancel</button><button type="submit" class="button button-primary">${setup ? "Protect credentials" : "Unlock and continue"}</button></div></form>`, "modal-security");
}

function renderChangePasswordModal(): string {
  return renderModalShell("Change master password", "Verify the current password, then re-encrypt every saved credential with the new one.", `<form class="modal-body form-stack" data-form="change-password">${renderCredentialWarning()}${credentialSettingsError ? `<div class="inline-error">${icon("info")}<span>${escapeHtml(credentialSettingsError)}</span></div>` : ""}<label class="field"><span>Current master password</span><input name="currentPassword" type="password" required autocomplete="current-password"/></label><div class="form-divider"><span>New password</span></div><label class="field"><span>New master password</span><input name="newPassword" type="password" required autocomplete="new-password" placeholder="At least 8 characters"/></label><label class="field"><span>Confirm new password</span><input name="confirmPassword" type="password" required autocomplete="new-password"/></label><div class="modal-actions"><button type="button" class="button button-quiet" data-action="close-modal">Cancel</button><button type="submit" class="button button-primary">Re-encrypt credentials</button></div></form>`, "modal-security");
}

function renderResetCredentialsModal(): string {
  return renderModalShell("Reset all saved credentials", "This permanently removes every saved secret from this device.", `<form class="modal-body form-stack" data-form="reset-credentials">${renderCredentialWarning()}${credentialSettingsError ? `<div class="inline-error">${icon("info")}<span>${escapeHtml(credentialSettingsError)}</span></div>` : ""}<label class="field"><span>Master password</span><input name="masterPassword" type="password" required autocomplete="current-password"/></label><label class="field"><span>Type RESET to confirm</span><input name="confirmation" required autocomplete="off" placeholder="RESET"/></label><div class="modal-actions"><button type="button" class="button button-quiet" data-action="close-modal">Keep credentials</button><button type="submit" class="button button-danger">Delete saved credentials</button></div></form>`, "modal-security");
}

function renderAuthFieldsForForm(form: HTMLFormElement): void {
  const selected = form.querySelector<HTMLInputElement>('input[name="authMethod"]:checked')?.value ?? "password";
  const target = form.querySelector<HTMLElement>("[data-auth-fields]");
  if (target) {
    target.innerHTML = renderAuthFields(editingServer, selected as "password" | "privateKey");
    enhanceSelects(root, target);
  }
}

async function handleClick(event: MouseEvent): Promise<void> {
  const clickedElement = event.target as HTMLElement;
  const customOption = clickedElement.closest<HTMLButtonElement>(".custom-select-option");
  if (customOption) {
    const picker = customOption.closest<HTMLElement>(".custom-select");
    const select = picker?.querySelector<HTMLSelectElement>("select");
    if (picker && select && !customOption.disabled) {
      select.value = customOption.dataset.value ?? "";
      syncCustomSelect(picker);
      closeCustomSelects(root);
      picker.querySelector<HTMLButtonElement>(".custom-select-trigger")?.focus();
      select.dispatchEvent(new Event("change", { bubbles: true }));
    }
    return;
  }
  const customTrigger = clickedElement.closest<HTMLButtonElement>(".custom-select-trigger");
  if (customTrigger) {
    const picker = customTrigger.closest<HTMLElement>(".custom-select");
    const options = picker?.querySelector<HTMLElement>(".custom-select-options");
    if (picker && options) {
      const opening = !picker.classList.contains("open");
      closeCustomSelects(root, opening ? picker : undefined);
      picker.classList.toggle("open", opening);
      customTrigger.setAttribute("aria-expanded", String(opening));
      options.hidden = !opening;
      if (opening) picker.querySelector<HTMLButtonElement>(".custom-select-option.selected")?.focus();
    }
    return;
  }
  closeCustomSelects(root);
  const target = (event.target as HTMLElement).closest<HTMLElement>("[data-action]");
  if (!target) return;
  const action = target.dataset.action;
  if (!action) return;
  switch (action) {
    case "change-master-password": credentialSettingsError = ""; credentialSettingsNotice = ""; modal = "change-password"; render(); break;
    case "reset-credentials": credentialSettingsError = ""; credentialSettingsNotice = ""; modal = "reset-credentials"; render(); break;
    case "close-modal": closeModal(); break;
    case "accept-app-dialog": finishAppDialog("accept"); break;
    case "cancel-app-dialog": finishAppDialog("decline"); break;
    case "dismiss-app-dialog": finishAppDialog("dismiss"); break;
    case "reject-host-key": finishHostKeyPrompt(false); break;
    case "trust-host-key": finishHostKeyPrompt(true); break;
    case "save-and-test": { const form = root.querySelector<HTMLFormElement>('form[data-form="server"]'); if (form) await saveServerForm(form, true); break; }
  }
}

function handleChange(event: Event): void {
  const input = event.target as HTMLInputElement | HTMLSelectElement;
  if (input.dataset.field === "ssh-config") {
    const entry = snapshot.sshConfigEntries.find((item) => item.alias === input.value);
    const form = input.closest<HTMLFormElement>('form[data-form="server"]');
    if (entry && form) {
      const set = (name: string, value: string) => { const field = form.elements.namedItem(name) as HTMLInputElement | null; if (field) field.value = value; };
      set("host", entry.host ?? "");
      set("username", entry.username ?? "");
      set("port", String(entry.port ?? 22));
      if (entry.keyPath) {
        const radio = form.querySelector<HTMLInputElement>('input[name="authMethod"][value="privateKey"]');
        if (radio) { radio.checked = true; renderAuthFieldsForForm(form); }
        const keySelect = form.elements.namedItem("keyPath") as HTMLSelectElement | null;
        const customKey = form.elements.namedItem("customKeyPath") as HTMLInputElement | null;
        if (keySelect && snapshot.sshKeys.some((key) => key.path === entry.keyPath)) {
          keySelect.value = entry.keyPath;
          const picker = keySelect.closest<HTMLElement>(".custom-select");
          if (picker) syncCustomSelect(picker);
        }
        else if (customKey) customKey.value = entry.keyPath;
      }
    }
    return;
  }
  if (input.name === "authMethod") {
    const form = input.closest<HTMLFormElement>("form");
    if (form) renderAuthFieldsForForm(form);
  }
}

async function handleSubmit(event: SubmitEvent): Promise<void> {
  event.preventDefault();
  const form = event.target as HTMLFormElement;
  const kind = form.dataset.form;
  if (kind === "master-password") await submitMasterPasswordForm(form);
  else if (kind === "change-password") await changeMasterPasswordForm(form);
  else if (kind === "reset-credentials") await resetCredentialsForm(form);
  else if (kind === "server") await saveServerForm(form, false);
}

async function submitMasterPasswordForm(form: HTMLFormElement): Promise<void> {
  const prompt = masterPasswordPrompt;
  if (!prompt || !finishMasterPasswordWaiter) return;
  const data = new FormData(form);
  const password = String(data.get("masterPassword") ?? "");
  if ([...password].length < 8) {
    prompt.error = "Choose a master password that is at least 8 characters long.";
    render();
    return;
  }
  if (prompt.mode === "setup" && password !== String(data.get("confirmPassword") ?? "")) {
    prompt.error = "The two master passwords do not match.";
    render();
    return;
  }
  finishMasterPasswordPrompt(password);
}

async function changeMasterPasswordForm(form: HTMLFormElement): Promise<void> {
  const data = new FormData(form);
  const currentPassword = String(data.get("currentPassword") ?? "");
  const newPassword = String(data.get("newPassword") ?? "");
  const confirmation = String(data.get("confirmPassword") ?? "");
  credentialSettingsError = "";
  if ([...newPassword].length < 8) credentialSettingsError = "Choose a new master password that is at least 8 characters long.";
  else if (newPassword !== confirmation) credentialSettingsError = "The two new master passwords do not match.";
  if (credentialSettingsError) { render(); return; }
  try {
    credentialStatus = await invoke<CredentialStatus>("change_master_password", { currentPassword, newPassword });
    forgetAllConnections();
    errorMessage = "";
    credentialSettingsError = "";
    credentialSettingsNotice = "Master password changed. All saved credentials were re-encrypted with the new password.";
    modal = "security";
    render();
  } catch (error) {
    credentialSettingsError = errorKind(error) === "masterPasswordInvalid"
      ? "The current master password is incorrect."
      : errorText(error);
    render();
  }
}

async function resetCredentialsForm(form: HTMLFormElement): Promise<void> {
  const data = new FormData(form);
  const password = String(data.get("masterPassword") ?? "");
  const confirmation = String(data.get("confirmation") ?? "");
  credentialSettingsError = "";
  if (confirmation !== "RESET") credentialSettingsError = "Type RESET exactly to confirm this irreversible action.";
  if (credentialSettingsError) { render(); return; }
  try {
    await invoke("reset_credentials", { masterPassword: password });
    forgetAllConnections();
    credentialStatus = { configured: false, unlocked: false };
    errorMessage = "";
    credentialSettingsError = "";
    credentialSettingsNotice = "All saved credentials were deleted. Your server profiles are still here.";
    modal = "security";
    render();
  } catch (error) {
    credentialSettingsError = errorKind(error) === "masterPasswordInvalid"
      ? "The master password is incorrect. Nothing was reset."
      : errorText(error);
    render();
  }
}

async function saveServerForm(form: HTMLFormElement, testAfter: boolean): Promise<void> {
  const data = new FormData(form);
  const authMethod = String(data.get("authMethod") ?? "password") as "password" | "privateKey";
  const customKeyPath = String(data.get("customKeyPath") ?? "").trim();
  const selectedKeyPath = String(data.get("keyPath") ?? "").trim();
  const password = String(data.get("password") ?? "");
  const keyPassphrase = String(data.get("keyPassphrase") ?? "");
  const sudoPassword = String(data.get("sudoPassword") ?? "");
  const payload: Record<string, unknown> = {
    id: editingServer?.id,
    name: String(data.get("name") ?? ""),
    host: String(data.get("host") ?? ""),
    username: String(data.get("username") ?? ""),
    port: Number(data.get("port") ?? 22),
    authMethod,
    keyPath: authMethod === "privateKey" ? customKeyPath || selectedKeyPath || undefined : undefined,
    jumpHostId: String(data.get("jumpHostId") ?? "").trim() || undefined,
    groupName: normalizedGroupName(String(data.get("groupName") ?? "")) || undefined,
    tags: String(data.get("tags") ?? "").split(",").map((tag) => tag.trim()).filter(Boolean),
    notes: String(data.get("notes") ?? ""),
    favorite: data.get("favorite") === "on",
  };
  if (!editingServer || password) payload.password = password;
  if (!editingServer || keyPassphrase) payload.keyPassphrase = keyPassphrase;
  if (!editingServer || sudoPassword) payload.sudoPassword = sudoPassword;
  errorMessage = ""; render();
  try {
    const result = await runLocal<ServerSaveResult>("save_server", { draft: payload });
    const saved = result.server;
    for (const invalidatedServerId of result.invalidatedServerIds) forgetConnection(invalidatedServerId);
    await refreshSnapshot();
    const created = !editingServer;
    editingServer = null;
    closeOwnModal("server");
    render();
    reportServerSaved({ serverId: saved.id, created, connect: testAfter });
  } catch (error) { setError(error); }
}

async function duplicateServer(serverId: string): Promise<void> {
  try {
    const duplicated = await runLocal<ServerProfile>("duplicate_server", { serverId });
    await refreshSnapshot();
    editingServer = duplicated;
    modal = "server";
    render();
  } catch (error) { setError(error); }
}

async function deleteServer(serverId: string): Promise<void> {
  const server = snapshot.servers.find((item) => item.id === serverId);
  if (!server) return;
  const dependents = snapshot.servers.filter((item) => item.jumpHostId === server.id);
  const routeWarning = dependents.length
    ? ` ${dependents.length} profile${dependents.length === 1 ? "" : "s"} (${dependents.map((item) => item.name).join(", ")}) will switch to direct connections.`
    : "";
  const proceed = await confirm(`Remove “${server.name}” and its encrypted saved credentials?${routeWarning}`, { title: "Remove connection", kind: "warning" });
  if (!proceed) return;
  try {
    // Подключения этих серверов идут через удаляемый.
    for (const profile of snapshot.servers.filter((profile) => profileRouteContains(profile, server.id))) forgetConnection(profile.id);
    await runLocal("delete_server", { serverId: server.id });
    await refreshSnapshot();
    editingServer = null;
    closeOwnModal("server");
    render();
  } catch (error) { setError(error); }
}

/**
 * Забывает подключение сервера, которое закрыл бэкенд, и сообщает об этом
 * каркасу: без просьбы пользователя к серверу больше не подключаются.
 */
function forgetConnection(serverId: string): void {
  closeSession(serverId);
  reportConnectionClosed(serverId);
}

/** То же для всех серверов: сменили мастер-пароль или стёрли сохранённые пароли. */
function forgetAllConnections(): void {
  closeAllSessions();
  for (const server of snapshot.servers) reportConnectionClosed(server.id);
}

/** Закрывает подключение сервера. Вызывает каркас: и для «Отключиться», и при закрытии вкладки. */
async function disconnectServer(serverId: string): Promise<void> {
  await disconnectSession(serverId).catch((error: unknown) => { setError(error); });
}

/** Перечитывает список серверов. */
async function refreshSnapshot(): Promise<void> {
  const [servers, sources] = await Promise.all([
    runLocal<ServerProfile[]>("list_servers"),
    runLocal<SshSources>("read_ssh_sources"),
  ]);
  snapshot = { servers, sshKeys: sources.keys, sshConfigEntries: sources.entries };
}

function closeModal(): void {
  if (finishAppDialogWaiter) {
    finishAppDialog("dismiss");
    return;
  }
  if (modal === "master-password" && masterPasswordWaiter) {
    finishMasterPasswordPrompt(null);
    return;
  }
  if (modal === "host-key" && hostKeyWaiter) {
    finishHostKeyPrompt(false);
    return;
  }
  modal = null;
  credentialSettingsError = "";
  credentialSettingsNotice = "";
  render();
}

function handleKeydown(event: KeyboardEvent): void {
  const customPicker = (event.target as HTMLElement).closest<HTMLElement>(".custom-select");
  if (customPicker) {
    const trigger = customPicker.querySelector<HTMLButtonElement>(".custom-select-trigger");
    const options = [...customPicker.querySelectorAll<HTMLButtonElement>(".custom-select-option:not(:disabled)")];
    const currentIndex = options.indexOf(event.target as HTMLButtonElement);
    if ((event.key === "ArrowDown" || event.key === "ArrowUp") && event.target === trigger) {
      event.preventDefault();
      trigger?.click();
      return;
    }
    if (currentIndex >= 0 && (event.key === "ArrowDown" || event.key === "ArrowUp" || event.key === "Home" || event.key === "End")) {
      event.preventDefault();
      const nextIndex = event.key === "Home" ? 0 : event.key === "End" ? options.length - 1 : (currentIndex + (event.key === "ArrowDown" ? 1 : -1) + options.length) % options.length;
      options[nextIndex]?.focus();
      return;
    }
    if (event.key === "Escape") {
      event.preventDefault();
      closeCustomSelects(root);
      trigger?.focus();
      return;
    }
  }
}

root.addEventListener("click", (event) => { void handleClick(event); });
/** Имя формы, в которой произошло событие. */
const formNameOf = (target: EventTarget | null): string | undefined => (target instanceof Element ? target.closest<HTMLFormElement>("form[data-form]")?.dataset.form : undefined);
/** Отмечает форму как изменённую пользователем. */
const markFormChanged = (event: Event): void => { const name = formNameOf(event.target); if (name) changedForms.add(name); };
root.addEventListener("input", markFormChanged, { capture: true });
root.addEventListener("change", markFormChanged, { capture: true });
// Отправленная форма больше не черновик: что с ней будет дальше, решает её обработчик.
root.addEventListener("submit", (event) => { const name = formNameOf(event.target); if (name) changedForms.delete(name); }, { capture: true });
root.addEventListener("change", handleChange);
root.addEventListener("submit", (event) => { void handleSubmit(event); });
root.addEventListener("keydown", handleKeydown);
root.addEventListener("click", (event) => {
  const backdrop = (event.target as HTMLElement).closest<HTMLElement>("[data-backdrop], [data-app-dialog]");
  if (backdrop && event.target === backdrop) closeModal();
});

window.addEventListener("keydown", (event) => {
  // Окно каркаса (например, вопрос об отмене операции) лежит поверх окна старого
  // экрана и закрывается своим Escape; окно под ним при этом остаётся.
  if (event.key === "Escape" && (modal || appDialogPrompt) && !document.querySelector("dialog[open]")) closeModal();
}, { capture: true });

/** Читает список серверов. После ошибки каркас вызывает её снова. */
async function loadServers(): Promise<void> {
  errorMessage = "";
  try {
    await refreshSnapshot();
    credentialStatus = await invoke<CredentialStatus>("get_credential_status");
    loading = false;
  } catch (error) {
    errorMessage = errorText(error);
  }
  render();
}

/** Функции, которые каркас вызывает через мост. */
connectLegacy({
  disconnect: disconnectServer,
  addServer: () => { editingServer = null; modal = "server"; errorMessage = ""; render(); },
  editServer: (serverId) => {
    editingServer = snapshot.servers.find((server) => server.id === serverId) ?? null;
    if (!editingServer) return;
    errorMessage = "";
    modal = "server";
    render();
  },
  duplicateServer,
  deleteServer,
  openVault: () => { credentialSettingsError = ""; credentialSettingsNotice = ""; modal = "security"; render(); },
  dismissError: () => { errorMessage = ""; render(); },
  reload: loadServers,
});

/** Помещает окна старого кода в узел каркаса и начинает работу. */
export function mount(host: HTMLElement): void {
  host.append(root);
  void loadServers();
}
