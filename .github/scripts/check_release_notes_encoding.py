#!/usr/bin/env python3
"""Fail before publishing if release notes are not clean UTF-8 text.

This guards against the CNB release restore failure where a UTF-8 release
notes file was read with the Windows OEM/ANSI code page (CP437/CP1252) and the
resulting mojibake was uploaded as the Release body.
"""

from pathlib import Path
import sys


def main() -> int:
    if len(sys.argv) != 2:
        print("usage: check_release_notes_encoding.py <release-notes.md>", file=sys.stderr)
        return 2
    path = Path(sys.argv[1])
    try:
        text = path.read_bytes().decode("utf-8")
    except UnicodeDecodeError as exc:
        print(f"Release notes are not valid UTF-8: {path}: {exc}", file=sys.stderr)
        return 1
    if "\ufffd" in text:
        print(f"Release notes contain Unicode replacement characters: {path}", file=sys.stderr)
        return 1
    # A UTF-8 string decoded as CP437/CP1252 can be detected by reversing that
    # decoding: the mojibake text encodes back to the original UTF-8 bytes.
    for encoding in ("cp437", "cp1252"):
        try:
            repaired = text.encode(encoding).decode("utf-8")
        except (UnicodeEncodeError, UnicodeDecodeError):
            continue
        if repaired != text and any("\u4e00" <= ch <= "\u9fff" for ch in repaired):
            print(f"Release notes look like {encoding}-decoded UTF-8 mojibake: {path}", file=sys.stderr)
            return 1
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
