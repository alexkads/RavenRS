# Contributing to RavenRS

Thank you for helping make RavenRS the most complete free component library for Rust. Bug reports, component requests, documentation fixes and code are all welcome.

## Ways to help

- **Report a bug** with the bug template: what you did, what you expected, what happened, platform and browser.
- **Request a component** with the component template. Check [docs/PARITY.md](docs/PARITY.md) first; it lists what exists and what is planned.
- **Improve docs and examples.** If something in the guide confused you, it will confuse others.
- **Start with an issue.** Every change, even a fix, begins as an issue that says what and why. It is where we agree on the approach before the code.
- **Send a pull request that closes it.** One branch per issue; the description follows the template (what changes and why, how it was tested, limitations) and says `Closes #N`. Explain every new or updated dependency. What is left undone becomes a new issue.
- **The release notes cite the issues.** Each Raven Finanças version lists the issues it closes and who contributed. The whole workflow is in [`.claude/skills/ravenrs-github/SKILL.md`](.claude/skills/ravenrs-github/SKILL.md).

## Building

You need Rust stable 1.88+. For the web build, also `rustup target add wasm32-unknown-unknown` and `cargo install wasm-bindgen-cli --version 0.2.130 --locked`.

```bash
cargo run --manifest-path examples/component-gallery/Cargo.toml --release
```

