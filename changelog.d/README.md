# Notes of change

Each pull request tells its change in a file of its own here, so two of them never conflict in
`CHANGELOG.md` (#1151). Nobody edits `## [Unreleased]` by hand.

- **Name:** the issue's number, `1132.md`. A second note of the same issue is `1132-2.md`.
- **First line:** the section, one word: `breaking`, `added` or `fixed`.
- **Then** one or more bullets in English, in the style of the changelog, ending with the link to the
  issue.

```markdown
added

- `DockArea::default_layout` puts "Restore layout" in the panel's menu ([#1229](https://github.com/alexkads/RavenRS/issues/1229)).
```

`cargo xtask pr` asks for a note when the change touches code in `crates/`, `camadas/` or `tools/`;
documents and tests alone need none.

`cargo xtask changelog --check` shows the notes together. `cargo xtask changelog` moves them into
`## [Unreleased]`, by section and issue, and deletes the files: it runs once, in the pull request of
a version, before the heading of that version is written. `cargo xtask release` stops when a note is
left here.
