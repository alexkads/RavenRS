#!/usr/bin/env python3
"""Tests of how scripts/changed-packages.py reads Cargo.toml and Cargo.lock: what it skips is what
the quick check does not run, so a mistake here hides a broken package. cargo xtask pr runs it."""
import importlib.util
import os
import pathlib
import re
import subprocess
import unittest

spec = importlib.util.spec_from_file_location(
    "changed_packages", pathlib.Path(__file__).with_name("changed-packages.py")
)
cp = importlib.util.module_from_spec(spec)
spec.loader.exec_module(cp)
import embedded_files as ef  # noqa: E402  (changed-packages.py puts scripts/ in the path)

MANIFEST = """[workspace]
resolver = "3"
members = ["crates/*", "examples/*"]

[workspace.package]
version = "1.0.0"
edition = "2024"

[workspace.dependencies]
ravenrs = { version = "1.0.0", path = "crates/ravenrs" }
serde = { version = "1", features = ["derive"] }
wgpu = "27"
ignored = { version = "1", features = [
    "a",
    "b",
] }

[workspace.lints.clippy]
all = "warn"

[profile.dev]
debug = "line-tables-only"
"""

LOCK = """version = 4

[[package]]
name = "app"
version = "1.0.0"
dependencies = [
 "ravenrs",
 "serde",
]

[[package]]
name = "ravenrs"
version = "1.0.0"
dependencies = [
 "wgpu",
]

[[package]]
name = "serde"
version = "1.0.1"
source = "registry+https://github.com/rust-lang/crates.io-index"
checksum = "aaa"

[[package]]
name = "naga"
version = "27.0.0"
source = "registry+https://github.com/rust-lang/crates.io-index"
checksum = "bbb"

[[package]]
name = "wgpu"
version = "27.0.0"
source = "registry+https://github.com/rust-lang/crates.io-index"
checksum = "ccc"
dependencies = [
 "naga",
]
"""
MEMBERS = {"app", "ravenrs", "newcrate"}


class Manifest(unittest.TestCase):
    def test_nothing_changed(self):
        self.assertEqual(cp.manifest_changes(MANIFEST, MANIFEST), (set(), False, False))

    def test_version_bump_is_not_everything(self):
        new = MANIFEST.replace('version = "1.0.0"', 'version = "1.0.1"')
        self.assertEqual(cp.manifest_changes(MANIFEST, new), (set(), True, False))

    def test_new_member_is_not_everything(self):
        new = MANIFEST.replace('members = ["crates/*", "examples/*"]', 'members = ["crates/*", "examples/*", "x"]')
        self.assertEqual(cp.manifest_changes(MANIFEST, new), (set(), False, False))

    def test_changed_dependency_reaches_its_users(self):
        new = MANIFEST.replace('serde = { version = "1", features = ["derive"] }', 'serde = { version = "1", features = ["derive", "rc"] }')
        self.assertEqual(cp.manifest_changes(MANIFEST, new)[0], {"serde"})

    def test_new_dependency_and_multiline_value(self):
        new = MANIFEST.replace('    "b",\n', '    "b",\n    "c",\n').replace('wgpu = "27"', 'wgpu = "27"\nnewdep = "2"')
        self.assertEqual(cp.manifest_changes(MANIFEST, new)[0], {"ignored", "newdep"})

    def test_internal_path_change_reaches_users(self):
        new = MANIFEST.replace('path = "crates/ravenrs"', 'path = "crates/ravenrs2"')
        self.assertEqual(cp.manifest_changes(MANIFEST, new)[0], {"ravenrs"})

    def test_profile_lints_and_edition_are_everything(self):
        for old, new in [
            ('debug = "line-tables-only"', 'debug = true'),
            ('all = "warn"', 'all = "deny"'),
            ('edition = "2024"', 'edition = "2021"'),
            ('resolver = "3"', 'resolver = "2"'),
        ]:
            with self.subTest(new), self.assertRaises(cp.Everything):
                cp.manifest_changes(MANIFEST, MANIFEST.replace(old, new))

    def test_new_section_is_everything(self):
        with self.assertRaises(cp.Everything):
            cp.manifest_changes(MANIFEST, MANIFEST + '\n[patch.crates-io]\nwgpu = { path = "../wgpu" }\n')

    def test_lint_configuration(self):
        new = MANIFEST + '\n[workspace.metadata.ravenrs-lint]\nrules = ["x"]\n'
        self.assertEqual(cp.manifest_changes(MANIFEST, new), (set(), False, True))


