#!/usr/bin/env python3
"""Prepare one exact Framework source with its single sibling Toolkit dependency."""
import re
import subprocess
import sys
import tomllib
from pathlib import Path

URL = "https://github.com/os-medusa/lawn-framework.git"
TOOLKIT_URL = "https://github.com/os-medusa/lawn-toolkit"
PATH = Path("deps/lawn-framework")
REV = re.compile(r"[0-9a-f]{40}")


def require(ok, message):
    if not ok:
        raise SystemExit(message)


def git(*args, allow_failure=False):
    result = subprocess.run(["git", "-C", str(PATH), *args], text=True, stdout=subprocess.PIPE,
                            check=not allow_failure)
    return result


def prepared(original):
    # Only the single workspace dependency may be replaced. Accept historical
    # rev pins when replaying a recorded build, and main for development.
    parsed = tomllib.loads(original)
    dep = parsed["workspace"]["dependencies"]["lawn-toolkit"]
    require(set(dep) in ({"git","rev","default-features"}, {"git","branch","default-features"})
            and dep["git"] == TOOLKIT_URL and dep["default-features"] is False
            and (dep.get("branch") == "main" or isinstance(dep.get("rev"),str) and REV.fullmatch(dep["rev"])),
            "Unexpected Framework Toolkit dependency")
    selector = 'branch = "main"' if "branch" in dep else f'rev = "{dep["rev"]}"'
    needle = f'git = "{TOOLKIT_URL}", {selector}'
    require(original.count(needle) == 1, "Unexpected Framework Toolkit manifest format")
    result = original.replace(needle, 'path = "../lawn-toolkit"')
    expected = tomllib.loads(original)
    expected["workspace"]["dependencies"]["lawn-toolkit"] = {"path":"../lawn-toolkit", "default-features":False}
    require(tomllib.loads(result) == expected, "Framework workspace rewrite changed other fields")
    return result


def main():
    target = sys.argv[1]
    require(REV.fullmatch(target), "Framework revision must be a full Git SHA")
    require(not PATH.is_symlink(), "Refusing symlink at Framework checkout")
    if not PATH.exists():
        subprocess.run(["git","clone","--no-checkout",URL,str(PATH)],check=True)
        git("checkout","--detach",target)
    require(PATH.is_dir() and Path(git("rev-parse","--show-toplevel").stdout.strip()).resolve() == PATH.resolve()
            and git("remote","get-url","origin").stdout.strip() in (URL, URL.removesuffix(".git")), "Unexpected Framework checkout")
    old = git("rev-parse","HEAD").stdout.strip()
    manifest = PATH/"Cargo.toml"
    require(manifest.is_file() and not manifest.is_symlink(), "Invalid Framework manifest")
    original = git("show","HEAD:Cargo.toml").stdout
    require(manifest.read_text() in (original,prepared(original)), "Refusing unrelated Framework Cargo.toml edits")
    changes = git("status","--porcelain=v1","--untracked-files=all").stdout.splitlines()
    require(all(change == " M Cargo.toml" for change in changes), "Refusing changes in Framework checkout")
    if old != target:
        require(git("symbolic-ref","--quiet","HEAD",allow_failure=True).returncode != 0,
                "Refusing to replace a local Framework branch")
        git("fetch","--no-tags","origin",target)
        target_original = git("show",target+":Cargo.toml").stdout
        prepared(target_original)  # Validate new source before editing old copy.
        manifest.write_text(original)
        git("checkout","--detach",target)
        original = target_original
    require(git("rev-parse","HEAD").stdout.strip() == target, "Unexpected Framework revision")
    manifest.write_text(prepared(original))
    print("Framework revision:",target)


if __name__ == "__main__":
    main()
