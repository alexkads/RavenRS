#!/usr/bin/env python3
"""Turns one storytold project's crates, at one revision, into the module layout of its RavenRS crate.

    scripts/storytold/convert.py <project> <checkout> <revision> <out dir> [--with <repo>=<checkout>@<revision> ...]

<project> is a key of projects.json (gridcraft, wordcraft, pdfcraft); <checkout> a clone of its
repository (a partial clone, `--filter=blob:none`, is enough). Run against the revision in the
crate's NOTICE, it reproduces the crate but for our own changes; that is how the conversion is
checked before a newer revision is merged in with merge.py. See the ravenrs-<project> skills.

For every source in projects.json (a crate of theirs, or a crate they vendor):

- <path>/src/** becomes src/<module>/**, and lib.rs becomes mod.rs;
- <path>/tests/it/** becomes tests/<module>_it/**, and <path>/tests/<x> becomes tests/<module>_<x>;
- `crate::` inside the source becomes `crate::<module>::`, and the source's crate name (`ident`)
  becomes `crate::<module>` in src/ and `<lib>::<module>` in tests/; with "precise", only where
  the name is a path or in a `use`, for names that are also words in prose (hayro, lopdf);
- a module may be nested (`third_party::hayro` lands in src/third_party/hayro/); "tests": false
  leaves a source's integration tests out;
- `feature = "x"` follows the source's "features": true is always on, false always off, a string
  renames it to one of our features; features not listed are left as they are;
- include_bytes!/include_str! of a relative path is pointed at where that file lands: inside a
  converted source, or, for files elsewhere in their repository (fonts, fixtures), under
  assets/<their path>, copied too (a path missing from their repository is left as it was);
- `env!("CARGO_PKG_VERSION")` becomes the source crate's own version, read from its Cargo.toml (or
  its workspace's) at the revision it is read at: in ours it would name our crate's version;
- so does `concat!(env!("CARGO_MANIFEST_DIR"), "/<path>")`, read at run time, and
  `format!("{}/<path>…", env!("CARGO_MANIFEST_DIR"))` and `Path::new(env!("CARGO_MANIFEST_DIR")).join("<path>")`,
  whose folder is copied whole when it is one (a test that lists it), where the source's tests run,
  and `#[path]` to a file of another source; a path that is not in their repository
  (`../../target/…`), their repository's root or a folder of crates is left as it was;
- `extern crate self as <its name>;` goes, with the attributes above it;
- a unit test that runs its own binary again with `"--exact", "<path>"` (other `--flags` may come
  between) names the path from our root;
- a root's `#![no_std]`, `#![recursion_limit = …]` and `#![doc = include_str!("../README.md")]` go: in a module they would
  warn, and their README is not our documentation;
- a macro the source exports (`#[macro_export]`) lands at our crate's root, so the source's
  root re-exports it, to be found where it was;
- the conditions left with `all()` or `any()` in them are folded: `#[cfg(<always>)]` goes,
  `cfg_attr(<always>, a)` becomes `#[a]`, `cfg!` becomes `true` or `false`;
- "unit_tests": false compiles out a source's `#[cfg(test)]` code, for vendored crates whose
  tests the project never ran;
- code blocks in doc comments are built from outside the crate: crate names in them become
  `<lib>::<module>`, and `crate::` is left as it is;
- "replace" lists regular expressions applied last, for the few lines no rule above covers;
  "replace_first", the ones applied before every other rule (so a file they stop reading is not
  copied);
- "repo" names another repository of the same project ("craft-libs"), whose clone and revision
  come with --with: a source read from there at its own revision, as GridCraft pins craft-libs;
- "rev_from" names a dependency of the project's root Cargo.toml ("craft-exr"): the source is read
  at the `rev = "…"` of that line, at the project's revision, and not at the one --with gives, for
  a project that pins one repository at several revisions (EffectCraft pins craft-libs at three);
  then --with may leave the revision out, as <repo>=<checkout>;
- "only" keeps just the listed files of a source (paths inside it);
- "test_data": "in_place" keeps data the tests read by a relative path (tests/golden/…) where it
  was, instead of under the module's prefix;
- tests/common/ becomes tests/<module>_common/, and `mod common;` in a test points there;
- "build_rs": true makes the source's build.rs the crate's (one source per project);
- a crate root's `mod <its own module's name>;` gets `#[allow(clippy::module_inception)]`: the
  nesting is the conversion's, not theirs;
- `#[cfg(any())] mod x;` whose file did not come (a test module of a source whose tests stay out)
  goes, with its attributes: it never compiles, but rustfmt opens it;
- "readme": true puts the source's README.md beside its module, with the crate names of its
  examples converted, since the docs include it and it runs as doctests.

Files outside src/ and tests/ (manifests, benches, examples) are not converted: the manifest is
ours. Then every .rs file is formatted with the crate's rustfmt.toml, since the paths changed
length and lines break elsewhere.
"""
import json
import os
import posixpath
import re
import subprocess
import sys

