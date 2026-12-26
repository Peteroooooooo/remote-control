"""Verify the indexed rcY plugin snapshots or stage one update from a local Git repository."""

import argparse
import json
import subprocess
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
LOCK = ROOT / "plugins/lock.json"
NAMES = ("kvm", "ssh", "files")


def git(*args, repo=ROOT, data=None):
    return subprocess.run(
        ["git", *args], cwd=repo, check=True, input=data, stdout=subprocess.PIPE
    ).stdout


def rev(repo, ref, kind):
    return git("rev-parse", "--verify", "--end-of-options", f"{ref}^{{{kind}}}", repo=repo).decode().strip()


def check(name, pin):
    prefix = f"plugins/{name}/"
    git("diff", "--quiet", "--", prefix)
    tree = git("write-tree", f"--prefix={prefix}").decode().strip()
    if tree != pin["tree"] or git("ls-files", "--others", "--exclude-standard", "--", prefix):
        raise SystemExit(f"{prefix} differs from {pin['repository']} at {pin['commit']}")


def update(name, source, ref, pins):
    # Refuse a wrong repository, an incomplete history, and local modifications.
    pin = pins[name]
    prefix = f"plugins/{name}"
    git("diff", "--quiet", "HEAD", "--", prefix)
    git("diff", "--quiet", "--", "plugins/lock.json")
    for sibling in NAMES:
        check(sibling, pins[sibling])
    if rev(source, pin["commit"], "tree") != pin["tree"]:
        raise SystemExit("Previous plugin tree does not match lock.json")
    new = rev(source, ref, "commit")
    tree = rev(source, new, "tree")
    if tree == pin["tree"]:
        return
    entries = git("ls-tree", "-rz", new, repo=source).split(b"\0")
    if any(entry and not entry.startswith(b"100644 blob ") for entry in entries):
        raise SystemExit("Only ordinary source files are supported")
    if f'name = "{pin["repository"]}"' not in git("show", f"{new}:Cargo.toml", repo=source).decode().splitlines():
        raise SystemExit("Unexpected plugin package name")
    patch = git("diff", "--no-ext-diff", "--no-textconv", "--binary", "--no-renames",
                "--src-prefix=a/", "--dst-prefix=b/", pin["commit"], new, repo=source)
    git("apply", "--index", f"--directory={prefix}", "-", data=patch)
    pin.update(commit=new, tree=tree)
    check(name, pin)
    LOCK.write_text(json.dumps(pins, indent=2) + "\n", encoding="utf-8")
    git("add", "--", "plugins/lock.json")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    commands = parser.add_subparsers(dest="command", required=True)
    commands.add_parser("check")
    refresh = commands.add_parser("update")
    refresh.add_argument("name", choices=NAMES)
    refresh.add_argument("source", type=Path)
    refresh.add_argument("revision")
    args = parser.parse_args()
    pins = json.loads(LOCK.read_text(encoding="utf-8"))
    if args.command == "update":
        update(args.name, args.source.resolve(), args.revision, pins)
    for name in NAMES:
        check(name, pins[name])
        print(f"{name}: {pins[name]['commit']}")


if __name__ == "__main__":
    try:
        main()
    except subprocess.CalledProcessError as error:
        raise SystemExit(f"Git check failed: {error}") from error
