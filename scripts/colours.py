#!/usr/bin/env python3
"""Fails when a screen hard-codes a colour instead of taking it from the design tokens.

    scripts/colours.py              what the `ci` workflow runs: no file has more hard-coded
                                    colours than scripts/colours-baseline.txt allows it
    scripts/colours.py --self-test  checks the checker on snippets that must and must not trip it

Every screen takes its colours from its app's tokens (apple/HerderKit/DESIGN.md, "Colour
roles"), so that a theme can later restyle every screen from one place. Only the token files
below may hold literal colours. Files that already had some are listed in the baseline with
their count: the check fails when a file goes over its count or a new file appears, and says
so when a count drops, so the baseline only ever goes down.

Black and white are not counted: masks, shadows, scrims and QR codes need them in every theme.
Tests are not counted, nor Rust after `#[cfg(test)]`.
"""

import re
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
BASELINE = "scripts/colours-baseline.txt"

# The files that define colours, and why each may.
TOKEN_FILES = {
    "apple/HerderKit/Sources/HerderKit/Design/Theme.swift": "the Apple apps' colour roles",
    "apple/HerderKit/Sources/HerderKit/CodeHighlight.swift": "the code-syntax highlighting palette",
    "apple/HerderKit/Sources/HerderKit/TerminalPane.swift": "the terminal emulator's colours",
    "apple/Watch/Palette.swift": "the watch app's roles; the watch cannot link HerderKit",
    "apple/AgentActivity/Sources/AgentActivity/ActivityPalette.swift":
        "the Live Activity's roles; its extension does not link HerderKit",
    "linux/src/theme.rs": "the Linux app's tokens, as CSS colours",
    "crates/herder-tui/src/ui/theme.rs": "the TUI's roles and the terminal's ANSI palette",
    "crates/herder-tui/src/views/screenshots.rs": "writes each terminal colour as its ANSI escape",
}

HUES = "red|orange|yellow|green|mint|teal|cyan|blue|indigo|purple|pink|brown|gray|grey"
SYSTEM = "system(?:Red|Orange|Yellow|Green|Mint|Teal|Cyan|Blue|Indigo|Purple|Pink|Brown|Gray)"
HEX_INT = (re.compile(r"\b0x[0-9A-Fa-f]{6}\b"), "a 0xRRGGBB colour")
HEX_STRING = (re.compile(r"#[0-9A-Fa-f]{6}(?:[0-9A-Fa-f]{2})?\b"), "a #RRGGBB colour")
INITIALISER = "a colour initialiser"

RULES = {
    "swift": [
        (re.compile(r"\b(?:Color|UIColor|NSColor|CGColor)\s*\(\s*(?:red:|hex|light:|white:|hue:|\.sRGB|"
                    r"\.displayP3|srgbRed:|calibrated|device|genericGray)"), INITIALISER),
        HEX_INT,
        HEX_STRING,
        (re.compile(rf"\b(?:Color|UIColor|NSColor)\.(?:{HUES}|{SYSTEM})\b"), "a system colour"),
        (re.compile(rf"(?<![\w)\]])\.(?:{HUES}|{SYSTEM})\b"), "a system colour"),
    ],
    "linux": [
        (re.compile(r"\bRGBA::(?:new|parse|[A-Z_]+)\b"), "a gdk::RGBA"),
        (re.compile(r"\bset_source_rgba?\(\s*[\d.]"), "a cairo colour"),
        HEX_INT,
        HEX_STRING,
    ],
    "tui": [
        (re.compile(r"\bColor::(?:Rgb\(\s*\d|Indexed\(\s*\d|(?:Black|Red|Green|Yellow|Blue|Magenta|Cyan|"
                    r"Gray|DarkGray|LightRed|LightGreen|LightYellow|LightBlue|LightMagenta|LightCyan|White)\b)"),
         "a ratatui colour"),
        HEX_INT,
        HEX_STRING,
    ],
    "css": [
        # Only a hex that follows a property, not a `#name` selector.
        (re.compile(r"(?<=[\s(,:])#[0-9A-Fa-f]{3,8}\b(?![^;{]*\{)"), "a hex colour"),
        (re.compile(r"\b(?:rgba?|hsla?)\("), "an rgb()/hsl() colour"),
    ],
}

# Where each kind of file lives.
SOURCES = [
    ("apple", ".swift", "swift"),
    ("linux", ".rs", "linux"),
    ("linux", ".css", "css"),
    ("crates/herder-tui", ".rs", "tui"),
]


