/** Все статьи справки на английском. Без статьи о каком-нибудь разделе проверка типов не пройдёт. */
import type { Articles } from "../../article";
import { start } from "./start";
import { connection } from "./connection";
import { vault } from "./vault";
import { root } from "./root";
import { inventory } from "./inventory";
import { problems } from "./problems";
import { operations } from "./operations";
import { shortcuts } from "./shortcuts";
import { appData } from "./app-data";
import { overview } from "./overview";
import { terminal } from "./terminal";
import { processes } from "./processes";
import { services } from "./services";
import { cron } from "./cron";
import { packages } from "./packages";
import { maintenance } from "./maintenance";
import { files } from "./files";
import { disk } from "./disk";
import { containers } from "./containers";
import { images } from "./images";
import { volumes } from "./volumes";
import { containerNetworks } from "./container-networks";
import { compose } from "./compose";
import { sockets } from "./sockets";
import { firewall } from "./firewall";
import { tunnels } from "./tunnels";
import { users } from "./users";
import { sshKeys } from "./ssh-keys";
import { security } from "./security";
import { logs } from "./logs";
import { commands } from "./commands";

export const articles: Articles = {
  start,
  connection,
  vault,
  root,
  inventory,
  problems,
  operations,
  shortcuts,
  "app-data": appData,
  overview,
  terminal,
  processes,
  services,
  cron,
  packages,
  maintenance,
  files,
  disk,
  containers,
  images,
  volumes,
  "container-networks": containerNetworks,
  compose,
  sockets,
  firewall,
  tunnels,
  users,
  "ssh-keys": sshKeys,
  security,
  logs,
  commands,
};
