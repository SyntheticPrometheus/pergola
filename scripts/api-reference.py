#!/usr/bin/env python3
"""Generate docs/API-REFERENCE.md: the command surface, cited to source.

    scripts/api-reference.py            write docs/API-REFERENCE.md
    scripts/api-reference.py --check    verify it is current and every citation resolves

Why a generator: a docs deliverable has to be citable and repeatable. Every row
names the source file and line where the command is implemented or parsed, so a
reviewer can check the claim instead of trusting the prose. Regenerating after a
source change is the whole maintenance story -- --check fails when the committed
page no longer matches the tree, and when a citation no longer names what it says.

This is a reader of the sources, not a second copy of the tables: the only lists
here are the files to scan and the spelling of the Rust constructs.
"""

from __future__ import annotations

import re
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
OUT = ROOT / "docs" / "API-REFERENCE.md"

MAIN = "crates/pergola/src/main.rs"
DAEMON = "crates/pergola/src/daemon.rs"
COMMAND = "crates/pergola-core/src/command.rs"
LIB = "crates/pergola-core/src/lib.rs"
IPC = "crates/pergola/src/ipc.rs"

# One arm: "name" => handler, or "a" | "b" => handler. The first name is the
# canonical spelling; the rest are aliases.
ARM = re.compile(r'^\s*"([^"]+)"(?:\s*\|\s*"[^"]+")*\s*=>\s*(.*)$')
SELF_ARM = re.compile(r"^\s*Self::([A-Za-z0-9_]+)(\([^)]*\))?\s*=>\s*(.*)$")
PARSE_ARM = re.compile(r'^\s*"([^"]+)"\s*(?:\|\s*"[^"]+")*\s*=>\s*Self::([A-Za-z0-9_]+)')
PUB = re.compile(r"^pub (?:mod|use|const|struct|enum|fn) (.*)$")


def lines(path: str) -> list[str]:
    return (ROOT / path).read_text(encoding="utf-8").splitlines()


def block(lines_: list[str], start: str, end: str = "    }") -> tuple[int, int]:
    """(first, last) 1-based line numbers of a block that starts at `start`."""
    first = next(i for i, line in enumerate(lines_, 1) if start in line)
    last = next(i for i in range(first + 1, len(lines_) + 1) if lines_[i - 1] == end)
    return first, last


def arms(path: str, first: int, last: int) -> list[tuple[int, str, str]]:
    """(line, name, handler) for every match arm in a range."""
    out = []
    for i in range(first, last + 1):
        m = ARM.match(lines(path)[i - 1])
        if m:
            handler = m.group(2).strip().rstrip(",")
            if handler == "{":
                handler = "inline block"
            out.append((i, m.group(1), handler))
    return out


def find_block_start(path: str, needle: str) -> int:
    for i, line in enumerate(lines(path), 1):
        if needle in line:
            return i
    raise SystemExit(f"api-reference: could not find {needle!r} in {path}")


def main_verbs() -> list[tuple[int, str, str]]:
    start = find_block_start(MAIN, "let result: Result<()> = match command.as_str() {")
    end = next(i for i in range(start + 1, len(lines(MAIN)) + 1) if lines(MAIN)[i - 1] == "    };")
    return arms(MAIN, start, end)


def daemon_commands() -> list[tuple[int, str, str]]:
    start = find_block_start(DAEMON, "fn dispatch(&mut self, argv: &[String]) -> Result<String> {")
    return arms(DAEMON, start, start + 60)


def enum_variants() -> list[tuple[int, str]]:
    start = find_block_start(COMMAND, "pub enum Command {")
    out = []
    for i in range(start + 1, len(lines(COMMAND)) + 1):
        line = lines(COMMAND)[i - 1]
        if line == "}":
            break
        m = re.match(r"^\s{4}([A-Z][A-Za-z0-9_]*)(?:\([^)]*\))?,\s*$", line)
        if m:
            out.append((i, m.group(1)))
    return out


def name_map() -> dict[str, tuple[int, str]]:
    """variant -> (line, wire name) from Command::name()."""
    start = find_block_start(COMMAND, "pub fn name(&self) -> &'static str {")
    out = {}
    for i in range(start, start + 40):
        m = SELF_ARM.match(lines(COMMAND)[i - 1])
        if m and m.group(3).startswith('"'):
            out[m.group(1)] = (i, m.group(3).strip().strip('",'))
    return out


