#!/usr/bin/env python3
"""Fails when a workflow uses an action that is not pinned to a full commit SHA.

    scripts/pinned-actions.py              what the `ci` workflow runs
    scripts/pinned-actions.py --self-test  checks the checker on lines that must and must not
                                           trip it

Write `uses: owner/action@<40-hex commit> # v1.2.3`: Dependabot updates the commit and the
version in the comment together. An action of this repository (`./...`) needs no pin, and a
`docker://` image is pinned by its digest.
"""

import re
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
USES = re.compile(r"""(?<![\w-])["']?uses["']?\s*:(?:\s+|$)["']?([^\s"',}]*)""")
PINNED = re.compile(r"\./\S+|docker://\S+@sha256:[0-9a-f]{64}|[\w.-]+/[\w./-]+@[0-9a-f]{40}")


def unpinned(text: str) -> list[tuple[int, str]]:
    """The line and value of each `uses` that is not pinned. A value on a line of its own
    counts as not pinned."""
    return [(number, value)
            for number, line in enumerate(text.splitlines(), 1) if not line.lstrip().startswith("#")
            for value in USES.findall(line) if not PINNED.fullmatch(value)]


def self_test() -> list[str]:
    sha, digest = "0123456789abcdef0123456789abcdef01234567", "ab" * 32
    caught = [
        "- uses: actions/checkout@v7",
        "  uses: actions/checkout@main",
        "- uses: actions/checkout",
        "- uses: actions/checkout@0123456",
        f"- uses: actions/checkout@{sha}0",
        f"- uses: actions/checkout@v7 # {sha}",
        '- uses: "actions/checkout@v7"',
        "- 'uses': actions/checkout@v7",
        "- { name: x, uses: actions/checkout@v7 }",
        "- uses: owner/repo/.github/workflows/x.yml@main",
        "- uses: docker://alpine:3",
        "- uses: >-",
        "- uses:",
    ]
    clean = [
        f"- uses: actions/checkout@{sha} # v7.0.1",
        f'- uses: "actions/checkout@{sha}"',
        f"- {{ uses: actions/checkout@{sha} }}",
        f"  uses: owner/repo/sub/dir@{sha}",
        "  uses: ./.github/workflows/snap.yml",
        f"- uses: docker://alpine@sha256:{digest}",
        "# uses: actions/checkout@v7",
        "  reuses: x",
    ]
    return [f"not caught: {line}" for line in caught if not unpinned(line)] + [
        f"wrongly caught: {line}" for line in clean if unpinned(line)]


def main() -> int:
    if sys.argv[1:] == ["--self-test"]:
        errors = self_test()
        for error in errors:
            print(error, file=sys.stderr)
        if not errors:
            print("pinned-actions.py self-test passed.")
        return 1 if errors else 0
    files = sorted(p for p in (ROOT / ".github").rglob("*") if p.suffix in (".yml", ".yaml"))
    bad = [f"{path.relative_to(ROOT)}:{line}: `uses: {value}` is not pinned to a commit"
           for path in files for line, value in unpinned(path.read_text(encoding="utf-8"))]
    for error in bad:
        print(error, file=sys.stderr)
    if bad:
        print("\nPin each action to a full commit SHA, with its version in a comment after it "
              "(scripts/pinned-actions.py).", file=sys.stderr)
        return 1
    print(f"pinned-actions: every action in {len(files)} files is pinned.")
    return 0


if __name__ == "__main__":
    sys.exit(main())