def strip_comment(line: str, kind: str) -> str:
    """The line without its `//` comment, unless the `//` is inside a string."""
    if kind == "css":
        return line
    quoted = False
    for i, char in enumerate(line):
        if char == '"' and (i == 0 or line[i - 1] != "\\"):
            quoted = not quoted
        elif not quoted and line.startswith("//", i):
            return line[:i]
    return line


def find(text: str, kind: str) -> list[tuple[int, str, str]]:
    """Each hard-coded colour in `text` as (line, rule, the line)."""
    if kind == "css":
        text = re.sub(r"/\*.*?\*/", lambda m: "\n" * m.group(0).count("\n"), text, flags=re.S)
    found = []
    for number, line in enumerate(text.splitlines(), 1):
        if kind in ("linux", "tui") and line.strip() == "#[cfg(test)]":
            break
        if kind == "css" and line.lstrip().startswith("@define-color"):
            continue
        code = strip_comment(line, kind)
        hits = [rule for pattern, rule in RULES[kind] for _ in pattern.finditer(code)]
        # `Color(light: 0x…, dark: 0x…)` is the two colours its literals name, not three.
        if any(rule in (HEX_INT[1], HEX_STRING[1]) for rule in hits):
            hits = [rule for rule in hits if rule != INITIALISER]
        found += [(number, rule, line.strip()) for rule in hits]
    return found


def is_test(path: Path) -> bool:
    parts = path.parts
    return (
        any(p == "tests" or p.endswith("Tests") for p in parts[:-1])
        or path.name in ("tests.rs", "view_tests.rs")
        or path.stem.endswith("_tests")
    )


def scan() -> dict[str, list[tuple[int, str, str]]]:
    """Each source file with hard-coded colours, outside the token files and tests."""
    found = {}
    for top, suffix, kind in SOURCES:
        for path in sorted((ROOT / top).rglob(f"*{suffix}")):
            rel = path.relative_to(ROOT)
            if any(p == "target" or p.startswith(".") for p in rel.parts) or is_test(rel):
                continue
            name = rel.as_posix()
            if name in TOKEN_FILES:
                continue
            hits = find(path.read_text(encoding="utf-8"), kind)
            if hits:
                found[name] = hits
    return found


def read_baseline(text: str) -> tuple[dict[str, int], list[str]]:
    counts, errors = {}, []
    for number, line in enumerate(text.splitlines(), 1):
        line = line.split("#", 1)[0].strip()
        if not line:
            continue
        path, _, count = line.rpartition(":")
        if not path or not count.isdigit():
            errors.append(f"{BASELINE}:{number}: write each line as `path:count`, not {line!r}.")
            continue
        counts[path] = int(count)
    return counts, errors


def compare(found: dict, baseline: dict[str, int]) -> tuple[list[str], list[str]]:
    """The errors (over the baseline) and hints (under it)."""
    errors, hints = [], []
    for path, hits in sorted(found.items()):
        allowed = baseline.get(path, 0)
        if len(hits) <= allowed:
            continue
        errors.append(f"{path} has {len(hits)} hard-coded colours, {allowed} allowed. Use a theme role instead:")
        errors.extend(f"  {path}:{line}: {rule}: {text}" for line, rule, text in hits)
    for path, allowed in sorted(baseline.items()):
        count = len(found.get(path, []))
        if count < allowed:
            hints.append(f"{path} is down to {count} hard-coded colours; lower its line in {BASELINE} "
                         f"to `{path}:{count}`" + (" (or remove it)." if count == 0 else "."))
    return errors, hints


