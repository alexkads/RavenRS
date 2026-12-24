#!/usr/bin/env python3
"""Tests of scripts/storytold/convert.py where a project pins one repository at several revisions
("rev_from", #1283): each source is read at its own. cargo xtask pr runs it."""
import contextlib
import importlib.util
import io
import os
import pathlib
import subprocess
import sys
import tempfile
import unittest

spec = importlib.util.spec_from_file_location("convert", pathlib.Path(__file__).with_name("convert.py"))
cv = importlib.util.module_from_spec(spec)
spec.loader.exec_module(cv)


def git(repo, *args):
    return subprocess.run(["git", "-C", repo, *args], capture_output=True, check=True, text=True).stdout.strip()


def commit(repo, files, message):
    for path, text in files.items():
        full = os.path.join(repo, path)
        os.makedirs(os.path.dirname(full), exist_ok=True)
        pathlib.Path(full).write_text(text)
    git(repo, "add", "-A")
    git(repo, "-c", "user.name=t", "-c", "user.email=t@t", "commit", "-qm", message)
    return git(repo, "rev-parse", "HEAD")


class RevFrom(unittest.TestCase):
    def setUp(self):
        self.dir = tempfile.mkdtemp()
        self.libs = os.path.join(self.dir, "libs")
        self.app = os.path.join(self.dir, "app")
        for repo in (self.libs, self.app):
            os.makedirs(repo)
            git(repo, "init", "-q")
        self.old = commit(self.libs, {"crates/a/src/lib.rs": "pub fn old() {}\n", "crates/b/src/lib.rs": "pub fn old() {}\n"}, "old")
        self.new = commit(self.libs, {"crates/a/src/lib.rs": "pub fn new() {}\n", "crates/b/src/lib.rs": "pub fn new() {}\n"}, "new")
        manifest = (
            "[workspace.dependencies]\n"
            f'craft-a = {{ version = "0.1.0", git = "https://example.invalid/libs", rev = "{self.old}" }}\n'
            f'craft-b = {{ git = "https://example.invalid/libs", rev = "{self.new}", default-features = false }}\n'
        )
        self.rev = commit(self.app, {"Cargo.toml": manifest, "crates/core/src/lib.rs": "pub fn core() {}\n"}, "app")
        self.out = os.path.join(self.dir, "out")

    def convert(self, sources):
        config = {"crate": "crates/none", "lib": "ravenrs_x", "sources": sources}
        saved_load, saved_argv = cv.load, sys.argv
        cv.load = lambda project: config
        sys.argv = ["convert.py", "x", self.app, self.rev, self.out, "--with", f"libs={self.libs}"]
        try:
            with contextlib.redirect_stdout(io.StringIO()) as said:
                cv.main()
            return said.getvalue()
        finally:
            cv.load, sys.argv = saved_load, saved_argv

    def read(self, path):
        return pathlib.Path(self.out, path).read_text()

    def test_each_source_is_read_at_the_revision_its_line_pins(self):
        said = self.convert([
            {"path": "crates/core", "module": "core", "ident": "app_core"},
            {"path": "crates/a", "module": "craft::a", "ident": "craft_a", "repo": "libs", "rev_from": "craft-a"},
            {"path": "crates/b", "module": "craft::b", "ident": "craft_b", "repo": "libs", "rev_from": "craft-b"},
        ])
        self.assertIn("fn old", self.read("src/craft/a/mod.rs"))
        self.assertIn("fn new", self.read("src/craft/b/mod.rs"))
        self.assertIn(self.old, said)
        self.assertIn(self.new, said)

    def test_a_dependency_with_no_line_says_which_line_it_looked_for(self):
        with self.assertRaises(SystemExit) as refused:
            self.convert([{"path": "crates/a", "module": "craft::a", "ident": "craft_a", "repo": "libs", "rev_from": "craft-z"}])
        self.assertIn("craft-z = {", str(refused.exception))

    def test_a_source_with_no_revision_at_all_is_refused(self):
        with self.assertRaises(SystemExit) as refused:
            self.convert([{"path": "crates/a", "module": "craft::a", "ident": "craft_a", "repo": "libs"}])
        self.assertIn("has no revision", str(refused.exception))


