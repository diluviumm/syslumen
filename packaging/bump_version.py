#!/usr/bin/env python3
"""Bump the version everywhere it is written.

Cargo.toml, the man page header and a new CHANGELOG section. Cargo.lock updates
itself on the next build. Dry-run by default:

    packaging/bump_version.py 0.6.0
    packaging/bump_version.py 0.6.0 --write
"""

import datetime
import re
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent


def main() -> int:
    args = sys.argv[1:]
    if not args:
        print(__doc__.strip())
        return 2
    version = args[0]
    if not re.fullmatch(r"\d+\.\d+\.\d+", version):
        print(f"not a version: {version}", file=sys.stderr)
        return 2
    write = "--write" in args[1:]
    today = datetime.date.today().isoformat()

    cargo_path = ROOT / "Cargo.toml"
    cargo = cargo_path.read_text()
    match = re.search(r'^version = "([^"]+)"', cargo, re.MULTILINE)
    if not match:
        print("no version in Cargo.toml", file=sys.stderr)
        return 1
    old = match.group(1)
    if old == version:
        print(f"already {version}")
        return 0

    man_path = ROOT / "docs" / "syslumen.1"
    man = man_path.read_text()
    changelog_path = ROOT / "CHANGELOG.md"
    changelog = changelog_path.read_text()

    new_cargo = re.sub(r'^version = "[^"]+"', f'version = "{version}"', cargo, count=1, flags=re.MULTILINE)
    new_man = re.sub(r'^\.TH SYSLUMEN 1 "[^"]+" "syslumen [^"]+"',
                     f'.TH SYSLUMEN 1 "{today}" "syslumen {version}"',
                     man, count=1, flags=re.MULTILINE)
    section = f"## [{version}] - {today}\n\n"
    if f"## [{version}]" not in changelog:
        # Insert the released section just before the Unreleased one ends:
        # after it, right before the next version heading.
        unreleased = changelog.index("## [Unreleased]")
        following = re.search(r"^## \[", changelog[unreleased + 1:], re.MULTILINE)
        at = unreleased + 1 + following.start() if following else len(changelog)
        new_changelog = changelog[:at] + section + changelog[at:]
    else:
        new_changelog = changelog

    print(f"Cargo.toml:      {old} -> {version}")
    print(f"docs/syslumen.1: syslumen {old} -> syslumen {version}, date {today}")
    print(f"CHANGELOG.md:    adds ## [{version}] - {today}")
    if not write:
        print("(dry run; pass --write to apply, then rebuild to refresh Cargo.lock)")
        return 0
    cargo_path.write_text(new_cargo)
    man_path.write_text(new_man)
    changelog_path.write_text(new_changelog)
    print("written")
    return 0


if __name__ == "__main__":
    sys.exit(main())