def url_map() -> tuple[dict[str, tuple[int, str]], int]:
    """variant -> (line, format string), plus the fallback arm's line."""
    start = find_block_start(COMMAND, "pub fn to_url(&self) -> String {")
    out = {}
    fallback = 0
    for i in range(start, start + 40):
        line = lines(COMMAND)[i - 1]
        m = SELF_ARM.match(line)
        if m and "format!" in m.group(3):
            out[m.group(1)] = (i, m.group(3).strip().rstrip(","))
        elif "other =>" in line and "format!" in line:
            fallback = i
    return out, fallback


def parse_map() -> dict[str, tuple[int, str]]:
    """wire name -> (line, variant) from Command::parse(), multi-line arms too."""
    start = find_block_start(COMMAND, "pub fn parse(raw: &str) -> Result<Self, String> {")
    out = {}
    for i in range(start, start + 70):
        line = lines(COMMAND)[i - 1]
        m = ARM.match(line)
        if not m:
            continue
        name = m.group(1)
        rest = m.group(2)
        hit = re.search(r"Self::([A-Za-z0-9_]+)", rest)
        at = i
        if not hit:
            for j in range(i + 1, min(i + 12, len(lines(COMMAND)) + 1)):
                hit = re.search(r"Self::([A-Za-z0-9_]+)", lines(COMMAND)[j - 1])
                if hit:
                    at = j
                    break
        if hit:
            out[name] = (at, hit.group(1))
    return out


def citations() -> list[tuple[str, int, str]]:
    """(path, line, expected substring) for every claim the page makes."""
    out = []
    for line, name, _ in main_verbs():
        out.append((MAIN, line, f'"{name}"'))
    for line, name, _ in daemon_commands():
        out.append((DAEMON, line, f'"{name}"'))
    for line, variant in enum_variants():
        out.append((COMMAND, line, variant))
    for variant, (line, wire) in name_map().items():
        out.append((COMMAND, line, f'"{wire}"'))
    url_arms, url_fallback = url_map()
    for variant, (line, _) in url_arms.items():
        out.append((COMMAND, line, f"Self::{variant}"))
    for _line, variant in enum_variants():
        if variant not in url_arms:
            out.append((COMMAND, url_fallback, "other =>"))
    for name, (line, variant) in parse_map().items():
        out.append((COMMAND, line, f"Self::{variant}"))
    for i, line in enumerate(lines(LIB), 1):
        if PUB.match(line):
            out.append((LIB, i, "pub "))
    for i, line in enumerate(lines(IPC), 1):
        if line.startswith("pub struct ") or line.startswith("pub fn "):
            out.append((IPC, i, "pub "))
    return out