HERE = os.path.dirname(os.path.abspath(__file__))
ROOT = os.path.normpath(os.path.join(HERE, "..", ".."))
CRATE_ONLY = re.compile(r'^#!\[(?:no_std|recursion_limit\s*=\s*"\d+"|[^\n]*unused_crate_dependencies[^\n]*|cfg_attr\([^\n]*,\s*no_std\)|doc\s*=\s*include_str!\("[^"]*README[^"]*"\))\]\n', re.M)
MACRO = re.compile(r"#\[macro_export\]\s*(?:#\[[^\]]*\]\s*)*macro_rules!\s*(\w+)")
MANIFEST = re.compile(r'(concat!\(\s*env!\("CARGO_MANIFEST_DIR"\)\s*,\s*)"/([^"]+)"')
INCLUDE = re.compile(r'(include_(?:bytes|str)!\(\s*)"(\.{1,2}/[^"]+)"')
# The manifest directory joined at run time: the `{}/` of a `format!` whose argument it is, or
# the string a `Path::new(env!(…))` / `PathBuf::from(env!(…))` is joined with.
RUNTIME_FORMAT = re.compile(r'(format!\(\s*"\{\}/)([^"]*)(",\s*env!\("CARGO_MANIFEST_DIR"\))')
RUNTIME_JOIN = re.compile(r'((?:Path::new|PathBuf::from)\(env!\("CARGO_MANIFEST_DIR"\)\)\s*\.join\(")([^"]*)("\))')
PATH_ATTR = re.compile(r'(#\[path\s*=\s*)"(\.{1,2}/[^"]+)"')


def load(project):
    with open(os.path.join(HERE, "projects.json")) as file:
        projects = json.load(file)
    if project not in projects or project == "_":
        raise SystemExit(f"unknown project {project}; known: {', '.join(k for k in projects if k != '_')}")
    return projects[project]


def git(repo, *args):
    return subprocess.run(["git", "-C", repo, *args], capture_output=True, check=True).stdout


def files(repo, rev, prefix):
    listed = git(repo, "ls-tree", "-r", "--name-only", rev, prefix + "/").decode()
    return [line for line in listed.split("\n") if line]


def show(repo, rev, path):
    # A partial clone fetches blobs on demand, and a fetch can fail now and then: try again.
    for _ in range(5):
        done = subprocess.run(["git", "-C", repo, "show", f"{rev}:{path}"], capture_output=True)
        if done.returncode == 0:
            return done.stdout
    raise SystemExit(f"cannot read {rev}:{path}: {done.stderr.decode()}")


def pinned(repo, rev, dependency):
    """The `rev = "…"` of the line of `dependency` in the root Cargo.toml of `repo` at `rev`."""
    manifest = show(repo, rev, "Cargo.toml").decode()
    found = re.search(rf'(?m)^{re.escape(dependency)}\s*=.*?\brev\s*=\s*"([0-9a-f]{{7,40}})"', manifest)
    if not found:
        raise SystemExit(f'no revision for {dependency}: looked for `{dependency} = {{ … rev = "…" }}` in Cargo.toml at {rev}')
    return found.group(1)


def crate_version(repo, rev, path):
    """The version in the Cargo.toml of the crate at `path`, or its workspace's for `version.workspace`;
    None for a folder without one."""
    if not exists(repo, rev, f"{path}/Cargo.toml"):
        return None
    manifest = show(repo, rev, f"{path}/Cargo.toml").decode()
    package = manifest.split("[package]", 1)[-1].split("\n[", 1)[0]
    found = re.search(r'(?m)^version\s*=\s*"([^"]+)"', package)
    if found:
        return found.group(1)
    if re.search(r"(?m)^version(\.workspace\s*=\s*true|\s*=\s*\{\s*workspace\s*=\s*true)", package):
        root = show(repo, rev, "Cargo.toml").decode()
        section = root.split("[workspace.package]", 1)[-1].split("\n[", 1)[0]
        found = re.search(r'(?m)^version\s*=\s*"([^"]+)"', section)
        if found:
            return found.group(1)
    raise SystemExit(f"no version in {path}/Cargo.toml at {rev}")


