"""Which packages compile in files from outside their own folder (#1329).

A change to such a file changes the package, though nothing in its folder moved: without this, a
change to the feature center broke the tests of ravenrs-mcp and no check ran them. Read by
scripts/changed-packages.py (the packages of the root) and scripts/camadas.py (the layers), and kept
true by scripts/changed_packages_test.py, which looks for every include_str! and include_bytes!.
"""
import fnmatch

# Package folder: what it embeds, from the root of the repository. `*` stays inside one folder, and
# a path that ends in "/" is everything under it.
EMBEDS = {
    # Its build.rs also embeds the sources of every crate and example. They are left out: a change in
    # a widget would run the server's tests each time, and those only ask that the sources parse.
    "crates/ravenrs-mcp": (
        "tools/raven-feature-center/recursos.json",
        "tools/raven-feature-center/src/",
        "README.md",
        "docs/*.md",
        "docs/design-system/*.md",
        "docs/design-system/tokens.json",
        ".claude/skills/*/SKILL.md",
        "plugins/*/skills/*/SKILL.md",
        "plugins/ravenrs/.mcp.json",
        "tools/*/claude-pane/skills/*/SKILL.md",
        "tools/*/tool.json",
    ),
    # The templates of a new project are these examples as they are.
    "crates/cargo-ravenrs": (
        "Cargo.toml",
        "rust-toolchain.toml",
        "examples/hello-world/",
        "examples/tasks-sqlite/",
        "examples/tutorial-tasks/",
        "tools/raven-report-designer/Cargo.toml",
        "tools/raven-report-designer/src/lib.rs",
        "tools/raven-report-designer/tests/e2e/",
        "plugins/ravenrs/.mcp.json",
        "plugins/ravenrs/skills/ravenrs/SKILL.md",
    ),
    # The code of the skill runs as its doctests.
    "crates/ravenrs": ("plugins/ravenrs/skills/ravenrs/SKILL.md",),
    "crates/ravenrs-app-testkit": ("docs/APP-PARITY.md",),
    # The test of the icons reads the font and the list of names.
    "crates/ravenrs-render": (
        "crates/ravenrs-text/fonts/RavenIcons.ttf",
        "crates/ravenrs-widgets-base/src/icon_set.rs",
    ),
}

# Packages that embed files from outside and are not above, with what checks them instead.
ELSEWHERE = {
    "crates/ravenrs-nfe": "the files are of ravenrs-dfe, in the same layer, which is tested whole",
    "crates/ravenrs-project": "the root Cargo.toml is copied into every layer, so its change runs them all",
    "examples/component-gallery": "a constant of a script, checked by cargo xtask release",
    "tools/raven-component-book": "cargo xtask pr has rules of its own for it (#1000, #1178)",
    "tools/raven-pennyworth/crates/rpw-plugin-format-toml": "the documents are in its own workspace",
    "tools/raven-test-studio": "the manifests of other products, checked by cargo xtask release",
}


def embeds(file, pattern):
    if pattern.endswith("/"):
        return file.startswith(pattern)
    parts, wanted = file.split("/"), pattern.split("/")
    return len(parts) == len(wanted) and all(fnmatch.fnmatchcase(p, w) for p, w in zip(parts, wanted))


def embedders(files, table=None):
    """The folders of the packages that embed any of `files`."""
    table = EMBEDS if table is None else table
    return {folder for folder, patterns in table.items() if any(embeds(f, p) for f in files for p in patterns)}