Every layer of `camadas.toml` (#1080) is a Cargo workspace of its own. The library's 13 layers (core; flows, fiscal engines and network clients, which use only the core, #1096; widgets, platform, documents, app, services, screens, fiscal screens, automation, local AI and video) have theirs in `camadas/<layer>/Cargo.toml`, while their crates stay in `crates/`: each crate says `workspace = "../../camadas/<layer>"` in its `[package]`, and a build reaches only its layer and the ones below (#1086). The applications in `examples/` and `tools/`, the showcase (feature center, gallery, ComponentBook) and Raven Pennyworth are workspaces of their own too, and the root is the tooling's layer, W14 (`xtask`, `ravenrs-lint`, `ravenrs-mcp`, `cargo-ravenrs`…, #1087). Run `cargo xtask` from the root: Cargo looks for the `xtask` package in the workspace of the folder you are in, and a layer's has none. Work on a crate from its folder (`cd crates/ravenrs-widgets-grid && cargo test`), or name its layer from the root: `cargo test --manifest-path camadas/widgets/Cargo.toml -p ravenrs-widgets-grid`. From the root, `-p` finds only the tooling and what it uses. Run an application through its manifest, from the root (`cargo run --manifest-path examples/family-finance/Cargo.toml`), or from its folder. Every workspace builds into the root's `target/` (`.cargo/config.toml`). Each one carries a copy of the root's versions, dependencies, lints and profiles, which `python3 scripts/camadas.py deps --write` writes after a change to the root `Cargo.toml`; `cargo xtask` fails while a copy is stale. A new package goes into a section of `camadas.toml` in the same pull request.

Each worktree builds the ~780 external dependencies once. The checks put the repository's own compiler cache, `ravenrs-xcache`, in front of rustc, so a new worktree restores what another one compiled (more below). There is nothing to install or configure for it, and no `rustc-wrapper` in your `~/.cargo/config.toml` is needed.

The checks are tasks of `cargo xtask` (the `xtask/` crate), one per purpose, each taking no arguments. They are Rust, so they run the same on macOS, Linux and Windows. The project has no hosted CI.

```bash
cargo xtask lint
```

The fastest loop, between one edit and the next, with no tests at all: rustfmt, the cheap checks and clippy on the packages that changed. It does not need `cargo-nextest`. It never stands in for a check: run `dev` before a commit and `pr` before a merge.

```bash
cargo xtask dev
```

While you work, before a commit: rustfmt, the cheap checks of the whole workspace, then clippy with warnings as errors and the tests of the packages whose files changed against `origin/master`, and nothing else.

```bash
cargo xtask pr
```

The pull request's gate: clippy on every package your change reaches (those whose files changed, and every package that depends on them), the tests of the packages that changed and of those that depend on them directly, and the design system and the public API when the change reaches them. `Cargo.toml` and `Cargo.lock` are read entry by entry: a new crate, a version bump or an updated dependency reaches only the packages that use it, while profiles, lints, the edition, `.cargo/`, the toolchain and `clippy.toml` reach the whole workspace.

```bash
cargo xtask release
```

Before a release: clippy and every test on the whole workspace, wasm32, optional features, the minimum Rust version, dependency checks, API docs and the web builds. Renderer tests draw on your GPU and skip themselves when no adapter is available.

The tests run on [cargo-nextest](https://nexte.st), which runs every test binary at once; install it once with `cargo install cargo-nextest --locked`, or the check stops and says so. A compiler cache, the repository's own `ravenrs-xcache`, stands in front of rustc, so a new worktree restores what another one compiled instead of building it again; `RAVENRS_XCACHE=0` turns it off. Each worktree needs its own build directory: worktrees that share a `CARGO_TARGET_DIR` reuse each other's builds of the local crates, and the check warns when it sees that.

A layer builds with the features its own crates ask for, and Cargo skips a test behind any other one without a word. When you write tests behind an optional feature, add it to `LAYER_FEATURES` in `xtask/src/checks.rs`, or to `RELEASE_FEATURES` when it is expensive to build; a test of `xtask` says so when it is in neither (#1398).

At the end, passing or failing, each check prints how long each step took, slowest first, and whether the build directory started empty; the test step is split into compiling and running, followed by the ten slowest tests. The table is saved to `<target>/check-timings/last.txt`, so two runs compare with `diff`. To see which crates take the compile time, run it with `RAVENRS_CHECK_TIMINGS=1`: Cargo then writes its per-crate report, and the check prints where.

## Adding a component

A component lands in two pull requests (#1080, #1085). The first is its layer's: the crate, its tests, its docs and its testability, in the workspace of that layer, so it builds only that layer and the ones below. The second is the showcase's batch, right after, in the showcase's workspaces (`tools/raven-feature-center`, `examples/component-gallery`, `tools/raven-component-book`): its page in the feature center with every feature, its sample in the gallery and its row in the site's list, its stories in the ComponentBook and the design system. `cargo xtask pr` runs `scripts/feature-center-coverage.py`, `scripts/check-component-list.py --components`, `scripts/rcb-coverage.py` and `scripts/gen-design-system.py --check` when a change touches the showcase, and `cargo xtask release` always does, so a component with no page fails in the batch at the latest. One batch can carry the pages of several components.

A component is done when it:

1. Uses the public API only (`View`/`Component` and `BuildCx`), like every built-in component.
2. Takes colors, radii and spacing from the theme (`Semantic` roles and theme scales), never hard-coded values, and looks right in Raven Dark, Light and Glass.
3. Works with the keyboard: focusable when interactive, Enter/Space to activate, arrows where it makes sense, Escape to close overlays.
4. Has behavior tests in `crates/ravenrs-widgets/tests/suite/`, declared with `mod` in its `main.rs`, that drive it through `Ui` (click, type, check state). Each package's integration tests are one binary, so they link once; `scripts/check-test-suites.py` fails if a file there is left undeclared.
5. Appears in the gallery (`examples/component-gallery`), is listed in the README and in `site/public/components/index.html`, has an example in one of the files of `examples/component-gallery/src/samples/`, and its row in `docs/PARITY.md` is updated.
6. Has rustdoc on the public type and builder methods.
7. Is testable by the Raven Test Studio, as the next section says.
8. Runs in the playground: `scripts/gen-live.py` exposes it to the interpreter (the gate fails until it is run), and its example runs from its code, which `coverage_of_the_interpreter` in `examples/component-gallery` checks. The check runs the example interpreted and compiled, and the two have to build as many elements, with no problem later in a paint or a handler. An example the interpreter cannot read yet goes in `examples/component-gallery/live-pending.txt`, with why; today the list is empty.
9. Is current in the design system that is kept in git: `scripts/gen-design-system.py` rewrites `docs/design-system/export/` from RavenComponentBook (its card, preview and measured anatomy), and the gate fails until it is run (#1000).

## Testability (RTS)

Every public type of the feature center has an entry in `tools/raven-test-studio/contrato.json`, which `scripts/rts-coverage.py` checks in `cargo xtask pr` (#734, #736). A component with a screen keeps this contract:

- [ ] every part a test acts on has a name a screen reader reads, or a test id (`BuildCx::test_id`, `ViewExt::test_id`);
- [ ] the items of a collection have test ids made from their key, `part:<key>` (`row:<key>`, `cell:<key>:<column>`), never from their position, so they stay with the data when the list sorts, filters or scrolls;
- [ ] the actions beyond a click it takes are declared with `BuildCx::on_access` (`Expand`, `Collapse`, `Select`, `SetValue`, `ShowMenu`, `Dismiss`), and listed in its entry;
- [ ] while it loads or waits for an answer it says so with `BuildCx::busy` (or `busy_while` and a `BusySignal` for work away from the `Ui`), so tests wait for it with no `sleep`;
- [ ] a component with a gesture of its own (dragging, joining, resizing) has a driver in the `testing` module of its crate, and, when it helps, a `.raventest` under a `tests/e2e` folder.

A complete entry, for a tree:

```json
{"crate": "ravenrs-widgets-lists", "tipo": "TreeView",
 "rts": {"ids": ["item:<chave>"], "acoes": ["Click", "Expand", "Collapse"], "busy": false,
         "driver": "TreeDriver", "cenario": "tools/raven-feature-center/tests/e2e/arvore.raventest"}}
```

with the code that keeps it:

```rust
cx.test_id(row, &format!("item:{}", node.key));
cx.on_access(row, &[AccessAction::Expand, AccessAction::Collapse], move |action, _| {
    open.set(action == AccessAction::Expand);
    true
});
```

A type with nothing on the screen is `{"sem_tela": true}`; one that does not keep the contract yet is `{"pendente": true, "issue": N}`, with the open issue of its family (#737 to #741).

### A screen checks itself

A layout goes wrong with no error to tell it: a gap where nothing is drawn, a grid that ends halfway down its page, a switch that slides into place when the page opens. `Ui::layout_audit` finds these with no picture and says where, by the roles and names a screen reader hears, and how many pixels (#1232):

```text
Window > Grid "Plugins" fills its place, but 95 px stay empty under it
```

- A component that is there to fill the room around it, as a data grid with no height of its own, says so with `BuildCx::fills`, or the audit cannot tell that it ends too soon.
- A view with nothing to show builds `Nothing`, which takes no place. To keep a blank place on purpose, use `Spacer::new()`.
- A test that opens a page of an app asks for a clean audit: `let audit = ui.layout_audit(); assert!(audit.is_empty(), "{audit}");`. With a driver it is `E2e::expect_layout` and `E2e::expect_still`, and in a `.raventest`, `check layout` and `check still` (`conferir layout`, `conferir parado`).

## Adding an app

The apps in `examples/` and `tools/` are the showcase of the library, so they follow its rules. An app is ready for review when it:

1. **Composes the library's components only.** Its window frame is made of them: a tree is a `TreeView`, a list a `ListView`, a title bar a `TitleBar`, a status bar a `StatusBar`, a row of actions a `Toolbar`, a bar of tools along the side with its panel next to it a `ToolRail`, a resizable split a `Splitter`, an empty list an `EmptyState`. Look in [docs/PARITY.md](docs/PARITY.md) and in the feature center before building a part from `Box`, stacks and text.
2. **Asks for what is missing instead of building it.** When no component does what the app needs, open an issue with the component template. The component, or the option an existing one lacks, lands first in its own pull request (see "Adding a component"), and the app uses it. A part built inside the app, or a wrapper around another component, is sent back.
3. **Takes colors, radii and spacing from the theme**, like a component, and looks right in Raven Dark, Light and Glass.
4. **Has its place in the layers:** its package goes into the apps section of `camadas.toml` in the same pull request, and `python3 scripts/camadas.py check` passes.
5. **Keeps the person's data in their configuration folder** (`~/Library/Application Support/<App>` on macOS, `%APPDATA%\<App>` on Windows, `$XDG_CONFIG_HOME/<app>` on Linux), never next to the binary or in the repository.
6. **Keeps secrets in the operating system's keychain** (passwords, tokens, keys). A file of its own is not one, whatever its permissions: on Windows it has none.
7. **Runs with no account.** An app that talks to an outside service has a demo mode with sample data, so it opens, and its scenarios run, with no server and no credentials.
8. **Has a README** that says what it does, how to run it, where it keeps data and what it does not do yet, in its own terms (see "Code style").
9. **Is tested as a person uses it**, with the five pieces of the next section.

## End-to-end scenarios of the apps

Every app with a window in `examples/` and `tools/` (an independent workspace too) is tested by the Raven Test Studio as a person uses it, and `scripts/e2e-scenarios.py` checks in `cargo xtask pr` that the Studio finds and runs it (#702). A new app comes with the same five pieces, in the same pull request:

- [ ] `Cargo.toml` says what the Studio opens, and brings the test channel outside the web build:

  ```toml
  [package.metadata.ravenrs.e2e]
  app = "Hello World"        # the name its scenarios open; no other app may use it
  binary = "hello-world"

  [target.'cfg(not(target_arch = "wasm32"))'.dependencies]
  ravenrs-e2e.workspace = true
  ravenrs-e2e-wire = { workspace = true, features = ["serve"] }
  ```

- [ ] `tests/e2e/` keeps `.raventest` scenarios that open the app and check what it did (`check`, `mention`, `expect` for a state), not only click. Find parts by test id or by the text a screen reader reads, never by position; a text that shows twice needs a test id (`display`, `item:<key>`).
- [ ] the app brings them, so a Studio installed anywhere runs them: `pub const SCENARIOS: [&str; 1] = [include_str!("../tests/e2e/abrir.raventest")];` in `lib.rs`.
- [ ] `main.rs` answers the channel before any window, with data in memory or in a folder of its own under the temporary folder, never the person's:

  ```rust
  if std::env::args().skip(1).any(|arg| arg == ravenrs_e2e_wire::SERVE_FLAG) {
      let session = ravenrs_e2e::E2e::new(hello_world::app(), Theme::raven_dark())
          .viewport(Size::new(760.0, 560.0), 1.0);
      let hello = ravenrs_e2e_wire::Hello::of("Hello World").scenarios(hello_world::SCENARIOS);
      ravenrs_e2e_wire::serve_filmed(hello, session, ravenrs::movie::ChannelFilm::default())?;
      return Ok(());
  }
  ```

- [ ] a test plays them on every `cargo test` (`tests/scenarios.rs`, or `tests/suite/scenarios.rs` when the app has a suite): `check_folder` refuses a file that is not embedded, and `Scenario::play` runs each on the same session the channel serves. An app that keeps what it saves on disk plays them in a child process with `Client::spawn` and `play_served`, and the test reads back what was saved (`tools/raven-movie-editor`).

Before the pull request, run the Studio on it with no cache, and say in the pull request what it answered:

```bash
raven-test-studio --project examples/hello-world --run-all --no-cache --format json --out target/e2e/hello-world
```

An app with no window of its own (it writes to the terminal or drives other apps) goes in `NO_SCREEN` of `scripts/e2e-scenarios.py`, with the issue that says what it would need; the script refuses it there once it keeps scenarios.

## Rust, by the official documentation

New and changed code follows what [rust-lang.org/learn](https://rust-lang.org/learn/) teaches. Code that is already here moves to it when a change touches it, not in a sweep of its own.

- **Modules.** `foo.rs` and, for its children, `foo/`; not `foo/mod.rs`. Items stay private until something outside needs them. [Book, 7.5](https://doc.rust-lang.org/book/ch07-05-separating-modules-into-different-files.html)
- **Packages.** The standard layout: `src/lib.rs`, `src/main.rs`, `src/bin/`, `tests/`, `examples/`, `benches/`. A binary is a thin `main.rs` over a library, so its logic can be tested. Targets are named in kebab-case, modules in snake_case. [Cargo Book](https://doc.rust-lang.org/cargo/guide/project-layout.html)
- **Errors.** A function that can fail returns `Result`. A panic is for a broken contract, and the docs say when it happens. An invariant goes in the type, with a private field and a constructor that validates. [Book, 9.3](https://doc.rust-lang.org/book/ch09-03-to-panic-or-not-to-panic.html)
- **Tests.** Unit tests sit beside the code, in `#[cfg(test)] mod tests`. Integration tests sit in `tests/` and use only the public API. [Book, 11.3](https://doc.rust-lang.org/book/ch11-03-test-organization.html)
- **Docs.** Every public item has a one-line summary, then the detail, then an example that compiles, with `# Errors`, `# Panics` and `# Safety` where they apply. [rustdoc Book](https://doc.rust-lang.org/rustdoc/how-to-write-documentation.html)
- **Unsafe.** Where the exception below allows it: the smallest block, behind a safe function, with a `// SAFETY:` comment. [Book, 20.1](https://doc.rust-lang.org/book/ch20-01-unsafe-rust.html)
- **Dependencies.** `Cargo.lock` is committed and never edited by hand; `cargo update` changes it. [Cargo Book](https://doc.rust-lang.org/cargo/guide/cargo-toml-vs-cargo-lock.html)
- **Public API.** Before changing it, read what Cargo counts as [a breaking change](https://doc.rust-lang.org/cargo/reference/semver.html). Deprecate before removing, and use `#[non_exhaustive]` on a public enum or struct that will grow.
- **Toolchain.** `rust-toolchain.toml` follows `stable`: `rustup update stable` brings the latest. `rust-version` is the oldest one supported, and `cargo xtask release` checks it.

Where the project differs, on purpose: lines go to 110 columns (`rustfmt.toml`), tests run on `cargo-nextest`, each package's integration tests are one binary, each layer is a workspace of its own with its own `Cargo.lock`, and the checks put `ravenrs-xcache` in front of rustc.

## Code style

- `cargo fmt` formatting (see `rustfmt.toml`) and no clippy warnings.
- No `unsafe` (the workspace forbids it; the exceptions are the single calls in `ravenrs-wayland-gestures` and `ravenrs-macos-quit`) and no `unwrap()`/`expect()` outside tests.
- Comments explain why, not what. Keep functions small and names plain.
- Public API: builder methods that take `self` and return `Self`, `Binding<T>` for values a control edits.
- Docs, comments and pull requests describe the work on its own terms: what it does and why. Do not present a component or an app as a copy, clone or re-creation of another product, and do not name a product as its model.

## Licensing

By contributing you agree that your contribution is dual-licensed under MIT and Apache-2.0, like the rest of the project, without additional terms.

Anything you did not write yourself, code or data, comes in only under a license that allows it:

- It must be compatible with MIT and Apache-2.0. Its license file goes beside it (as `crates/ravenrs-deck/LICENSES/` does), and the pull request names it.
- Nothing taken out of proprietary software: no files unpacked from an installer, no decompiled code, and no data files, indexes, templates, images or sounds copied from another product. That holds even when the product is free to download and even when you only bundle the data.
- Talking to a service is fine when the protocol comes from its public documentation, or from what you observe with your own account. The code and the data the app ships must still be yours.
- Nothing that gets around another product's signup, activation or licensing.

When in doubt, ask in the issue before writing the code.
