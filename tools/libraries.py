#!/usr/bin/env python3
"""Writes assets/libraries.txt, which the app shows under Help: every library that ends up in Oxel on any of the
three systems, with its license. Fails when one has a license that doesn't go with GPL-3.0-or-later.

    python3 -I tools/libraries.py          writes the list
    python3 -I tools/libraries.py --check  fails if it's out of date
"""

import json
import re
import subprocess
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
LIST = ROOT / "assets/libraries.txt"
SYSTEMS = ["aarch64-apple-darwin", "x86_64-apple-darwin", "x86_64-pc-windows-msvc", "x86_64-unknown-linux-gnu"]
# Each of these can be part of a program under GPL-3.0-or-later.
FINE = {
    "0BSD", "AGPL-3.0-or-later", "Apache-2.0", "BSD-2-Clause", "BSD-3-Clause", "BSL-1.0", "CC0-1.0", "CDLA-Permissive-2.0",
    "GPL-3.0-or-later", "ISC", "LGPL-2.1-or-later", "LGPL-3.0-or-later", "MIT", "MIT-0", "MPL-2.0", "NCSA",
    "OFL-1.1", "Unicode-3.0", "Unicode-DFS-2016", "Unlicense", "WTFPL", "Zlib", "bzip2-1.0.6",
}
# Libraries that have their license in a file but don't name it, as looked up there.
LOOKED_UP = {("tree-sitter-graphql", "0.1.0"): "MIT"}


def fits(text):
    """Whether an SPDX expression can be met with the licenses above."""
    words = re.findall(r"\(|\)|[^\s()]+", text.replace("/", " OR "))
    words = [w for i, w in enumerate(words) if w != "WITH" and (i == 0 or words[i - 1] != "WITH")]
    terms = [w if w in ("(", ")") else {"AND": "and", "OR": "or"}.get(w.upper(), str(w in FINE)) for w in words]
    # Only the words above are left, so there is nothing of a stranger's to run.
    return bool(terms) and eval(" ".join(terms))


def libraries():
    found = {}
    for system in SYSTEMS:
        args = ["cargo", "metadata", "--format-version", "1", "--locked", "--filter-platform", system]
        data = json.loads(subprocess.run(args, cwd=ROOT, capture_output=True, text=True, check=True).stdout)
        packages = {p["id"]: p for p in data["packages"]}
        nodes = {n["id"]: n for n in data["resolve"]["nodes"]}
        todo = [i for i, p in packages.items() if p["name"] == "oxel"]
        seen = set()
        while todo:
            one = todo.pop()
            if one in seen:
                continue
            seen.add(one)
            # What only builds or tests Oxel isn't in it.
            todo += [d["pkg"] for d in nodes[one]["deps"] if any(k["kind"] is None for k in d["dep_kinds"])]
        for one in seen - set(data["workspace_members"]):
            p = packages[one]
            found[p["name"], p["version"]] = (
                p["license"] or LOOKED_UP.get((p["name"], p["version"]), ""),
                p["repository"] or p["homepage"] or "",
            )
    return found


def main():
    found = libraries()
    bad = [f"{name} {version}: {license or 'no license'}" for (name, version), (license, _) in sorted(found.items())
           if not fits(license)]
    if bad:
        sys.exit("Look at these licenses:\n" + "\n".join(bad))
    text = "".join(f"{name}\t{version}\t{license}\t{home}\n" for (name, version), (license, home) in sorted(found.items()))
    if "--check" in sys.argv:
        if LIST.read_text() != text:
            sys.exit(f"{LIST.relative_to(ROOT)} is out of date. Run python3 -I tools/libraries.py")
    else:
        LIST.write_text(text)
    print(f"{len(found)} libraries")


main()
