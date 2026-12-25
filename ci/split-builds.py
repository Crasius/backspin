"""Splits the builds of the CI image into two lists for tar (ci/image.sh): what belongs to the
workspace's own crates, which every change to them builds again, and what belongs to their
dependencies, which stays the same until something they are built from changes: `Cargo.lock`, a
feature, a profile or a flag.

Cargo names a build's file or folder `<crate>-<hash>`, a library's `lib<crate>-<hash>`. An entry goes
to the dependencies only when it carries such a name and no crate or target of the workspace has
it. Everything else, every folder included, goes to the workspace's list. So each entry is in exactly
one list, and a name the two share costs only some reuse.

Usage: python3 -I ci/split-builds.py <builds folder> <dependencies' list> <workspace's list>
The lists hold paths relative to /, sorted, each ended by a NUL.
"""

import json
import os
import re
import subprocess
import sys

NAMED = re.compile(r"^(.+)-[0-9a-f]{16}(\..*)?$")


def own_names():
    metadata = json.loads(
        subprocess.run(
            ["cargo", "metadata", "--locked", "--no-deps", "--format-version", "1"],
            check=True,
            stdout=subprocess.PIPE,
        ).stdout
    )
    names = set()
    for package in metadata["packages"]:
        names.add(package["name"])
        # Every package's build script has the same target name; its folder names the package.
        names.update(t["name"] for t in package["targets"] if "custom-build" not in t["kind"])
    return {name.replace("-", "_") for name in names}


def is_dependency(path, own):
    named = [m.group(1).replace("-", "_") for m in map(NAMED.match, path.split("/")) if m]
    return bool(named) and not any(n in own or n.removeprefix("lib") in own for n in named)


def stop(error):
    raise error


def main():
    root, *lists = sys.argv[1:]
    own = own_names()
    entries = {True: [], False: []}
    # os.walk skips a folder it cannot read unless told otherwise, and the image would lack it.
    for folder, folders, files in os.walk(root, onerror=stop):
        entries[False].append(folder)
        links = [f for f in folders if os.path.islink(os.path.join(folder, f))]
        for name in files + links:
            path = os.path.join(folder, name)
            entries[is_dependency(os.path.relpath(path, root).replace(os.sep, "/"), own)].append(path)
    for dependencies, file in zip((True, False), lists, strict=True):
        with open(file, "wb") as out:
            for path in sorted(os.fsencode(p) for p in entries[dependencies]):
                out.write(path.lstrip(b"/") + b"\0")
        print(f"split-builds: {len(entries[dependencies])} entries in {os.path.basename(file)}")


main()
