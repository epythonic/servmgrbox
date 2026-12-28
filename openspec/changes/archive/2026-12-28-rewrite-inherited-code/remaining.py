"""Печатает строки, оставшиеся от исходного кода: по файлам, а для названного файла — сами строки.

Запуск из корня проекта: `python3 -I openspec/changes/archive/2026-12-28-rewrite-inherited-code/remaining.py [файл ...]`.
С `--why` строки разложены по причинам из `leftovers.md`; строка без причины печатается целиком.
Строка считается оставшейся, если `git blame` ведёт её к первому коммиту. Пустые
строки и одиночные скобки не считаются. Незакоммиченное видно как своё.
"""
import re
import subprocess
import sys
from collections import Counter
from concurrent.futures import ThreadPoolExecutor

ORIGIN = "452dcb9"
SKIPPED = re.compile(r"\.(png|ico|icns|svg|lock|woff2?|ttf)$|package-lock|THIRD_PARTY|^openspec|^docs")
ITEM = re.compile(r"\s*(?:pub(?:\([a-z]+\))? )?(?:async )?(fn|struct|enum|impl|const|static|trait|mod)\b\s*(?:<[^>]*>\s*)?(\w+)")

# Причина, по которой строка осталась: первое подходящее правило. Имена — разделы `leftovers.md`.
REASONS = [(name, re.compile(rule)) for name, rule in (
    ("attributes", r"#!?\[|(tag|rename_all|rename_all_fields) = \""),
    ("sql", r"server_id TEXT|\"INSERT INTO |.*DELETE FROM |\(id, name, host|ON CONFLICT|\w+ = excluded\."),
    ("names", r"(pub(\([\w ]+\))? )?(use|mod) |import |(pub(\([\w ]+\))? )?(struct|enum|impl|type)\b|export (interface|function) |[A-Z]\w+,( \w+,)?$"),
    ("fields", r"(pub(\([\w ]+\))? )?\w+\??: [^=]*[,;]$"),
    ("signatures", r"(pub(\([\w ]+\))? )?(async )?(const|static|fn) |\) -> .*\{$|&(mut )?self,$|setup_cmd\(\)"),
    ("texts", r"\.(map_err|ok_or_else)\(\|.*(format!\(|to_string)|\"[a-z ]+\",$"),
    ("small", r"[^A-Za-z]*$|\.?&?\w+(\(\)|\.\w+\(\))?[?;,]*$|&\w+(\.\w+)?,?$|(Ok|Some)\(\w*(\(\))?\)|\} else \{|\w+(::\w+)*\(\w* ?\{$|loop \{|else$|done$|esac$|return false;"),
    ("calls", r".*(Zeroizing::new\(|self\.session|self\.cancellation|\.(channel_direct_tcpip|request_pty|exec|execute|open_channel|handle_extended_data|get_server|fill_bytes|set_nonblocking|cancellation_token|sftp|write_all|plugin|run|manage)\(|thread::spawn|tauri::Builder|tauri_build::build|get_webview_window|defineConfig)"),
    ("shell", r"#!/usr/bin/env bash|#   .*ssh|set -euo pipefail|cat <<EOF"),
    # Короткие выражения, каждое названо в `leftovers.md`; новое сюда само не попадёт.
    ("expressions", r"if !state\.path\.exists|let key = derive_key|if password\.chars|let plaintext =|\.map\(\|tag\||\.filter\(\|tag\||if let Some\(parent\)|\(\"(docker|podman)\", |\.all\(\|ch\||\.or_else\(\|\| window|\.filter_map\(\|line\| \{|let fields = line\.split|format!\(\"SHA256:|for server_id in|if \(left\.favorite"),
)]


def git(*arguments: str) -> str:
    """Вывод команды git."""
    return subprocess.run(["git", *arguments], capture_output=True, check=False).stdout.decode("utf-8", "replace")


def remaining(path: str) -> tuple[str, list[tuple[int, str]]]:
    """Номера и текст оставшихся строк файла."""
    found, commit, number = [], "", 0
    for line in git("blame", "-w", "-M", "-C", "--line-porcelain", "--", path).split("\n"):
        if line.startswith("\t"):
            number += 1
            if commit == ROOT and len(line.strip()) > 3:
                found.append((number, line[1:]))
        elif re.match(r"[0-9a-f]{40} ", line):
            commit = line[:40]
    return path, found


def by_item(path: str, lines: list[tuple[int, str]]) -> Counter:
    """Сколько строк осталось в каждой функции и каждом типе файла."""
    own, current, count = {number for number, _ in lines}, "top", Counter()
    with open(path, encoding="utf-8") as source:
        for number, line in enumerate(source, 1):
            found = ITEM.match(line)
            if found and len(line) - len(line.lstrip()) <= 4:
                current = f"{found[1]} {found[2]}"
            count[current] += number in own
    return count


def reason(path: str, line: str) -> str:
    """Почему строка осталась; пустой ответ — объяснения нет, её надо переписать."""
    if path == "LICENSE":
        return "license"
    if not re.search(r"\.(rs|ts|vue|js|sh)$", path):
        return "settings"
    return next((name for name, rule in REASONS if rule.match(line.strip())), "")


ROOT = git("rev-parse", ORIGIN).strip()
why = "--why" in sys.argv
wanted = [name for name in sys.argv[1:] if name != "--why"]
files = wanted or [name for name in git("ls-files").split("\n") if name and not SKIPPED.search(name)]
with ThreadPoolExecutor(6) as pool:
    results = sorted((item for item in pool.map(remaining, files) if item[1]), key=lambda item: -len(item[1]))
print(f"{sum(len(lines) for _, lines in results)} lines in {len(results)} files")
if why:
    grouped = [(reason(name, line), name, number, line.strip()) for name, rest in results for number, line in rest]
    print(*(f"{count} {name or 'NO REASON'}" for name, count in Counter(entry[0] for entry in grouped).most_common()), sep="\n")
    print(*(f"  {name}:{number}: {line}" for why_left, name, number, line in grouped if not why_left), sep="\n")
    sys.exit()
for name, rest in results:
    print(len(rest), name, " ".join(f"{item}:{count}" for item, count in by_item(name, rest).most_common(5)) if name.endswith(".rs") else "")
    if wanted:
        print(*(f"  {number}: {line}" for number, line in rest), sep="\n")
