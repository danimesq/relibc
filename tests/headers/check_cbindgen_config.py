#!/usr/bin/env python3
"""Reject cbindgen configs that silently suppress their declared system includes."""

from __future__ import annotations

import pathlib
import sys
import tomllib


def main() -> int:
    root = pathlib.Path(sys.argv[1] if len(sys.argv) > 1 else "src/header")
    failures: list[str] = []

    for config_path in sorted(root.rglob("cbindgen.toml")):
        try:
            config = tomllib.loads(config_path.read_text(encoding="utf-8"))
        except (OSError, tomllib.TOMLDecodeError) as error:
            failures.append(f"{config_path}: cannot parse TOML: {error}")
            continue

        if config.get("no_includes", False):
            disabled = [
                key
                for key in ("sys_includes", "includes")
                if config.get(key)
            ]
            if disabled:
                failures.append(
                    f"{config_path}: no_includes=true suppresses non-empty "
                    f"{', '.join(disabled)}; move required includes to after_includes"
                )

    if failures:
        for failure in failures:
            print(f"ERROR: {failure}", file=sys.stderr)
        return 1

    print("RELIBC_CBINDGEN_INCLUDE_CONFIGURATION_PASS")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
