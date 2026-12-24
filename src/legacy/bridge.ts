/**
 * Мост между каркасом на Vue и старыми экранами. Весь обмен идёт только через
 * него: каркас читает `legacy` и вызывает функции отсюда, старый код сообщает
 * о себе через `publish` и `connectLegacy`.
 *
 * Мост временный: он удаляется вместе с последним старым экраном
 * (docs/AUDIT.md, раздел 6, шаг 5).
 */
import { shallowRef } from "vue";
import type { ServerProfile } from "../shared/api/models";
import type { SectionId, SectionTarget } from "../shared/sections";

export { isLegacySection } from "./sections";

/** Что старый код сообщает каркасу. Объект каждый раз новый. */
export interface LegacyState {
  /** Список серверов загружен. До этого каркас не знает, что показывать. */
  ready: boolean;
  /** Ошибка, для которой на экране нет места: ни один старый экран не открыт. */
  error: string;
  servers: readonly ServerProfile[];
  /** Открыто окно, которое ждёт ответа: навигация заблокирована. */
  dialogOpen: boolean;
  /** Показанный старый экран; `null`, когда область содержимого пуста. */
  location: { serverId: string; section: SectionId } | null;
}

/** Что каркас просит у старого кода. */
export interface LegacyCommands {
  /**
   * Показывает раздел, подключаясь при необходимости. `target` — что открыть
   * внутри него. `false` — открыт вопрос, экран не сменился.
   */
  show: (serverId: string, section: SectionId, target?: SectionTarget) => boolean;
  /** Убирает старый экран: показан экран каркаса. `false` — открыт вопрос. */
  hide: () => boolean;
  /** Закрывает терминалы и подключение сервера. */
  disconnect: (serverId: string) => Promise<void>;
  addServer: () => void;
  editServer: (serverId: string) => void;
  duplicateServer: (serverId: string) => Promise<void>;
  /** Спрашивает подтверждение и удаляет сервер. */
  deleteServer: (serverId: string) => Promise<void>;
  /** Окно сохранённых паролей. */
  openVault: () => void;
  dismissError: () => void;
  /** Перечитывает список серверов после ошибки. */
  reload: () => Promise<void>;
}

/** Сервер, сохранённый в форме старого кода. */
export interface SavedServer {
  serverId: string;
  /** Новый сервер, а не изменённый. */
  created: boolean;
  /** Пользователь нажал «Сохранить и проверить». */
  connect: boolean;
}

/** Что каркас делает с сохранённым сервером. */
export type ServerSavedHandler = (server: SavedServer) => void;

/** Что каркас делает, когда подключение сервера закрыто не по его просьбе. */
export type ConnectionClosedHandler = (serverId: string) => void;

/** Что каркас делает, когда старый экран просит показать папку сервера. */
export type OpenFolderHandler = (serverId: string, path: string) => void;

/** Состояние старого кода; каркас только читает его. */
export const legacy = shallowRef<LegacyState>({
  ready: false,
  error: "",
  servers: [],
  dialogOpen: false,
  location: null,
});

let commands: LegacyCommands | null = null;
let serverSaved: ServerSavedHandler = () => undefined;
let connectionClosed: ConnectionClosedHandler = () => undefined;
let openFolder: OpenFolderHandler = () => undefined;

/** Старый код сообщает своё состояние. Вызывается из него после каждой перерисовки. */
export function publish(state: LegacyState): void {
  legacy.value = state;
}

/** Старый код отдаёт каркасу свои функции. Вызывается из него при загрузке. */
export function connectLegacy(implementation: LegacyCommands): void {
  commands = implementation;
}

/** Старый код сообщает, что сервер сохранён в форме. */
export function reportServerSaved(server: SavedServer): void {
  serverSaved(server);
}

/** Каркас узнаёт о серверах, сохранённых в форме. */
export function onServerSaved(handler: ServerSavedHandler): void {
  serverSaved = handler;
}

/**
 * Старый код сообщает, что закрыл подключение сервера: сервер изменили или
 * удалили, сменили мастер-пароль. Это событие, а не часть `LegacyState`:
 * состояние каркас читает с задержкой, и к тому времени пользователь мог уже
 * попросить новое подключение («Сохранить и проверить»).
 */
export function reportConnectionClosed(serverId: string): void {
  connectionClosed(serverId);
}

/** Каркас узнаёт о подключениях, закрытых старым кодом. */
export function onConnectionClosed(handler: ConnectionClosedHandler): void {
  connectionClosed = handler;
}

/**
 * Старый экран просит показать папку сервера в разделе «Файлы», который
 * рисует каркас: так «Место на диске» открывает найденную папку.
 */
export function reportOpenFolder(serverId: string, path: string): void {
  openFolder(serverId, path);
}

/** Каркас узнаёт о просьбах показать папку. */
export function onOpenFolder(handler: OpenFolderHandler): void {
  openFolder = handler;
}

/**
 * Загружает старый код и помещает его в узел каркаса. Vue внутрь этого узла не
 * заглядывает. Вызывается один раз и только если данные приложения открылись:
 * старый код сразу обращается к бэкенду.
 */
export async function mountLegacy(host: HTMLElement): Promise<void> {
  const { mount } = await import("./main");
  mount(host);
}

/** Функции старого кода. До загрузки их нет, и обращение к ним — ошибка в каркасе. */
export function useLegacy(): LegacyCommands {
  if (!commands) throw new Error("The old interface is not mounted yet");
  return commands;
}
