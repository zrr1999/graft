#!/usr/bin/env python3
"""Scan tracked or specified text files for accidental leaks of internal/secret data.

This script intentionally contains only generic, safe-to-publish patterns.
Machine-local organization-specific rules are loaded automatically from an optional
denylist file outside the repository (via ``PUBLIC_HYGIENE_DENYLIST``,
``$XDG_CONFIG_HOME/public-hygiene/denylist.txt``, or
``~/.config/public-hygiene/denylist.txt``).
"""

from __future__ import annotations

import os
import re
import subprocess
import sys
from collections.abc import Iterable
from dataclasses import dataclass
from pathlib import Path

ALLOW_MARKER = "public-hygiene: allow"
SKIP_FILENAMES = frozenset({"Cargo.lock", "uv.lock", "package-lock.json", "mise.lock"})
SKIP_DIR_PARTS = frozenset({".git", "target", "node_modules", "__pycache__", ".venv"})
SKIP_REL_PATHS = frozenset({"scripts/check_public_hygiene.py", "tests/test_public_hygiene.py"})

BENIGN_PATH_USERS = frozenset(
    {
        "user",
        "alice",
        "bob",
        "dev",
        "example",
        "your-user",
        "runner",
        "ubuntu",
        "vscode",
        "runneradmin",
    }
)


@dataclass(frozen=True)
class Rule:
    name: str
    pattern: re.Pattern[str]
    is_secret: bool = False
    is_path: bool = False


BUILTIN_RULES: tuple[Rule, ...] = (
    Rule(
        "intranet-domain",
        re.compile(r"\b[a-z0-9-]+(?:\.[a-z0-9-]+)*-int\.com\b", re.IGNORECASE),
    ),
    Rule(
        "internal-tld",
        re.compile(r"\b[a-z0-9-]+\.(?:internal|corp|lan)\b", re.IGNORECASE),
    ),
    Rule(
        "abs-user-path",
        re.compile(r"(?<![\w/])/(?:root|home|Users|gpfs|opt/mnt)/([A-Za-z0-9_.-]+)/([A-Za-z0-9_./-]+)"),
        is_path=True,
    ),
    Rule(
        "internal-cluster-host",
        re.compile(
            r"\b(?:(?:bj|tj|sz|sh|gz|hz|cd|nj)-[0-9]+-cluster-[a-z0-9-]+|[a-z]{2,4}-inf-[a-z0-9-]+-[a-z0-9-]+)\b",
            re.IGNORECASE,
        ),
    ),
    Rule(
        "age-secret-key",
        re.compile(r"AGE-SECRET-KEY-1[A-Z0-9]{20,}"),
        is_secret=True,
    ),
    Rule(
        "github-token",
        re.compile(r"\b(?:ghp_[A-Za-z0-9]{20,}|github_pat_[A-Za-z0-9_]{20,})\b"),
        is_secret=True,
    ),
    Rule(
        "private-key-header",
        re.compile(r"-----BEGIN [A-Z0-9 ]*PRIVATE KEY-----"),
        is_secret=True,
    ),
    Rule(
        "bearer-token",
        re.compile(r"(?:^|[\s'\"])Bearer\s+[A-Za-z0-9._-]{24,}"),
        is_secret=True,
    ),
)


def _redact(text: str, *, is_secret: bool) -> str:
    stripped = text.strip()
    if is_secret and len(stripped) > 12:
        return f"{stripped[:6]}...{stripped[-4:]}"
    if len(stripped) > 80:
        return f"{stripped[:77]}..."
    return stripped


def _denylist_candidates() -> list[Path]:
    explicit = os.environ.get("PUBLIC_HYGIENE_DENYLIST", "").strip()
    if explicit:
        return [Path(explicit).expanduser()]
    cands: list[Path] = []
    xdg = os.environ.get("XDG_CONFIG_HOME", "").strip()
    if xdg:
        cands.append(Path(xdg).expanduser() / "public-hygiene" / "denylist.txt")
    cands.append(Path.home() / ".config" / "public-hygiene" / "denylist.txt")
    return cands


def load_extra_rules() -> list[Rule]:
    for cand in _denylist_candidates():
        if not cand.is_file():
            continue
        rules: list[Rule] = []
        for idx, raw in enumerate(cand.read_text(encoding="utf-8", errors="replace").splitlines(), 1):
            line = raw.strip()
            if not line or line.startswith("#"):
                continue
            try:
                rules.append(Rule(f"denylist:{idx}", re.compile(line, re.IGNORECASE), is_secret=True))
            except re.error as exc:
                print(f"warning: invalid regex in {cand}:{idx}: {exc}", file=sys.stderr)
        return rules
    return []


def _is_binary(data: bytes) -> bool:
    return b"\x00" in data[:8192]


def _should_skip(path: Path) -> bool:
    if path.name in SKIP_FILENAMES:
        return True
    parts = set(path.parts)
    if parts & SKIP_DIR_PARTS:
        return True
    posix = path.as_posix().lstrip("./")
    if posix in SKIP_REL_PATHS:
        return True
    return posix.endswith(tuple(SKIP_REL_PATHS))


def _is_benign_path_match(match: re.Match[str]) -> bool:
    user_seg = match.group(1).lower()
    full = match.group(0).lower()
    if user_seg in BENIGN_PATH_USERS:
        return True
    return "example" in full or "placeholder" in full


def scan_text(text: str, *, rules: Iterable[Rule], display_path: str) -> list[str]:
    findings: list[str] = []
    for lineno, line in enumerate(text.splitlines(), 1):
        if ALLOW_MARKER in line:
            continue
        for rule in rules:
            for match in rule.pattern.finditer(line):
                if rule.is_path and _is_benign_path_match(match):
                    continue
                snippet = _redact(match.group(0), is_secret=rule.is_secret)
                findings.append(f"{display_path}:{lineno}: [{rule.name}] {snippet}")
    return findings


def scan_file(path: Path, *, rules: list[Rule], root: Path | None = None) -> list[str]:
    if _should_skip(path) or not path.is_file() or path.is_symlink():
        return []
    try:
        raw = path.read_bytes()
    except OSError:
        return []
    if _is_binary(raw):
        return []
    try:
        display = path.resolve().relative_to(root.resolve()).as_posix() if root else path.as_posix()
    except ValueError:
        display = path.as_posix()
    text = raw.decode("utf-8", errors="replace")
    return scan_text(text, rules=rules, display_path=display)


def _git_ls_files() -> list[Path]:
    proc = subprocess.run(
        ["git", "ls-files", "-z"],
        check=True,
        capture_output=True,
    )
    items = [entry.decode("utf-8", errors="surrogateescape") for entry in proc.stdout.split(b"\x00") if entry]
    return [Path(p) for p in items]


def main(argv: list[str] | None = None) -> int:
    args = sys.argv[1:] if argv is None else argv
    rules = [*BUILTIN_RULES, *load_extra_rules()]
    root = Path.cwd()
    paths = [Path(a) for a in args] if args else _git_ls_files()
    all_findings: list[str] = []
    for path in paths:
        all_findings.extend(scan_file(path, rules=rules, root=root))
    if all_findings:
        for item in all_findings:
            print(item, file=sys.stderr)
        print(f"public-hygiene: found {len(all_findings)} potential issue(s).", file=sys.stderr)
        return 1
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
