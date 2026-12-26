/**
 * Проверяет, что номер версии один во всех файлах, где он записан. Входит в
 * `npm run check` и выполняется перед каждой сборкой установщика: разные номера
 * в приложении и в установщике заметили бы уже пользователи.
 *
 * Запуск: `node scripts/release/check-version.js [папка проекта]`.
 */
import { readFileSync } from "node:fs";
import { join } from "node:path";
import process from "node:process";

const root = process.argv[2] ?? ".";

/** Читает файл проекта. Git в Windows мог поставить свои окончания строк. */
const read = (path) => readFileSync(join(root, path), "utf8").replace(/\r\n/gu, "\n");
/** Первое совпадение с выражением или пустая строка. */
const find = (text, pattern) => pattern.exec(text)?.[1] ?? "";

const lock = JSON.parse(read("package-lock.json"));
const versions = {
  "package.json": JSON.parse(read("package.json")).version,
  "package-lock.json": lock.version === lock.packages[""].version ? lock.version : `${lock.version} / ${lock.packages[""].version}`,
  "src-tauri/Cargo.toml": find(read("src-tauri/Cargo.toml"), /^\[package\][^[]*?^version = "([^"]+)"/mu),
  "src-tauri/Cargo.lock": find(read("src-tauri/Cargo.lock"), /^name = "servmgrbox"\nversion = "([^"]+)"/mu),
  "src-tauri/tauri.conf.json": JSON.parse(read("src-tauri/tauri.conf.json")).version,
  "CHANGELOG.md": find(read("CHANGELOG.md"), /^## (\d+\.\d+\.\d+)/mu),
};

const expected = versions["package.json"];
const wrong = Object.entries(versions).filter(([, version]) => version !== expected);
for (const [path, version] of wrong) console.error(`${path}: version "${version}" differs from "${expected}" in package.json`);
if (wrong.length) process.exit(1);
console.log(`version ${expected} is the same everywhere`);