def destination(source, rest):
    """Where <source path>/<rest> lands in our crate, and whether it is test code; None to skip."""
    # A module may sit inside another (third_party::hayro): a folder in src/, a prefix in tests/.
    folder, prefix = source["module"].replace("::", "/"), source["module"].replace("::", "_")
    if rest.startswith("src/"):
        dest = f"src/{folder}/" + rest[len("src/"):]
        if dest == f"src/{folder}/lib.rs":
            dest = f"src/{folder}/mod.rs"
        return dest, False
    if rest == "README.md" and source.get("readme"):
        # Documentation, not a test: it comes with tests off too.
        return f"src/{folder}/README.md", False
    if not source.get("tests", True):
        return None
    if rest.startswith("tests/it/"):
        return f"tests/{prefix}_it/" + rest[len("tests/it/"):], True
    if rest.startswith("tests/common/"):
        return f"tests/{prefix}_common/" + rest[len("tests/common/"):], True
    if rest.startswith("tests/") and source.get("test_data") == "in_place" and not (rest.endswith(".rs") and rest.count("/") == 1):
        # Read by a path relative to tests/, such as tests/golden/: it stays where it was.
        return rest, True
    if rest.startswith("tests/"):
        return f"tests/{prefix}_" + rest[len("tests/"):], True
    if rest == "build.rs" and source.get("build_rs"):
        # The source's build script becomes the crate's: one source per project may have it.
        return "build.rs", False
    return None


def place(sources, path):
    """Where a file of their repository lands in ours: inside a source, or under assets/."""
    for source in sources:
        if path.startswith(source["path"] + "/"):
            found = destination(source, path[len(source["path"]) + 1:])
            if found:
                return found[0], False
    return "assets/" + path, True


def exists(repo, rev, path):
    return subprocess.run(["git", "-C", repo, "cat-file", "-e", f"{rev}:{path}"], capture_output=True).returncode == 0


TOKEN = re.compile(r'\s*(?:([A-Za-z_][\w]*)|("(?:[^"\\]|\\.)*")|([(),=]))')


def parse_cfg(text, at):
    """One cfg predicate from `at`: (tree, end). A tree is ("all"|"any", [trees]), ("not", tree),
    or ("leaf", text) for `name` and `name = "value"`."""
    m = TOKEN.match(text, at)
    name, at = m.group(1), m.end()
    nxt = TOKEN.match(text, at)
    if name in ("all", "any", "not") and nxt and nxt.group(3) == "(":
        at, parts = nxt.end(), []
        while True:
            close = TOKEN.match(text, at)
            if close and close.group(3) == ")":
                at = close.end()
                break
            part, at = parse_cfg(text, at)
            parts.append(part)
            comma = TOKEN.match(text, at)
            if comma and comma.group(3) == ",":
                at = comma.end()
        return ((name, parts) if name != "not" else ("not", parts[0])), at
    if nxt and nxt.group(3) == "=":
        value = TOKEN.match(text, nxt.end())
        return ("leaf", f"{name} = {value.group(2)}"), value.end()
    return ("leaf", name), at


def fold(tree):
    """True, False, or a predicate's text: `all()` and `any()` folded away."""
    kind = tree[0]
    if kind == "leaf":
        return tree[1]
    if kind == "not":
        inner = fold(tree[1])
        return (not inner) if isinstance(inner, bool) else f"not({inner})"
    unit, zero = (True, False) if kind == "all" else (False, True)
    rest = []
    for part in tree[1]:
        value = fold(part)
        if value is zero:
            return zero
        if value is not unit:
            rest.append(value)
    if not rest:
        return unit
    return rest[0] if len(rest) == 1 else f"{kind}({', '.join(rest)})"


def test_after_other_predicates(text):
    """`test` as a later predicate of a cfg condition becomes `any()`: never true."""
    out, at = [], 0
    pattern = re.compile(r"#!?\[cfg(?:_attr)?\(")
    while True:
        m = pattern.search(text, at)
        if not m:
            out.append(text[at:])
            return "".join(out)
        _, end = parse_cfg(text, m.end())
        out.append(text[at:m.end()])
        out.append(re.sub(r"(?<=,)(\s*)test(?=\s*[,)])", r"\1any()", text[m.end():end]))
        at = end


