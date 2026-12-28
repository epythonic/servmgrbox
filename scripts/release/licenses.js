/**
 * Собирает лицензии всего, что попадает в готовое приложение: крейтов Rust,
 * библиотек на C внутри них, пакетов npm и шрифтов. Результат лежит в
 * репозитории, а установщик кладёт его рядом с приложением.
 *
 * Запуск из корня проекта: `node scripts/release/licenses.js` записывает файл, с
 * `--check` только сравнивает и завершается ошибкой, если он устарел.
 */
import { execFileSync } from "node:child_process";
import { existsSync, readdirSync, readFileSync, writeFileSync } from "node:fs";
import { dirname, join } from "node:path";
import process from "node:process";

const target = "src-tauri/resources/THIRD_PARTY_LICENSES.txt";
/** Файлы с текстом лицензии и списком авторов. */
const licenseFile = /^(licen[cs]e|copying|notice|copyright|unlicense|ofl)([-_.].*)?$/iu;
/** Системы, для которых собираются установщики. */
const platforms = ["aarch64-apple-darwin", "x86_64-apple-darwin", "x86_64-pc-windows-msvc", "x86_64-unknown-linux-gnu"];
/** Библиотеки на C, которые крейты собирают из своих исходников. */
const bundled = {
  "libssh2-sys": ["libssh2 (inside libssh2-sys)", "libssh2/COPYING"],
  "openssl-src": ["OpenSSL (inside openssl-src)", "openssl/LICENSE.txt"],
  "libz-sys": ["zlib (inside libz-sys)", "src/zlib/LICENSE"],
};

/** Тексты лицензий из папки пакета. Где пакет даёт выбор и среди лицензий есть MIT, берётся она одна. */
function textsIn(folder, license) {
  const names = readdirSync(folder, { withFileTypes: true }).filter((entry) => entry.isFile() && licenseFile.test(entry.name)).map(({ name }) => name);
  const mit = /\bMIT\b/u.test(license) && /\bOR\b|\//u.test(license) && !/\bAND\b/u.test(license) ? names.filter((name) => /mit/iu.test(name)) : [];
  return (mit.length ? mit : names).map((name) => readFileSync(join(folder, name), "utf8"));
}

/** Крейты, код которых входит в приложение: без зависимостей сборки и тестов. */
function crates() {
  const metadata = JSON.parse(execFileSync("cargo", ["metadata", "--format-version", "1", "--locked", "--manifest-path", "src-tauri/Cargo.toml", ...platforms.flatMap((platform) => ["--filter-platform", platform])], { encoding: "utf8", maxBuffer: 256 * 1024 * 1024 }));
  const nodes = new Map(metadata.resolve.nodes.map((node) => [node.id, node]));
  const packages = new Map(metadata.packages.map((item) => [item.id, item]));
  const found = new Set();
  const queue = [metadata.resolve.root];
  while (queue.length) {
    const id = queue.pop();
    if (found.has(id)) continue;
    found.add(id);
    for (const { pkg, dep_kinds: kinds } of nodes.get(id).deps) {
      // Исходники C приходят зависимостью сборки, но в приложение попадают.
      const isCode = kinds.some(({ kind }) => kind === null) || packages.get(pkg).name in bundled;
      if (isCode) queue.push(pkg);
    }
  }
  found.delete(metadata.resolve.root);
  return [...found].map((id) => packages.get(id)).flatMap(({ name, version, license, repository, manifest_path: manifest }) => {
    const folder = dirname(manifest);
    const own = { name: `${name} ${version}`, license: license ?? "see the text", source: repository ?? "", texts: textsIn(folder, license ?? "") };
    if (!(name in bundled)) return [own];
    const [title, path] = bundled[name];
    if (!existsSync(join(folder, path))) throw new Error(`${name}: ${path} is missing`);
    return [own, { name: title, license: "see the text", source: "", texts: [readFileSync(join(folder, path), "utf8")] }];
  });
}

/** Пакеты npm, которые входят в интерфейс, вместе с их зависимостями. */
function modules() {
  const lock = JSON.parse(readFileSync("package-lock.json", "utf8")).packages;
  return Object.entries(lock)
    .filter(([path, item]) => path && !item.dev && !item.optional && existsSync(path))
    .map(([path, item]) => ({ name: `${path.split("node_modules/").at(-1)} ${item.version}`, license: item.license ?? "see the text", source: "", texts: textsIn(path, item.license ?? "") }));
}

/**
 * Код, с которого начался проект. Часть его строк ещё в приложении, а его лицензия
 * требует сохранять строку об авторах. Запись убирают, когда этих строк не останется.
 */
function origin() {
  return [{ name: "serverbox 1.0.7", license: "MIT", source: "", texts: [readFileSync("scripts/release/origin/serverbox.txt", "utf8")] }];
}

/** Складывает пакеты с одинаковым текстом под один текст. */
function render(items) {
  const line = "=".repeat(78);
  const groups = new Map();
  for (const item of items) {
    const text = item.texts.map((part) => part.replace(/\r\n/gu, "\n").replace(/[ \t]+$/gmu, "").trim()).join("\n\n") || "The package has no licence file of its own; the licence is named above.";
    groups.set(text, [...(groups.get(text) ?? []), item]);
  }
  const parts = [...groups].map(([text, group]) => {
    const names = group.map(({ name, license, source }) => [name, license, source].filter(Boolean).join(" · ")).sort();
    return { first: names[0], body: `${line}\n${names.join("\n")}\n${line}\n\n${text}\n` };
  });
  const order = new Intl.Collator("en").compare;
  return `servmgrbox includes the software listed below. Each part keeps its own licence. Where a part offers a choice that includes MIT, it is used under MIT.\n\n${parts.sort((left, right) => order(left.first, right.first)).map(({ body }) => body).join("\n")}`;
}

const text = render([...origin(), ...crates(), ...modules()]);
if (process.argv.includes("--check")) {
  // Git в Windows мог поставить свои окончания строк.
  if (!existsSync(target) || readFileSync(target, "utf8").replace(/\r\n/gu, "\n") !== text) {
    console.error(`${target} is out of date: run node scripts/release/licenses.js`);
    process.exit(1);
  }
  console.log("licences are up to date");
} else {
  writeFileSync(target, text);
  console.log(`${target}: ${Math.round(text.length / 1024)} KB`);
}
