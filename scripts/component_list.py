"""The site's list of components and the example of each one, for the scripts that read them:
scripts/gen-component-pages.py makes a page of every row, and scripts/check-component-list.py
checks that no component stays without its page.

- `read()`: the list, and the source of every example of the gallery.
- `rows(listing)`: what each row of the list says, as the page generator reads it.
- `samples(source)`: each example by the name of its component, with its height and its code.
- `problems(components, listing, source)`: what leaves a component without its page.
"""
import pathlib
import re

root = pathlib.Path(__file__).resolve().parent.parent

LIST = "site/public/components/index.html"
EXAMPLES = "examples/component-gallery/src/samples"

ROW = re.compile(
    r'<li><a href="(\w+)/" data-api="([^"]+)">(\w+)</a><span class="sep"> - </span><span class="desc">(.*?)</span></li>'
)
SAMPLE = re.compile(r"^// sample: (\w+), (\d+)\n(.*?)^// end$", re.M | re.S)

# Examples of the gallery that the list, which is of ravenrs-widgets, leaves out: the framework's
# window, and what lives in ravenrs-movie.
ELSEWHERE = {"AppShell", "MovieAssistant", "MoviePlayer"}


def read():
    """The list, and the source of every file of examples, one after the other."""
    files = sorted((root / EXAMPLES).glob("*.rs"))
    return (root / LIST).read_text(), "".join(path.read_text() for path in files)


def rows(listing):
    """(address, API page, name, description) of each row the page generator reads."""
    return ROW.findall(listing)


def samples(source):
    """name -> (height, code) of each example, between its `// sample:` and its `// end`."""
    return {name: (int(height), code.rstrip() + "\n") for name, height, code in SAMPLE.findall(source)}


def problems(components, listing, source):
    """What leaves a component without its page, one line each: its name, what is wrong and what to
    do. `components` are the names the code has; with none, it only compares the list and the
    examples."""
    components, listed, out = set(components), set(), []
    for line in listing.splitlines():
        if "data-api=" not in line:
            continue
        row = ROW.search(line)
        api = re.search(r'data-api="[^"]*?(\w+)\.html"', line)
        name = row[3] if row else api[1] if api else line.strip()
        address = f'"{name.lower()}/" (the name in lowercase)'
        if name in listed:
            out.append(f"{name}: two rows in {LIST}; leave the one in its family's group")
        listed.add(name)
        if not row:
            out.append(
                f"{name}: the page generator does not read its row in {LIST}; write it on one line like "
                f"the others, with the address {address}"
            )
        elif row[1] != name.lower():
            out.append(f'{name}: its address in {LIST} is "{row[1]}/"; write {address}')
        if row and row[4].endswith("."):
            out.append(f"{name}: its description in {LIST} ends with a period, which its page adds; take it out")
    examples = set(samples(source))
    for name in sorted(components - listed):
        out.append(f"{name}: a public component with no row in {LIST}; add one to its family's group")
    for name in sorted((components | listed) - examples):
        out.append(
            f"{name}: no example in {EXAMPLES}/; write one between `// sample: {name}, <height>` and "
            "`// end`, and name it in the lists of its file and of mod.rs"
        )
    for name in sorted(examples - components - listed - ELSEWHERE):
        out.append(
            f"{name}: an example with no row in {LIST}; add its row, or its name to ELSEWHERE in "
            "scripts/component_list.py"
        )
    return out