def render() -> str:
    verbs = main_verbs()
    commands = daemon_commands()
    variants = enum_variants()
    names = name_map()
    urls, url_fallback = url_map()
    parses = parse_map()
    fallback = next(i for i, l in enumerate(lines(MAIN), 1) if "_ => forward(&socket, &rest)" in l)
    forward = find_block_start(MAIN, "fn forward(socket: &PathBuf, argv: &[String]) -> Result<()> {")
    daemon_fallback = next(
        i for i, l in enumerate(lines(DAEMON), 1) if "other => {" in l and "parse_command" in "".join(lines(DAEMON)[i:i + 2])
    )
    call = find_block_start(IPC, "pub fn call(socket: &Path, argv: &[String]) -> Result<Response> {")
    subscribe = find_block_start(IPC, "pub fn subscribe(socket: &Path) -> Result<BufReader<UnixStream>> {")

    out: list[str] = []
    add = out.append
    add("# API reference")
    add("")
    add("The programmatic surface of Pergola, cited to the source that implements it.")
    add("")
    add("This page is generated by `scripts/api-reference.py`; do not edit it by hand.")
    add("Regenerate after changing a command, and gate the change with:")
    add("")
    add("```bash")
    add("scripts/api-reference.py            # write this page")
    add("scripts/api-reference.py --check    # fail on drift or a dead citation")
    add("```")
    add("")
    add("Every row below carries a `file:line` citation. `--check` re-reads each cited")
    add("line and fails if it no longer contains the name the row claims, so a stale")
    add("citation cannot survive a commit. The page is self-contained: it can be")
    add("delivered as-is as a documentation artifact.")
    add("")
    add("## Frozen in 1.x")
    add("")
    add("This surface is a compatibility promise for every 1.x release, not only for")
    add("1.0.0: a verb, argument, citation-backed meaning or IPC record named here")
    add("keeps working in a later 1.x, and `layout.json` stays at `version: 2`. A")
    add("1.x release adds rows and optional fields; it does not rename or remove")
    add("one. `docs/COMMANDS.md` § *Frozen interfaces* states the same promise for")
    add("the user-facing command page, and `docs/VERSIONING.md` defines the gate.")
    add("")
    add("## 1. Client verbs (`pergola <verb>`)")
    add("")
    add("A verb is what the user types. The client either handles it in-process or")
    add(f"forwards it to the daemon over the Unix socket (`{MAIN}:{fallback}`, then")
    add(f"`{MAIN}:{forward}`).")
    add("")
    add("| verb | dispatches to | source |")
    add("|---|---|---|")
    for line, name, handler in verbs:
        add(f"| `pergola {name}` | `{handler}` | `{MAIN}:{line}` |")
    add(f"| *anything else* | `forward(&socket, &rest)` | `{MAIN}:{fallback}` |")
    add("")
    add("## 2. Daemon commands")
    add("")
    add("Every command the daemon understands, from `Daemon::dispatch`. A camera")
    add("command not listed here falls through to the `pergola://` parser")
    add(f"(`{DAEMON}:{daemon_fallback}`), so section 3 is the complete camera vocabulary.")
    add("")
    add("| command | handler | source |")
    add("|---|---|---|")
    for line, name, handler in commands:
        add(f"| `{name}` | `{handler}` | `{DAEMON}:{line}` |")
    add(f"| *camera command* | `parse_command(other, rest)` | `{DAEMON}:{daemon_fallback}` |")
    add("")
    add("## 3. Camera vocabulary (`pergola://`)")
    add("")
    add("`Command` is the camera command type. Each variant has one wire name, one")
    add("URL form and one parse arm; the three tables below are the same set read")
    add("three ways.")
    add("")
    add("| variant | wire name | URL form | name() | to_url() | parse() |")
    add("|---|---|---|---|---|---|")
    for line, variant in variants:
        wire = names.get(variant, (0, "?"))[1]
        url = urls.get(variant, (0, "pergola://<name>"))[1]
        url_line = urls.get(variant, (url_fallback, ""))[0]
        parse = parses.get(wire, (0, "?"))[0]
        add(
            f"| `{variant}` | `{wire}` | `{url}` | `{COMMAND}:{names.get(variant, (0, 0))[0]}` "
            f"| `{COMMAND}:{url_line}` | `{COMMAND}:{parse}` |"
        )
    add("")
    add("`Command::parse` accepts both `pergola://<name>` and the bare word, so a")
    add("hotkey binding and an IPC caller use the same string.")
    add("")
    add("## 4. IPC protocol")
    add("")
    add("Line-delimited JSON over a Unix socket: one request line in, one response")
    add("line out. `subscribe` takes the socket over and streams records instead.")
    add("")
    add("| type | fields | source |")
    add("|---|---|---|")
    add(f"| `Request` | `argv: Vec<String>` | `{IPC}:{find_block_start(IPC, 'pub struct Request')}` |")
    add(f"| `Response` | `ok: bool`, `message: String` | `{IPC}:{find_block_start(IPC, 'pub struct Response')}` |")
    add(f"| `call` | send one request, read one response | `{IPC}:{call}` |")
    add(f"| `subscribe` | stream newline-delimited records | `{IPC}:{subscribe}` |")
    add("")
    add("## 5. Core Rust API")
    add("")
    add("`pergola-core` is pure: no X11, no filesystem, no clock. These are its")
    add("public modules and re-exports.")
    add("")
    add("| item | source |")
    add("|---|---|")
    for i, line in enumerate(lines(LIB), 1):
        if PUB.match(line):
            text = line.strip().rstrip(";")
            if text.startswith("pub const"):
                text = text.split("=")[0].strip()
            add(f"| `{text}` | `{LIB}:{i}` |")
    add("")
    return "\n".join(out)


def check() -> int:
    problems = []
    for path, line, expect in citations():
        actual = lines(path)[line - 1]
        if expect not in actual:
            problems.append(f"{path}:{line}: expected {expect!r}, found {actual.strip()!r}")
    expected = render()
    if not OUT.exists():
        problems.append(f"{OUT.relative_to(ROOT)}: missing; run scripts/api-reference.py")
    elif OUT.read_text(encoding="utf-8") != expected:
        problems.append(f"{OUT.relative_to(ROOT)}: out of date; run scripts/api-reference.py")
    for problem in problems:
        print(problem)
    print(
        f"api-reference: {len(citations())} citation(s) checked, "
        f"{len(problems)} problem(s)"
    )
    return 1 if problems else 0


def main() -> int:
    if "--check" in sys.argv:
        return check()
    OUT.write_text(render(), encoding="utf-8")
    print(f"api-reference: wrote {OUT.relative_to(ROOT)} ({len(citations())} citations)")
    return 0


if __name__ == "__main__":
    sys.exit(main())