def simplify_cfgs(text):
    """Folds the `all()`/`any()` the feature rules leave in cfg conditions, which would be
    conditions that are not one: `#[cfg(<true>)]` goes, `cfg_attr(<true>, a)` becomes `#[a]`."""
    out, at = [], 0
    pattern = re.compile(r"#(!?)\[cfg(_attr)?\(|\bcfg!\(")
    while True:
        m = pattern.search(text, at)
        if not m:
            out.append(text[at:])
            return "".join(out)
        tree, end = parse_cfg(text, m.end())
        if "all()" not in text[m.end():end] and "any()" not in text[m.end():end]:
            out.append(text[at:end])
            at = end
            continue
        value = fold(tree)
        out.append(text[at:m.start()])
        if m.group(0).startswith("cfg!"):
            out.append(("true" if value else "false") if isinstance(value, bool) else f"cfg!({value})")
            at = TOKEN.match(text, end).end()
        elif m.group(2):  # cfg_attr(pred, attrs)]
            comma = TOKEN.match(text, end)
            close = text.index(")]", comma.end())
            attrs = text[comma.end():close].strip()
            if value is True:
                out.append(f"#{m.group(1)}[{attrs}]")
            elif value is not False:
                out.append(f"#{m.group(1)}[cfg_attr({value}, {attrs})]")
            at = close + 2
            if value is False:
                at = len(text) - len(text[at:].lstrip())
        else:
            close = TOKEN.match(text, end)  # the `)` before `]`
            after = close.end() + 1
            if value is True:
                after = len(text) - len(text[after:].lstrip())
            else:
                out.append(f"#{m.group(1)}[cfg({'any()' if value is False else value})]")
            at = after


def doc_examples(text, source, sources, lib):
    """Code blocks in doc comments are tests of their own, built against the crate from outside:
    the crate names in them become `<lib>::<module>`, as in tests/. They are set aside under a
    placeholder so the rules for src/ leave them alone; returns the text and the lines to put back."""
    lines, kept, fence, block = text.split("\n"), [], None, False
    for i, line in enumerate(lines):
        # Line comments (`///`, `//!`), or the lines of a block one (`/*!`, `/**` up to `*/`).
        if block:
            doc = re.match(r"^(\s*\*?\s?)(.*)$", line)
            block = "*/" not in line
        elif re.match(r"^\s*/\*[*!]", line):
            block = "*/" not in line
            fence = None
            continue
        else:
            doc = re.match(r"^(\s*(?:///|//!)\s?)(.*)$", line)
        if not doc:
            fence = None
            continue
        opener = re.match(r"^(`{3,})(.*)$", doc.group(2).strip())
        if opener and fence is None:
            fence = opener.group(1)
            if source.get("unit_tests") is False and opener.group(2).strip() in ("", "rust", "no_run", "should_panic", "compile_fail"):
                # Never run where it came from either.
                lines[i] = doc.group(1) + opener.group(1) + "ignore"
            continue
        if opener and doc.group(2).strip() == fence:
            fence = None
            continue
        if fence is not None:
            for other in sources:
                lines[i] = re.sub(rf"(?<![\w\"'/:-]){other['ident']}(?=\s*::|\s*;|\s*,|\s*}}|\s+as\b)", f"{lib}::{other['module']}", lines[i])
            kept.append(lines[i])
            lines[i] = f"\x00{len(kept) - 1}\x00"
    return "\n".join(lines), kept


def doc_examples_in_markdown(text, sources, lib):
    """A README that the docs include: in its code blocks, crate names become `<lib>::<module>`."""
    lines, fence = text.split("\n"), None
    for i, line in enumerate(lines):
        opener = re.match(r"^\s*(`{3,})", line)
        if opener and fence is None:
            fence = opener.group(1)
        elif opener and line.strip() == fence:
            fence = None
        elif fence is not None:
            for other in sources:
                lines[i] = re.sub(rf"(?<![\w\"'/:-]){other['ident']}(?=\s*::|\s*;|\s*,|\s*}}|\s+as\b)", f"{lib}::{other['module']}", lines[i])
    return "\n".join(lines), None