def self_test() -> list[str]:
    caught = {
        "swift": [
            "let c = Color(red: 1, green: 0, blue: 0)",
            "static let x = Color(hex: 0xE69F00)",
            "Color(light: rgb, dark: rgb)",
            "Color(.sRGB, red: 1, green: 1, blue: 1)",
            "UIColor(red: 1, green: 0, blue: 0, alpha: 1)",
            "NSColor(srgbRed: 1, green: 0, blue: 0, alpha: 1)",
            "Color(white: 0.16)",
            "let brand: UInt32 = 0x4A154B",
            "Color(rgb: 0x4A154B)",
            'let edge = "#3A3A3A"',
            ".foregroundStyle(.red)",
            ".tint(Color.orange)",
            "?? .gray",
            "NSColor.systemRed",
        ],
        "linux": [
            "let c = gdk::RGBA::new(1.0, 0.0, 0.0, 1.0);",
            'let c = gdk::RGBA::parse("red").unwrap();',
            'label.set_markup("<span color=\\"#ff0000\\">x</span>");',
            "cr.set_source_rgb(0.2, 0.3, 0.4);",
            "40..60 => 0x7AA2F7,",
        ],
        "tui": [
            "Style::new().fg(Color::Magenta)",
            "Color::Rgb(255, 0, 0)",
            "ratatui::style::Color::LightRed",
            "Color::Indexed(42)",
        ],
        "css": [
            ".badge { color: #161618; }",
            ".x {\n  background-color: rgba(0, 0, 0, 0.5);\n}",
            ".x { border: 1px solid #fff; }",
        ],
    }
    clean = {
        "swift": [
            ".foregroundStyle(Theme.attention)",
            "Color(rgb: rgb)",
            "self.mint = mint",
            ".font(.body.weight(.black))",
            "Color.black.opacity(0.3)",
            ".background(.white, in: .rect(cornerRadius: 16))",
            "// The window (#F2F2F7) in light.",
            'let url = "https://example.com" // was 0x123456',
            "var hash: UInt64 = 0xcbf2_9ce4_8422_2325",
            'Text("#\\(number)")',
        ],
        "linux": [
            "label.add_css_class(\"error\");",
            "/// The colour #ff0000 names.",
            "let c = area.color();\ncr.set_source_rgba(f64::from(c.red()), 0.0, 0.0, 1.0);",
            '.placeholder_text("123, #123 or a link")',
            "#[cfg(test)]\nmod tests { const X: &str = \"#ffffff\"; }",
        ],
        "tui": [
            "if background == Color::Reset {",
            "Some(Color::Rgb(r, g, b)) => format!(\"{r}\"),",
            "Style::new().fg(ui.theme.accent)",
        ],
        "css": [
            ".badge { color: @herder_text; }",
            "@define-color herder_canvas #222226;",
            "/* A hex such as #ffffff in a comment. */",
            "#sidebar.add { color: @herder_text; }",
            ".x { box-shadow: 0 2px 8px alpha(black, 0.25); }",
        ],
    }
    errors = []
    for kind, snippets in caught.items():
        errors += [f"self-test: {kind} should catch {s!r}" for s in snippets if not find(s, kind)]
    for kind, snippets in clean.items():
        errors += [f"self-test: {kind} should pass {s!r}, found {find(s, kind)}" for s in snippets if find(s, kind)]

    pair = len(find("case .search: Color(light: 0x4A8FB8, dark: 0x56B4E9)", "swift"))
    if pair != 2:
        errors.append(f"self-test: a light and a dark literal are 2 colours, not {pair}")

    hit = (1, "a hex colour", "#fff")
    base, bad = read_baseline("# comment\na/b.swift:2\nc.rs:1  # why\n")
    if base != {"a/b.swift": 2, "c.rs": 1} or bad:
        errors.append(f"self-test: baseline read as {base}, {bad}")
    if not read_baseline("a/b.swift two\n")[1]:
        errors.append("self-test: a malformed baseline line should be an error")
    cases = [
        ("a file at its count passes", {"a/b.swift": [hit, hit]}, {"a/b.swift": 2}, False, False),
        ("a file over its count fails", {"a/b.swift": [hit, hit, hit]}, {"a/b.swift": 2}, True, False),
        ("a new file fails", {"new.swift": [hit]}, {}, True, False),
        ("a drop passes with a hint", {"a/b.swift": [hit]}, {"a/b.swift": 2}, False, True),
        ("a file now clean passes with a hint", {}, {"a/b.swift": 2}, False, True),
    ]
    for what, found, baseline, fails, hints in cases:
        e, h = compare(found, baseline)
        if bool(e) != fails or bool(h) != hints:
            errors.append(f"self-test: {what}, but got errors {e} and hints {h}")
    return errors


def main() -> int:
    if "--self-test" in sys.argv[1:]:
        errors = self_test()
        for error in errors:
            print(error, file=sys.stderr)
        if not errors:
            print("colours.py self-test passed.")
        return 1 if errors else 0

    for name in TOKEN_FILES:
        if not (ROOT / name).is_file():
            print(f"{name} is a token file in scripts/colours.py but does not exist; update the list.",
                  file=sys.stderr)
            return 1
    baseline, errors = read_baseline((ROOT / BASELINE).read_text(encoding="utf-8"))
    found = scan()
    more, hints = compare(found, baseline)
    errors += more
    for hint in hints:
        print(hint)
    for error in errors:
        print(error, file=sys.stderr)
    if errors:
        print("\nScreens take colours only from the theme's roles (apple/HerderKit/DESIGN.md, \"Colour "
              "roles\"); a colour a role lacks goes into the token file first.", file=sys.stderr)
        return 1
    total = sum(len(h) for h in found.values())
    print(f"colours: {len(found)} files hold {total} hard-coded colours, none over {BASELINE}.")
    return 0


if __name__ == "__main__":
    sys.exit(main())
