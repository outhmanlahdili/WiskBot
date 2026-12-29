"""Executed with python3 -I -S in the bot container. Tool data arrives on stdin."""
import fnmatch
import json
import os
import sys
from pathlib import Path

request = json.load(sys.stdin)
tool, args = request["tool"], request["arguments"]
path = Path(args.get("path") or ".")
if path.is_absolute() or ".." in path.parts:
    sys.exit("Use a relative workspace path.")
for part in (*path.parents, path):
    if part.is_symlink():
        sys.exit("Symbolic links are not supported.")


def read_text(file):
    if not file.is_file() or file.is_symlink():
        sys.exit("Expected a regular file.")
    with file.open("rb") as stream:
        data = stream.read(524289)
    if len(data) > 524288:
        sys.exit("File exceeds 512 KiB.")
    return data.decode("utf-8")


if tool == "list_dir":
    if not path.is_dir():
        sys.exit("Expected a directory.")
    for i, item in enumerate(path.iterdir()):
        if i >= 200:
            print("[truncated]")
            break
        print(item.name + ("@" if item.is_symlink() else "/" if item.is_dir() else ""))
elif tool == "read_file":
    try:
        lines = read_text(path).splitlines(keepends=True)
    except UnicodeDecodeError:
        sys.exit("Expected a UTF-8 text file.")
    sys.stdout.write("".join(lines[(args.get("start_line") or 1) - 1:args.get("end_line")]))
elif tool in ("write_file", "edit_file"):
    if path.exists() and not path.is_file():
        sys.exit("Expected a regular file.")
    if tool == "edit_file":
        data = read_text(path)
        old = args["old_text"]
        replace_all = args.get("replace_all", False)
        if not old or old not in data or (not replace_all and data.count(old) != 1):
            sys.exit("Old text missing or ambiguous.")
        data = data.replace(old, args["new_text"])
    else:
        data = args["content"]
    if len(data.encode()) > 524288:
        sys.exit("Result exceeds 512 KiB.")
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_bytes(data.encode())
    print("Saved", path)
elif tool in ("find_files", "search_files"):
    if not path.is_dir():
        sys.exit("Expected a directory.")
    pattern = args.get("pattern") or args.get("file_pattern") or "*"
    query = args.get("query", "")
    sensitive = args.get("case_sensitive", False)
    scanned = hits = 0
    for directory, _, files in os.walk(path, followlinks=False):
        for name in files:
            scanned += 1
            if scanned > 1500:
                sys.exit(0)
            file = Path(directory, name)
            # Match the host search policy. Sensitive reads need a separate approval.
            leaf = name.strip().rstrip(". ").lower()
            if (leaf in {".env", ".npmrc", ".pypirc", ".netrc", "id_rsa", "id_ed25519", "credentials.json"}
                    or leaf.startswith((".env.", "id_rsa.", "id_ed25519."))
                    or leaf.endswith((".pem", ".key", ".pfx", ".p12"))):
                continue
            if file.is_symlink() or not file.is_file() or not (fnmatch.fnmatchcase(name, pattern)
                    or fnmatch.fnmatchcase(file.as_posix(), pattern)):
                continue
            if tool == "find_files":
                print(file)
                hits += 1
            elif file.stat().st_size <= 524288:
                try:
                    lines = read_text(file).splitlines()
                except (UnicodeError, OSError):
                    continue
                for n, line in enumerate(lines, 1):
                    if (query in line if sensitive else query.casefold() in line.casefold()):
                        print(f"{file}:{n}: {line[:500]}")
                        hits += 1
                        if hits >= 100:
                            sys.exit(0)
            if hits >= 100:
                sys.exit(0)
else:
    sys.exit("Unsupported file operation.")
