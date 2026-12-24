#!/usr/bin/env python3
"""Checks the site's list of components, site/public/components/index.html, against the code.

    scripts/check-component-list.py               # checks everything; run after `cargo doc`
    scripts/check-component-list.py --list        # the list against the examples (#1401)
    scripts/check-component-list.py --components  # the same, and every component has its row
    scripts/check-component-list.py --self-test   # checks the checks, on made-up lists

`--list`, which every `cargo xtask` runs: scripts/gen-component-pages.py reads every row, no component
has two, each row has an example in examples/component-gallery/src/samples/, and each example a row.
`--components` adds that every public component is there, which only the pull request of the showcase
owes (#1085). With the docs, the API link of every row opens a page of theirs, and the lists of the
playground's interpreter are current.
"""
import os
import pathlib
import subprocess
import sys

# What the code counts as a public component, shared with scripts/feature-center-coverage.py.
from component_inventory import widget_components
from component_list import problems, read, root, rows


def without_api_page(listing, docs):
    """Each row whose API link opens no page of the docs in this folder."""
    links = {name: api for _, api, name, _ in rows(listing)}
    return [
        f"{name}: no API page; run cargo doc, or fix the link"
        for name, api in sorted(links.items())
        if not (docs / "ravenrs_widgets" / api).exists()
    ]


def live_lists():
    """What is out of date in the lists of the playground's interpreter, which has to know every
    component as it is."""
    generated = subprocess.run(
        [sys.executable, str(root / "scripts/gen-live.py"), "--check"], capture_output=True, text=True
    )
    return [generated.stderr.strip() or generated.stdout.strip()] if generated.returncode != 0 else []


def self_test():
    def listing(**addresses):
        return "\n".join(
            f'<li><a href="{address}/" data-api="struct.{name}.html">{name}</a><span class="sep"> - </span>'
            '<span class="desc">What it is</span></li>'
            for name, address in addresses.items()
        )

    def examples(*names):
        return "\n".join(f"// sample: {name}, 60\nfn example() -> impl View {{}}\n// end\n" for name in names)

    both, right = ["ImageGrid", "Ruler"], listing(ImageGrid="imagegrid", Ruler="ruler")
    # The gallery also shows the framework's window, which is not on the list.
    said = problems(both, right, examples("AppShell", *both))
    assert said == [], said
    said = problems(both, listing(ImageGrid="imagegrid"), examples(*both))
    assert len(said) == 1 and said[0].startswith("Ruler: a public component with no row"), said
    said = problems(both, right, examples("ImageGrid"))
    assert len(said) == 1 and said[0].startswith("Ruler: no example"), said
    assert "`// sample: Ruler, <height>`" in said[0], said
    said = problems(both, listing(ImageGrid="image-grid", Ruler="ruler"), examples(*both))
    assert len(said) == 1 and said[0].startswith("ImageGrid: the page generator does not read its row"), said
    assert '"imagegrid/"' in said[0], said
    said = problems(both, listing(ImageGrid="grid", Ruler="ruler"), examples(*both))
    assert len(said) == 1 and said[0].startswith("ImageGrid: its address in"), said
    said = problems(both, right + "\n" + listing(Ruler="ruler"), examples(*both))
    assert len(said) == 1 and said[0].startswith("Ruler: two rows"), said
    said = problems(both, right.replace("What it is", "What it is.", 1), examples(*both))
    assert len(said) == 1 and said[0].startswith("ImageGrid: its description"), said
    said = problems([], right, examples("Minimap", *both))
    assert len(said) == 1 and said[0].startswith("Minimap: an example with no row"), said
    said = without_api_page(right, root / "no docs here")
    assert said == [f"{name}: no API page; run cargo doc, or fix the link" for name in both], said
    print("check-component-list: self-test ok")


def main():
    if "--self-test" in sys.argv:
        self_test()
        return
    listing, source = read()
    components = set() if "--list" in sys.argv else {name for _, name in widget_components()}
    found = problems(components, listing, source)
    all_with = "an example"
    if not {"--list", "--components"} & set(sys.argv):
        target = pathlib.Path(os.environ.get("CARGO_TARGET_DIR", root / "target"))
        found += without_api_page(listing, pathlib.Path(os.environ.get("RAVENRS_API_DOCS_DIR", target / "doc")))
        found += live_lists()
        all_with = "an example and an API page"
    if found:
        print("\n".join(found), file=sys.stderr)
        sys.exit(1)
    print(f"{len({row[2] for row in rows(listing)})} components listed, all with {all_with}")


if __name__ == "__main__":
    main()
