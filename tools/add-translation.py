#!/usr/bin/env python3
"""Add a translation key to every language file of a lang/ folder.

    tools/add-translation.py <crate>/lang <key> "<English>"             a text
    tools/add-translation.py <crate>/lang <key> "<one>" "<other>"       a plural

en.json gets the English value and template.json the key. Every other language gets the
English value where it lacks the key or still has the previous English one, so translations are
never overwritten.
"""
import json
import re
import sys
from pathlib import Path

KEY = re.compile(r"[a-z0-9_-]+(\.[a-z0-9_-]+)+")


def fail(message):
    sys.exit(f"add-translation: {message}")


def read(path):
    if not path.exists():
        return {}
    try:
        data = json.loads(path.read_text(encoding="utf-8"))
    except (OSError, ValueError) as e:
        fail(f"{path}: {e}")
    if not isinstance(data, dict):
        fail(f"{path}: not a JSON object")
    return data


def add(folder, key, english):
    """The new content of every language file that changes: {path: data}."""
    paths = sorted({*folder.glob("*.json"), folder / "en.json", folder / "template.json"})
    files = {p: read(p) for p in paths}
    before = files[folder / "en.json"].get(key)
    changed = {}
    for path, data in files.items():
        if path.stem == "template":
            value = [key, key] if isinstance(english, list) else key
        elif path.stem == "en" or key not in data or data[key] == before:
            value = english
        else:
            continue
        if data.get(key) != value:
            changed[path] = {**data, key: value}
    return changed


def main(args):
    if len(args) not in (3, 4):
        fail(__doc__.strip())
    folder, key, values = Path(args[0]), args[1], args[2:]
    if folder.name != "lang" or not folder.is_dir():
        fail(f"{folder} is not a lang folder")
    if not KEY.fullmatch(key):
        fail(f"{key!r} is not a key (<area>.<name>, lower case)")
    changed = add(folder, key, values[0] if len(values) == 1 else values)
    for path, data in changed.items():
        text = json.dumps(data, indent=2, sort_keys=True, ensure_ascii=False)
        path.write_text(text + "\n", encoding="utf-8")
    print(f"{key}: " + (", ".join(p.name for p in changed) or "nothing to change"))


if __name__ == "__main__":
    main(sys.argv[1:])