def rewrite(text, source, sources, lib, in_tests, repo_path, dest, assets, present, listing=lambda prefix: []):
    module = source["module"]
    for rule in source.get("replace_first", []):
        # Before every other rule: a file the source reads that should not come along (a logo).
        text = re.sub(rule["from"], rule["to"], text)
    text, examples = doc_examples(text, source, sources, lib)
    # `extern crate self as <its name>;` lets a crate name itself; in a module its name already
    # becomes `crate::<module>`, and the line would not parse.
    text = re.sub(rf"(?m)^(?:[ \t]*#\[[^\n]*\][ \t]*\n)*[ \t]*extern crate self as {source['ident']};[ \t]*\n", "", text)
    if not in_tests:
        # A unit test that runs itself again names itself from the crate's root (`--exact a::b`,
        # or with other flags of the test harness between, `--exact --ignored a::b`): the root
        # is now a module of ours.
        text = re.sub(r'("--exact",\s*(?:"--[a-z-]+",\s*)*")(?=[A-Za-z_]\w*::)', rf"\g<1>{module}::", text)
        # The crate's own root is now its module.
        text = re.sub(r"\bcrate::", f"crate::{module}::", text)
        text = re.sub(r"(?<![\w:])crate\s*(?=[,}])", f"crate::{module}", text)
    for other in sources:
        target = f"{lib}::{other['module']}" if in_tests else f"crate::{other['module']}"
        if other.get("precise"):
            # A name that is also a word (hayro, lopdf): only where it is a path or a `use`.
            text = re.sub(rf"(?<![\w\"'/:-]){other['ident']}(?=\s*::|\s*;|\s*,|\s*}}|\s+as\b)", target, text)
        else:
            text = re.sub(rf"\b{other['ident']}\b", target, text)
    for name, value in source.get("features", {}).items():
        # Only `feature = …`, never `target_feature = …` of the same name ("atomics").
        spelled = rf'(?<!\w)feature\s*=\s*"{re.escape(name)}"'
        if value is True:
            # An attribute that only asked for the feature goes; inside a longer condition it holds.
            text = re.sub(rf"#\[cfg\(\s*{spelled}\s*\)\]\s*", "", text)
            text = re.sub(spelled, "all()", text)
        elif value is False:
            text = re.sub(spelled, "any()", text)
        else:
            text = re.sub(spelled, f'feature = "{value}"', text)

    def include(match):
        theirs = posixpath.normpath(posixpath.join(posixpath.dirname(repo_path), match.group(2)))
        ours, is_asset = place(sources, theirs)
        if is_asset:
            if not present(theirs):
                # Behind a feature that is off, a file of the upstream repository they vendored.
                print(f"left as it was, not in their repository: {theirs} ({repo_path})")
                return match.group(0)
            assets.add(theirs)
        return match.group(1) + '"' + posixpath.relpath(ours, posixpath.dirname(dest)) + '"'

    if dest == f"src/{source['module'].replace('::', '/')}/mod.rs":
        # What only a crate root may say: as a module these would warn, and the README is theirs.
        text = CRATE_ONLY.sub("", text)
    text = INCLUDE.sub(include, text)

    def module_path(match):
        # `#[path]` to a file of another source (engine's tests read aep's helpers): where it lands.
        theirs = posixpath.normpath(posixpath.join(posixpath.dirname(repo_path), match.group(2)))
        ours, is_asset = place(sources, theirs)
        if is_asset:
            return match.group(0)
        return match.group(1) + '"' + posixpath.relpath(ours, posixpath.dirname(dest)) + '"'

    text = PATH_ATTR.sub(module_path, text)

    def manifest(match):
        # A path from the source's manifest directory, at run time: from our crate's, the same way.
        theirs = posixpath.normpath(posixpath.join(source["path"], match.group(2)))
        ours, is_asset = place(sources, theirs)
        if is_asset:
            if not present(theirs):
                return match.group(0)
            assets.add(theirs)
        return match.group(1) + '"/' + ours + '"'

    text = MANIFEST.sub(manifest, text)
    if "_version" in source:
        text = text.replace('env!("CARGO_PKG_VERSION")', f'"{source["_version"]}"')

    def runtime(match):
        # `format!("{}/<path>…", env!("CARGO_MANIFEST_DIR"))` and `Path::new(env!(…)).join("<path>")`:
        # a file or folder of their repository read at run time, where it lands in ours.
        prefix, rel, rest = match.group(1), match.group(2), match.group(3)
        literal = rel.split("{")[0]
        if not literal.strip("/"):
            return match.group(0)
        theirs = posixpath.normpath(posixpath.join(source["path"], literal))
        if theirs == "." or theirs.startswith("..") or any((s["path"] + "/").startswith(theirs + "/") for s in sources):
            # Their repository's root, or a folder of crates (`../..`): what is there is no data.
            return match.group(0)
        listed = listing(theirs)
        if listed:
            # A folder: where its files land; outside the sources, all of it is copied.
            ours, is_asset = place(sources, theirs + "/x")
            ours = ours[: -len("/x")]
            if is_asset:
                assets.update(listed)
        elif present(theirs):
            ours, is_asset = place(sources, theirs)
            if is_asset:
                assets.add(theirs)
        else:
            # Not in their repository (`../../target/…`): left as it was.
            return match.group(0)
        if literal.endswith("/"):
            ours += "/"
        return prefix + ours + rel[len(literal):] + rest

    if source.get("unit_tests") is not False or in_tests:
        # Only where the source's tests run: a test that is compiled out reads nothing.
        text = RUNTIME_FORMAT.sub(runtime, text)
        text = RUNTIME_JOIN.sub(runtime, text)
    if source.get("unit_tests") is False:
        # Their own unit tests, which the project never ran (a vendored crate outside its
        # workspace), want dev-dependencies of their own: compiled out, like a feature that is off.
        text = re.sub(r"\b(cfg|cfg_attr|not|any|all)\(\s*test\s*(?=[,)])", r"\1(any()", text)
        # `test` after another predicate, as in `#[cfg(any(feature = "x", test))]`: in the condition
        # only, never in the attributes a `cfg_attr` applies.
        text = test_after_other_predicates(text)
        text = re.sub(r"(?m)^(\s*)#\[(?:tokio::)?test\]", r"\1#[cfg(any())]", text)
    text = simplify_cfgs(text)
    if in_tests and dest.count("/") == 1:
        # A test's helpers in tests/common/ now sit in a folder of the module's own.
        prefix = source["module"].replace("::", "_")
        text = re.sub(r"(?m)^mod common;", f'#[path = "{prefix}_common/mod.rs"]\nmod common;', text)
    for rule in source.get("replace", []):
        text = re.sub(rule["from"], rule["to"], text)
    return re.sub("\x00(\\d+)\x00", lambda m: examples[int(m.group(1))], text)


