"""Executed with python3 -I -S in the bot container. Tool data arrives on stdin."""
import base64
import fnmatch
import json
import os
import sys
from pathlib import Path

MAX_BOUNDED_READ = 2 * 1024 * 1024  # 2 MiB hard cap

request = json.load(sys.stdin)
tool, args = request["tool"], request["arguments"]
raw_path = args.get("path") or "."
if "\\" in raw_path or "\x00" in raw_path:
    sys.exit("Use a relative workspace path.")
path = Path(raw_path)
if path.is_absolute() or ".." in path.parts:
    sys.exit("Use a relative workspace path.")

work_root = os.path.realpath(".")
for part in (*path.parents, path):
    if part.is_symlink():
        sys.exit("Symbolic links are not supported.")

resolved = os.path.realpath(str(path))
if resolved != work_root and not resolved.startswith(work_root + os.sep):
    sys.exit("Path escapes /work.")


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
elif tool == "list_dir_json":
    if not path.is_dir():
        sys.exit("Expected a directory.")
    norm_rel = "." if str(path) in ("", ".") else path.as_posix()
    raw_items = list(path.iterdir())
    raw_items.sort(key=lambda p: (not p.is_dir(), p.name.lower()))
    truncated = len(raw_items) > 200
    entries = []
    for item in raw_items[:200]:
        is_sym = item.is_symlink()
        is_dir = False if is_sym else item.is_dir()
        size = 0
        if not is_sym and not is_dir:
            try:
                size = item.stat().st_size
            except OSError:
                size = 0
        child_rel = item.name if norm_rel == "." else f"{norm_rel}/{item.name}"
        entries.append({
            "name": item.name,
            "path": child_rel,
            "is_dir": is_dir,
            "is_symlink": is_sym,
            "size": size,
        })
    print(json.dumps({
        "path": norm_rel,
        "entries": entries,
        "truncated": truncated,
    }))
elif tool == "read_file_bounded":
    if not path.is_file() or path.is_symlink():
        sys.exit("Expected a regular file.")
    req_max = int(args.get("max_bytes") or 131072)
    cap = max(1, min(req_max, MAX_BOUNDED_READ))
    size = path.stat().st_size
    with path.open("rb") as stream:
        data = stream.read(cap)
    truncated = size > len(data)
    if b"\x00" in data:
        is_binary = True
        text = None
    else:
        try:
            text = data.decode("utf-8")
            is_binary = False
        except UnicodeDecodeError:
            is_binary = True
            text = None
    norm_rel = path.as_posix()
    print(json.dumps({
        "path": norm_rel,
        "size": size,
        "bytes_read": len(data),
        "truncated": truncated,
        "is_binary": is_binary,
        "text": text,
        "content_base64": base64.b64encode(data).decode("ascii"),
    }))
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