class Rules(unittest.TestCase):
    """The rules the EffectCraft profile brought, which hold for every project (#1283)."""

    def setUp(self):
        self.dir = tempfile.mkdtemp()
        self.repo = os.path.join(self.dir, "app")
        os.makedirs(self.repo)
        git(self.repo, "init", "-q")
        self.rev = commit(self.repo, {
            "crates/one/src/lib.rs": (
                "#![recursion_limit = \"256\"]\n"
                "#[cfg(test)]\nextern crate self as app_one;\n"
                "#[cfg(any(feature = \"x\", test))]\npub mod helper;\n"
                "#[cfg_attr(not(unix), test)]\nfn t() {}\n"
                "fn exact() { let _ = [\"--exact\", \"gpu::tests::a\"]; }\n"
                "fn ignored() { let _ = [\"--exact\", \"--ignored\", \"gpu::tests::b\"]; }\n"
                "#[cfg(test)]\nmod gone;\n"
                "#[cfg(test)]\n#[path = \"../tests/far.rs\"]\nmod far;\n"
                "#[doc = include_str!(\"../README.md\")]\npub struct ReadmeExamples;\n"
                "pub mod one;\n"
                "fn logo() { let _ = std::fs::read(\"logo.png\"); }\n"
                "fn version() -> &'static str { env!(\"CARGO_PKG_VERSION\") }\n"
            ),
            "crates/one/src/helper.rs": "pub fn h() {}\n",
            "crates/one/src/one.rs": "pub fn inner() {}\n",
            "crates/one/README.md": "# One\n\n```rust\napp_one::exact();\n```\n",
            "crates/one/Cargo.toml": "[package]\nname = \"app-one\"\nversion.workspace = true\n",
            "Cargo.toml": "[workspace]\nmembers = [\"crates/*\"]\n\n[workspace.package]\nversion = \"4.5.6\"\n",
            "crates/two/tests/fixtures/a.json": "{}\n",
            "crates/two/src/lib.rs": (
                "#[cfg(test)]\n#[path = \"../../one/src/helper.rs\"]\nmod shared;\n"
                "fn read() { let _ = format!(\"{}/tests/fixtures/{name}\", env!(\"CARGO_MANIFEST_DIR\")); }\n"
                "fn listed() { let _ = std::path::Path::new(env!(\"CARGO_MANIFEST_DIR\")).join(\"../../data\"); }\n"
                "fn root() { let _ = std::path::Path::new(env!(\"CARGO_MANIFEST_DIR\")).join(\"../..\"); }\n"
            ),
            "data/one.txt": "1\n",
            "data/deep/two.txt": "2\n",
        }, "app")
        self.out = os.path.join(self.dir, "out")

    def convert(self, one):
        config = {"crate": "crates/none", "lib": "ravenrs_x", "sources": [one, {"path": "crates/two", "module": "two", "ident": "app_two"}]}
        saved_load, saved_argv = cv.load, sys.argv
        cv.load = lambda project: config
        sys.argv = ["convert.py", "x", self.repo, self.rev, self.out]
        try:
            with contextlib.redirect_stdout(io.StringIO()):
                cv.main()
        finally:
            cv.load, sys.argv = saved_load, saved_argv
        return pathlib.Path(self.out, "src/one/mod.rs").read_text()

    def test_the_rules_for_a_crate_that_becomes_a_module(self):
        one = {"path": "crates/one", "module": "one", "ident": "app_one", "unit_tests": False, "tests": False, "readme": True, "features": {"x": False},
               "replace_first": [{"from": "\"logo\\.png\"", "to": "\"other.png\""}]}
        text = self.convert(one)
        self.assertNotIn("recursion_limit", text)
        self.assertNotIn("extern crate self", text)
        # `test` after another predicate is off with the unit tests, never in what cfg_attr applies.
        self.assertIn("#[cfg(any())]\npub mod helper;", text)
        self.assertIn("#[cfg_attr(not(unix), test)]", text)
        self.assertIn('"--exact", "one::gpu::tests::a"', text)
        self.assertIn('"--exact", "--ignored", "one::gpu::tests::b"', text)
        self.assertIn('"other.png"', text)
        # The README beside the module even with the tests off, its example named from our crate.
        self.assertIn('include_str!("README.md")', text)
        self.assertIn("ravenrs_x::one::exact();", pathlib.Path(self.out, "src/one/README.md").read_text())
        # `one::one` is the conversion's nesting: clippy's module_inception is allowed on that line.
        self.assertIn("#[allow(clippy::module_inception)]\npub mod one;", text)
        # A test module whose file did not come goes, with its attributes.
        self.assertNotIn("mod gone;", text)
        self.assertNotIn("mod far;", text)
        # The crate's own version, from its workspace: ours would be another.
        self.assertIn('fn version() -> &\'static str { "4.5.6" }', text)
        two = pathlib.Path(self.out, "src/two/mod.rs").read_text()
        self.assertIn('#[path = "../one/helper.rs"]', two)
        # Run-time paths, where the tests run: a folder of the source to where it lands, a folder
        # outside copied whole; the repository's root is no data, left as it was.
        self.assertIn('format!("{}/tests/two_fixtures/{name}"', two)
        self.assertIn('.join("assets/data")', two)
        self.assertTrue(pathlib.Path(self.out, "assets/data/deep/two.txt").is_file())
        self.assertIn('.join("../..")', two)
        self.assertFalse(pathlib.Path(self.out, "assets/crates").exists())


if __name__ == "__main__":
    unittest.main()