def inception_allowed(text, module):
    """`pub mod aaf;` at the root of craft-aaf is `craft::aaf::aaf` in ours, a module named as the one
    around it that only the conversion made: clippy's module_inception is allowed on that one line."""
    name = module.split("::")[-1]
    return re.sub(
        rf"(?m)^(pub(?:\([^)]*\))? mod {re.escape(name)};)$",
        f"// RavenRS (convert.py): `{module}::{name}` is the crate's module `{name}` under the module the conversion made.\n"
        "#[allow(clippy::module_inception)]\n\\1",
        text,
    )


OUT_OF_LINE_MOD = re.compile(r'(?m)^((?:[ \t]*#\[[^\n]*\]\n)*)[ \t]*(?:pub(?:\([^)]*\))?\s+)?mod\s+(\w+)\s*;\n')


def drop_modules_never_compiled(path):
    """Takes out `#[cfg(any())] mod x;` when x's file is not in our crate: a test module of a
    source whose tests did not come. It never compiles, but rustfmt still opens the file."""
    with open(path) as file:
        text = file.read()
    here = os.path.dirname(path)
    stem = os.path.splitext(os.path.basename(path))[0]
    folder = here if stem in ("mod", "lib", "main") else os.path.join(here, stem)

    def drop(match):
        attrs, name = match.group(1), match.group(2)
        if "#[cfg(any())]" not in attrs:
            return match.group(0)
        given = re.search(r'#\[path\s*=\s*"([^"]+)"\]', attrs)
        places = [os.path.join(here, given.group(1))] if given else [os.path.join(folder, f"{name}.rs"), os.path.join(folder, name, "mod.rs")]
        return match.group(0) if any(os.path.exists(p) for p in places) else ""

    changed = OUT_OF_LINE_MOD.sub(drop, text)
    if changed != text:
        with open(path, "w") as file:
            file.write(changed)