class Lock(unittest.TestCase):
    def test_nothing_changed(self):
        self.assertEqual(cp.lock_changes(LOCK, LOCK, MEMBERS), set())

    def test_deep_external_change_reaches_members_through_externals_only(self):
        new = LOCK.replace('version = "27.0.0"\nsource = "registry+https://github.com/rust-lang/crates.io-index"\nchecksum = "bbb"',
                           'version = "27.0.1"\nsource = "registry+https://github.com/rust-lang/crates.io-index"\nchecksum = "bbc"')
        # naga -> wgpu -> ravenrs; app comes in later as a dependent of ravenrs.
        self.assertEqual(cp.lock_changes(LOCK, new, MEMBERS), {"ravenrs"})

    def test_direct_external_change(self):
        new = LOCK.replace('version = "1.0.1"', 'version = "1.0.2"').replace('"aaa"', '"aab"')
        self.assertEqual(cp.lock_changes(LOCK, new, MEMBERS), {"app"})

    def test_member_version_bump_is_nothing(self):
        new = LOCK.replace('name = "app"\nversion = "1.0.0"', 'name = "app"\nversion = "1.0.1"')
        self.assertEqual(cp.lock_changes(LOCK, new, MEMBERS), set())

    def test_new_member(self):
        new = LOCK + '\n[[package]]\nname = "newcrate"\nversion = "1.0.0"\ndependencies = [\n "serde",\n]\n'
        self.assertEqual(cp.lock_changes(LOCK, new, MEMBERS), {"newcrate"})

    def test_member_with_a_new_dependency(self):
        new = LOCK.replace(' "ravenrs",\n "serde",\n', ' "ravenrs",\n "serde",\n "wgpu",\n')
        self.assertEqual(cp.lock_changes(LOCK, new, MEMBERS), {"app"})


# app depends on ai (heavy) and on ravenrs; gallery depends only on ravenrs; ai depends on ravenrs.
DEPENDENCIES = {"ravenrs": set(), "ai": {"ravenrs"}, "app": {"ai", "ravenrs"}, "gallery": {"ravenrs"}}
DEPENDENTS = {"ravenrs": {"ai", "app", "gallery"}, "ai": {"app"}, "app": set(), "gallery": set()}


class Tested(unittest.TestCase):
    def select(self, *touched):
        return cp.select_tested(set(touched), DEPENDENTS, DEPENDENCIES, heavy=("ai",))

    def test_a_dependent_that_pulls_in_an_untouched_heavy_crate_waits_for_full(self):
        # A change in app's other dependency does not reach ai, so ai is built for nothing.
        deps = {**DEPENDENCIES, "lib": set(), "app": {"ai", "lib"}}
        dependents = {**DEPENDENTS, "lib": {"app"}}
        tested, deferred = cp.select_tested({"lib"}, dependents, deps, heavy=("ai",))
        self.assertEqual(tested, {"lib"})
        self.assertEqual(deferred, {"app"})

    def test_a_change_that_reaches_the_heavy_crate_tests_everything(self):
        # ravenrs is under ai: the change reaches it, so app runs its tests in the quick check.
        tested, deferred = self.select("ravenrs")
        self.assertEqual(tested, {"ravenrs", "ai", "app", "gallery"})
        self.assertEqual(deferred, set())

    def test_the_package_itself_is_always_tested(self):
        tested, deferred = self.select("app")
        self.assertEqual(tested, {"app"})
        self.assertEqual(deferred, set())

    def test_the_heavy_crate_changing_tests_its_dependents(self):
        tested, deferred = self.select("ai")
        self.assertEqual(tested, {"ai", "app"})
        self.assertEqual(deferred, set())


