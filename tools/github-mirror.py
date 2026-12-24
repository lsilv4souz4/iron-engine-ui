"""Builds the tree of the GitHub copy of this repository.

The GitHub copy (remote `github`) is a lean mirror: one commit per sync,
without the internal process documents. This script takes a ref (default
`main`), drops those documents and turns every Markdown link that pointed at
a dropped path into plain text, so the copy has no dead links. It writes the
result to the object database and prints the tree id on the last line.

It never touches the working tree, the real index or any branch.

    uv run --no-project python tools/github-mirror.py [ref]
"""

import os
import posixpath
import re
import subprocess
import sys
import tempfile

# Internal documents that stay out of the GitHub copy (git pathspecs).
EXCLUDE = [
    "TAREFAS_*.md",
    "*/TAREFAS_*.md",
    "*RELATORIO*.md",
    "docs",
    "benchmarks",
    # Measuring tools of the development machine.
    "tools/function-map",
    "tools/function-map.sh",
    "tools/measure-version.sh",
    # The checks that follow a release.
    "tools/iron-checks",
    "tools/iron-gaps",
    "tools/checks.sh",
    # Portuguese stays local: everything published is in English.
    "*.pt-BR.md",
    "*/*.pt-BR.md",
]

# Inline Markdown link or image: [text](target "title") / ![alt](target).
INLINE = re.compile(r"(!?)\[((?:[^\[\]]|\[[^\[\]]*\])*)\]\(\s*<?([^)\s>]+)>?(?:\s+\"[^\"]*\")?\s*\)")
# Reference definition: [label]: target
REF_DEF = re.compile(r"^[ ]{0,3}\[([^\]]+)\]:\s*<?(\S+?)>?(?:\s+.*)?$")


def git(args, env=None, data=None):
    out = subprocess.run(
        ["git", *args], input=data, capture_output=True, env=env, check=True
    )
    return out.stdout


def is_external(target):
    return re.match(r"^[a-zA-Z][a-zA-Z0-9+.-]*:", target) is not None or target.startswith("#")


def resolve(source, target):
    path = target.split("#", 1)[0].split("?", 1)[0]
    if not path:
        return None
    if path.startswith("/"):
        joined = path.lstrip("/")
    else:
        joined = posixpath.join(posixpath.dirname(source), path)
    norm = posixpath.normpath(joined)
    return None if norm.startswith("..") else norm.rstrip("/")


def main():
    ref = sys.argv[1] if len(sys.argv) > 1 else "main"
    fd, index = tempfile.mkstemp(prefix="github-mirror-index-")
    os.close(fd)
    os.remove(index)
    env = dict(os.environ, GIT_INDEX_FILE=index)
    try:
        git(["read-tree", ref], env)
        git(["rm", "-r", "-q", "--cached", "--ignore-unmatch", "--", *EXCLUDE], env)
        everything = set(git(["ls-tree", "-r", "--name-only", "-z", ref]).decode().split("\0")) - {""}
        kept = set(git(["ls-files", "-z"], env).decode().split("\0")) - {""}
        removed = everything - kept
        kept_dirs = {posixpath.dirname(p) for p in kept}
        kept_dirs |= {d for p in kept_dirs for d in parents(p)}
        removed_dirs = {d for p in removed for d in parents(posixpath.dirname(p))} - kept_dirs

        def dropped(path):
            return path is not None and (path in removed or path in removed_dirs)

        files_changed = 0
        links_dropped = 0
        for path in sorted(p for p in kept if p.lower().endswith(".md")):
            text = git(["cat-file", "blob", f"{ref}:{path}"]).decode("utf-8")
            count = 0

            dead_refs = set()
            lines = text.split("\n")
            kept_lines = []
            for line in lines:
                m = REF_DEF.match(line.rstrip("\r"))
                if m and not is_external(m.group(2)) and dropped(resolve(path, m.group(2))):
                    dead_refs.add(m.group(1).lower())
                    count += 1
                    continue
                kept_lines.append(line)
            new = "\n".join(kept_lines)

            def inline(m):
                nonlocal count
                bang, label, target = m.group(1), m.group(2), m.group(3)
                if is_external(target) or not dropped(resolve(path, target)):
                    return m.group(0)
                count += 1
                return label

            new = INLINE.sub(inline, new)
            if dead_refs:
                def ref_use(m):
                    nonlocal count
                    key = (m.group(3) or m.group(2)).lower()
                    if key in dead_refs:
                        count += 1
                        return m.group(2)
                    return m.group(0)

                new = re.sub(r"(!?)\[([^\[\]]+)\]\[([^\[\]]*)\]", ref_use, new)

            if new != text:
                blob = git(["hash-object", "-w", "--stdin"], data=new.encode("utf-8")).decode().strip()
                mode = git(["ls-files", "-s", "--", path], env).decode().split(" ", 1)[0]
                git(["update-index", "--cacheinfo", f"{mode},{blob},{path}"], env)
                files_changed += 1
                links_dropped += count
                print(f"{count:4} {path}")

        if drop_workspace_members(ref, env, dropped):
            # The workspace lost members: let cargo drop their entries from
            # Cargo.lock, on an exported copy of the tree, so the copy builds
            # with `--locked`.
            relock(git(["write-tree"], env).decode().strip(), env)

        tree = git(["write-tree"], env).decode().strip()
        print(f"removed files: {len(removed)}; links turned into text: {links_dropped} in {files_changed} files")
        print(tree)
    finally:
        if os.path.exists(index):
            os.remove(index)


def put(env, path, data):
    blob = git(["hash-object", "-w", "--stdin"], data=data).decode().strip()
    git(["update-index", "--cacheinfo", f"100644,{blob},{path}"], env)


def drop_workspace_members(ref, env, dropped):
    """Removes from the root Cargo.toml the members whose folder was dropped."""
    text = git(["cat-file", "blob", f"{ref}:Cargo.toml"]).decode("utf-8")
    out = []
    gone = []
    for line in text.split("\n"):
        m = re.match(r'^\s*"([^"]+)",?\s*$', line.rstrip("\r"))
        if m and dropped(posixpath.normpath(m.group(1))):
            gone.append(m.group(1))
            continue
        out.append(line)
    if not gone:
        return False
    put(env, "Cargo.toml", "\n".join(out).encode("utf-8"))
    print(f"workspace members dropped: {', '.join(gone)}")
    return True


def relock(tree, env):
    import io
    import shutil
    import tarfile

    work = tempfile.mkdtemp(prefix="github-mirror-tree-")
    try:
        archive = git(["archive", "--format=tar", tree])
        with tarfile.open(fileobj=io.BytesIO(archive)) as tar:
            tar.extractall(work, filter="data")
        subprocess.run(
            ["cargo", "metadata", "--format-version", "1", "--offline"],
            cwd=work, capture_output=True, check=True,
        )
        with open(os.path.join(work, "Cargo.lock"), "rb") as f:
            put(env, "Cargo.lock", f.read())
    finally:
        shutil.rmtree(work, ignore_errors=True)


def parents(path):
    out = []
    while path:
        out.append(path)
        path = posixpath.dirname(path)
    return out


if __name__ == "__main__":
    main()
