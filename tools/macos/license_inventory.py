"""License inventory of the resolved dependencies (stdin: `cargo metadata`).

Usage: cargo metadata --format-version 1 --filter-platform <target> \
         | python3 -I tools/macos/license_inventory.py <package-folder>
Writes THIRD_PARTY_NOTICES.md and copies the license texts to licenses/.
"""
import json
import os
import re
import shutil
import sys

LICENSE_FILE = re.compile(r"^(LICENSE|LICENCE|COPYING|NOTICE)([.-].*)?$")


def license_files(package):
    source = os.path.dirname(package["manifest_path"])
    found = {
        os.path.join(source, name)
        for name in os.listdir(source)
        if LICENSE_FILE.match(name) and os.path.isfile(os.path.join(source, name))
    }
    if package.get("license_file"):
        explicit = os.path.normpath(os.path.join(source, package["license_file"]))
        if os.path.isfile(explicit):
            found.add(explicit)
    return sorted(found)


def main(destination):
    packages = sorted(json.load(sys.stdin)["packages"], key=lambda p: (p["name"], p["version"]))
    lines = [
        "# Resolved dependency license inventory",
        "Includes resolved target/optional dependencies; this is not an exact list of linked "
        "objects. Source license texts are preserved when present in each resolved package.",
    ]
    for package in packages:
        lines.append("- %s %s: %s" % (package["name"], package["version"], package.get("license")))
        files = license_files(package)
        if files:
            target = os.path.join(destination, "licenses", "%s-%s" % (package["name"], package["version"]))
            os.makedirs(target, exist_ok=True)
            for path in files:
                shutil.copy(path, target)
    with open(os.path.join(destination, "THIRD_PARTY_NOTICES.md"), "w", encoding="utf-8") as out:
        out.write("\n".join(lines) + "\n")


if __name__ == "__main__":
    main(sys.argv[1])