class Embedded(unittest.TestCase):
    """Files a package compiles in from outside its folder (#1329)."""

    def test_the_showcase_reaches_the_server_that_embeds_it(self):
        self.assertEqual(ef.embedders({"tools/raven-feature-center/recursos.json"}), {"crates/ravenrs-mcp"})
        self.assertIn("crates/ravenrs-mcp", ef.embedders({"tools/raven-feature-center/src/framework/telas.rs"}))
        self.assertEqual(
            ef.embedders({"plugins/ravenrs/skills/ravenrs/SKILL.md"}),
            {"crates/ravenrs-mcp", "crates/cargo-ravenrs", "crates/ravenrs"},
        )

    def test_a_widget_or_a_file_nobody_embeds_reaches_no_one(self):
        self.assertEqual(
            ef.embedders(
                {
                    "crates/ravenrs-widgets-base/src/inputs.rs",
                    "docs/design-system/export/project/README.md",
                    "tools/raven-feature-center/tests/suite/tour.rs",
                    "CHANGELOG.md",
                }
            ),
            set(),
        )

    def test_a_star_stays_inside_a_folder(self):
        self.assertTrue(ef.embeds("docs/QUALITY.md", "docs/*.md"))
        self.assertFalse(ef.embeds("docs/design-system/README.md", "docs/*.md"))
        self.assertTrue(ef.embeds("a/b/c.rs", "a/"))
        self.assertFalse(ef.embeds("ab/c.rs", "a/"))

    def test_every_file_embedded_from_outside_is_known(self):
        """A new include_str! of a file from another folder goes in scripts/embedded_files.py."""
        literal = re.compile(
            r'include_(?:str|bytes)!\(\s*(?:concat!\(\s*env!\("CARGO_MANIFEST_DIR"\),\s*)?"([^"]+)"'
        )
        listed = subprocess.run(
            ["git", "grep", "-lE", r"include_(str|bytes)!", "--", "*.rs"],
            cwd=cp.root, capture_output=True, text=True, check=True,
        )
        unknown, embedding = set(), set()
        for file in listed.stdout.split("\n"):
            path = cp.root / file
            if not file or not path.is_file():
                continue
            text = path.read_text(encoding="utf-8", errors="ignore")
            package = next((p for p in path.parents if (p / "Cargo.toml").is_file()), cp.root)
            folder = package.relative_to(cp.root).as_posix()
            for found in literal.findall(text):
                base = package if found.startswith("/") else path.parent
                embedded = os.path.relpath(os.path.normpath(f"{base}/{found.lstrip('/')}"), cp.root)
                embedded = embedded.replace(os.sep, "/")
                if embedded.startswith(folder + "/"):
                    continue
                embedding.add(folder)
                covered = any(ef.embeds(embedded, p) for p in ef.EMBEDS.get(folder, ()))
                if not covered and folder not in ef.ELSEWHERE:
                    unknown.add(f"{file} embeds {embedded}")
        self.assertEqual(sorted(unknown), [], "add them to EMBEDS in scripts/embedded_files.py")
        self.assertEqual(sorted(set(ef.ELSEWHERE) - embedding), [], "no longer embed anything from outside")

    def test_the_packages_and_the_files_named_exist(self):
        for folder, patterns in ef.EMBEDS.items():
            self.assertTrue((cp.root / folder / "Cargo.toml").is_file(), folder)
            for pattern in patterns:
                self.assertTrue(any(cp.root.glob(pattern.rstrip("/"))), f"{folder}: nothing matches {pattern}")


if __name__ == "__main__":
    unittest.main()