def main():
    args = sys.argv[1:]
    others = {}
    while "--with" in args:
        i = args.index("--with")
        name, _, place_rev = args[i + 1].partition("=")
        checkout, _, other_rev = place_rev.rpartition("@") if "@" in place_rev else (place_rev, "", "")
        others[name] = (checkout, other_rev)
        del args[i:i + 2]
    if len(args) != 4:
        raise SystemExit(__doc__)
    project, main_repo, main_rev, out = args
    config = load(project)
    sources, lib = config["sources"], config["lib"]
    missing = sorted({s["repo"] for s in sources if "repo" in s} - set(others))
    if missing:
        raise SystemExit(f"{project} reads {', '.join(missing)} too: give --with <repo>=<checkout>@<revision>")
    # Each asset is read from the repository whose source included it (craft-libs or the project's).
    written, assets, revisions = 0, {}, set()
    for source in sources:
        repo, rev = others[source["repo"]] if "repo" in source else (main_repo, main_rev)
        if "rev_from" in source:
            rev = pinned(main_repo, main_rev, source["rev_from"])
        if not rev:
            raise SystemExit(f"{source['path']} of {source['repo']} has no revision: give --with {source['repo']}=<checkout>@<revision>, or rev_from")
        if "repo" in source:
            revisions.add((source["repo"], rev))
        # `env!("CARGO_PKG_VERSION")` named the crate's version; in ours it would name ours.
        version = crate_version(repo, rev, source["path"])
        if version:
            source["_version"] = version
        listed = files(repo, rev, source["path"])
        if "only" in source:
            listed = [p for p in listed if p[len(source["path"]) + 1:] in source["only"]]
        exported = sorted({name for path in listed if path.endswith(".rs") and "/src/" in path for name in MACRO.findall(show(repo, rev, path).decode())})
        for path in listed:
            found = destination(source, path[len(source["path"]) + 1:])
            if not found:
                continue
            dest, in_tests = found
            data = show(repo, rev, path)
            if dest.endswith("/README.md"):
                # Its examples run as doctests of our crate: the crate names in them are converted.
                data, _ = doc_examples_in_markdown(data.decode(), sources, lib)
                data = data.encode()
            elif path.endswith(".rs"):
                found_assets = set()
                data = rewrite(data.decode(), source, sources, lib, in_tests, path, dest, found_assets, lambda p: exists(repo, rev, p), lambda p: files(repo, rev, p)).encode()
                assets.update({asset: (repo, rev) for asset in found_assets})
            if dest == f"src/{source['module'].replace('::', '/')}/mod.rs":
                data = inception_allowed(data.decode(), source["module"]).encode()
            if exported and dest == f"src/{source['module'].replace('::', '/')}/mod.rs":
                # #[macro_export] puts a macro at the root of our crate; the crate had it at its own.
                again = "// RavenRS (convert.py): the macros the crate exported, where it had them.\n#[doc(hidden)]\npub use crate::{" + ", ".join(exported) + "};\n"
                text = data.decode()
                tests = re.search(r"^#\[cfg\(test\)\]\s*\nmod tests\b", text, re.M)
                # Before the tests module, if there is one: items after it are a lint of their own.
                data = (text[:tests.start()] + again + "\n" + text[tests.start():] if tests else text + "\n" + again).encode()
            full = os.path.join(out, dest)
            os.makedirs(os.path.dirname(full), exist_ok=True)
            with open(full, "wb") as file:
                file.write(data)
            written += 1
    for path, (repo, rev) in sorted(assets.items()):
        full = os.path.join(out, "assets", path)
        os.makedirs(os.path.dirname(full), exist_ok=True)
        with open(full, "wb") as file:
            file.write(show(repo, rev, path))
    rs = [os.path.join(r, x) for r, _, xs in os.walk(out) for x in xs if x.endswith(".rs")]
    for path in rs:
        drop_modules_never_compiled(path)
    style = os.path.join(ROOT, config["crate"], "rustfmt.toml")
    for chunk in range(0, len(rs), 200):
        subprocess.run(["rustfmt", "--edition", "2024", "--config-path", style, *rs[chunk:chunk + 200]], capture_output=True)
    extra = "".join(f" and {name} {rev}" for name, rev in sorted(revisions))
    print(f"{written} files and {len(assets)} assets from {project} {main_rev}{extra}")


if __name__ == "__main__":
    main()
