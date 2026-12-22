#!/usr/bin/env python3
"""Generate a third-party inventory from Cargo's resolved Windows dependency graph.

This is an engineering inventory, not a legal opinion. It reads the local
`cargo metadata` result (no network access is needed after the lockfile has
been fetched) and lists every non-workspace crate reachable by the package
dependencies for x86_64-pc-windows-msvc.
"""

from __future__ import annotations

import argparse
import collections
import json
import subprocess
from pathlib import Path


def main() -> int:
    parser = argparse.ArgumentParser()
    parser.add_argument(
        "--output", default="docs/licenses/THIRD_PARTY_NOTICES.md"
    )
    parser.add_argument("--target", default="x86_64-pc-windows-msvc")
    args = parser.parse_args()
    raw = subprocess.check_output(
        [
            "cargo",
            "metadata",
            "--locked",
            "--format-version",
            "1",
            "--filter-platform",
            args.target,
        ],
        text=True,
        encoding="utf-8",
    )
    metadata = json.loads(raw)
    by_id = {package["id"]: package for package in metadata["packages"]}
    nodes = {node["id"]: node for node in metadata["resolve"]["nodes"]}
    stack = list(metadata["workspace_members"])
    reachable: set[str] = set()
    while stack:
        package_id = stack.pop()
        if package_id in reachable:
            continue
        reachable.add(package_id)
        for dep in nodes[package_id].get("deps", []):
            stack.append(dep["pkg"])

    external = [
        by_id[package_id]
        for package_id in reachable
        if by_id[package_id].get("source") is not None
    ]
    external.sort(key=lambda p: (p["name"].lower(), p["version"]))
    counts = collections.Counter(p.get("license") or "UNKNOWN" for p in external)

    lines = [
        "# Сторонние компоненты сборки ASCIIfy",
        "",
        "Платформа: " + args.target + ".",
        "",
        "Инвентарь построен по `cargo metadata --locked --format-version 1 "
        "--filter-platform` и графу `resolve.nodes`. В нём перечислены "
        "внешние пакеты, достижимые из workspace-членов.",
        "",
        "## Лицензии",
        "",
        "- Исходный код ASCIIfy помечен `UNLICENSED`. Публичную лицензию "
        "самого проекта выбирает его владелец.",
        "- Тексты лицензий и уведомления для Windows-сборки 0.4.2 собраны "
        "в [THIRD_PARTY_LICENSES.txt](THIRD_PARTY_LICENSES.txt).",
        "- JetBrains Mono и Noto Sans Symbols 2 поставляются со своими "
        "текстами SIL Open Font License 1.1 в `assets/fonts`.",
        "",
        f"## Сводка по SPDX-выражениям ({len(external)} пакетов)",
        "",
        "| Пакетов | SPDX-выражение |",
        "|---:|---|",
    ]
    for expression, count in sorted(counts.items(), key=lambda item: (-item[1], item[0])):
        lines.append(f"| {count} | `{expression}` |")
    lines += [
        "",
        "## Пакеты",
        "",
        "| Пакет | Версия | Лицензия (SPDX) | Исходники |",
        "|---|---:|---|---|",
    ]
    for package in external:
        repository = package.get("repository") or ""
        repo = f"[ссылка]({repository})" if repository else ""
        lines.append(
            f"| `{package['name']}` | {package['version']} | "
            f"`{package.get('license') or 'UNKNOWN'}` | {repo} |"
        )
    lines += [
        "",
        "## Источники текстов",
        "",
        "Тексты взяты из пакетов Cargo и соответствующих ревизий исходного "
        "кода зависимостей. При обновлении Cargo.lock обновите комплект "
        "текстов для новой сборки.",
        "",
    ]
    output = Path(args.output)
    output.parent.mkdir(parents=True, exist_ok=True)
    output.write_text("\n".join(lines), encoding="utf-8")
    print(f"wrote {output} ({len(external)} external packages)")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
