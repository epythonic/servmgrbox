"""Печатает строки, оставшиеся от исходного кода: по файлам, а для названного файла — сами строки.

Запуск из корня проекта: `python3 -I openspec/changes/rewrite-inherited-code/remaining.py [файл ...]`.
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


ROOT = git("rev-parse", ORIGIN).strip()
wanted = sys.argv[1:]
files = wanted or [name for name in git("ls-files").split("\n") if name and not SKIPPED.search(name)]
with ThreadPoolExecutor(6) as pool:
    results = sorted((item for item in pool.map(remaining, files) if item[1]), key=lambda item: -len(item[1]))
print(f"{sum(len(lines) for _, lines in results)} lines in {len(results)} files")
for name, rest in results:
    print(len(rest), name, " ".join(f"{item}:{count}" for item, count in by_item(name, rest).most_common(5)) if name.endswith(".rs") else "")
    if wanted:
        print(*(f"  {number}: {line}" for number, line in rest), sep="\n")
