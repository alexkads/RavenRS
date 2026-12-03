---
name: ravenrs
description: Builds and changes user interfaces with RavenRS, the Rust GUI framework that draws on the GPU on the desktop and in the browser. Use whenever the code depends on the `ravenrs` crates or the user mentions RavenRS, including screens, forms, DataGrid, Ribbon, custom components, themes and design tokens, accessibility, the WebAssembly build, `ravenrs-criteria` expressions, `ravenrs-report`, label and receipt printers, `ravenrs-app` and the beta NF-e and point of sale crates.
---

<!-- ravenrs:skill:begin -->
<!-- cargo-ravenrs 27.1.28 -->

# Building with RavenRS

RavenRS is declarative and reactive. Views are typed builders composed in Rust, `State<T>` drives rebuilds, and everything is drawn with `wgpu`. The same code runs in a native window and on a browser `<canvas>`. There is no DOM, CSS or webview, so web habits do not apply.

## Check, don't guess

Builder method names vary by component, so confirm them before writing a view. If the `ravenrs` MCP server is connected, use it. It answers from the sources of the version it was built from.

| Question | Tool |
|---|---|
| Which component fits? | `list_components` |
| What are its methods and states? | `component_api`, which also accepts `ViewExt`, `State`, `Semantic`, `BuildCx` and any other public item |
| How is it used in real code? | `component_examples` |
| Where can I see it working, with every feature? | `feature_center`: the page of `tools/raven-feature-center` and the command that opens it alone |
| Which color or text style is this? | `design_tokens` |
| Which type does this? I do not know its name. | `search_api`, over every crate |
| How does this part work? What does it not do yet? | `guides`, over the repository's documents |
| Does this feature exist yet? | `parity_status`; for record applications, with `document: "application"` |
| What does a reusable module have to honor, and which issue follows a capability? | `app_contracts` |
| Is this expression valid? Which functions exist? | `validate_expression`, `expression_functions` |
| Does this code follow the RavenRS rules? | `lint_rules`, and `lint_source` on the text of a file before saving it |
| How do I make a report? | `report_layout_format`, then `create_report_layout` (a table, labels, master-detail or a chart, by `kind`) or `report_layout_templates`; confirm with `check_report_layout` and save the JSON as a `.rvreport.json` file |
| Which RavenRS tools can I run, and what does each offer? | `ravenrs_tools`; with name `raven-test-studio`, the end-to-end test tool's commands, scenarios, report fields and error codes |
| Is there a written way to do this task? | `skills`: the instructions the repository keeps for coding agents, the whole text by name |

Without the server, use the [API docs](https://alexkads.github.io/RavenRS/api/ravenrs/) and the [gallery source](https://github.com/alexkads/RavenRS/blob/master/examples/component-gallery/src/lib.rs). Check `parity_status` or [docs/PARITY.md](https://github.com/alexkads/RavenRS/blob/master/docs/PARITY.md) before promising a feature, because some are still planned. When a feature is missing, say so and propose composing it from what exists.

## Composing a screen

```rust,no_run
use ravenrs::prelude::*;

struct Settings {
    name: State<String>,
    alerts: State<bool>,
    saved: State<u32>,
}

impl Component for Settings {
    fn body(&self) -> impl View {
        let saved = self.saved.clone();
        VStack::new((
            Text::new("Settings").style(TextStyle::Display),
            Card::new(VStack::new((
                FormField::new("Name", TextField::new(self.name.binding()).placeholder("Your name"))
                    .required()
                    .validate(self.name.binding(), validate::min_length(3)),
                HStack::new((Toggle::new(self.alerts.binding()), Text::new("Send alerts"))),
                Text::bound(&self.saved, |n| format!("Saved {n} times")).foreground(Semantic::InkMuted),
            ))),
            Button::new("Save changes").icon(IconName::Check).on_click(move || saved.update(|n| *n += 1)),
        ))
        .spacing(24.0)
        .padding(32.0)
    }
}

fn main() -> Result<(), ravenrs::native::PlatformError> {
    let app = Settings { name: State::new(String::new()), alerts: State::new(true), saved: State::new(0) };
    ravenrs::native::run(app, ravenrs::native::WindowOptions::new("Settings").size(800.0, 500.0))
}
```

- **State.** Keep `State<T>` in a struct's fields and clone it into closures. Pass `state.binding()` to controls, use `Binding::map` for one field of a struct, and `Derived<T>` for computed values. `body` runs on every rebuild, so state created inside it starts over each time. In a custom `View`, use `cx.use_state`.
- **Events.** Values come in through `Binding<T>` and events go out through closures, such as `on_click`.
- **Layout.** Use `VStack`, `HStack`, `Grid` and `ScrollView`, plus the `ViewExt` modifiers on any view: `.padding()`, `.background()`, `.frame()`, `.grow()`, `.stretch()`, `.centered()`.
  - A container takes a tuple of views, `(a, b)`, a `Vec` of them, or one stack on its own: `ScrollView::new(VStack::new(…))`. Any other single child goes in a tuple of one, `ScrollView::new((Text::new("…"),))`.
  - A stack in a column holds to the column's width, as a block does in a browser, so a paragraph beside an icon wraps: `HStack::new((Icon::new(…), VStack::new((Text::new(long),)).grow(1.0)))` inside a `Card` stays inside the card.
  - A `FlowCanvas` with no height of its own keeps at least 240 points, even in a column that gives it none; give it `.height()` or `.size()`, or a parent with a height, for more.
- **Custom components.** Use a function returning `impl View` when there is no state, and a `Component` when there is. Implement `View` with `BuildCx` only for your own drawing, input or overlays. Built-in components use the same public API, so read one as a model.
- **Large data.** Use `DataGrid`, which is virtualized for 100,000+ rows, rather than a `ScrollView` full of rows.
- **Diagrams, cables and docking.** `FlowCanvas` (with `FlowToolbox`, `FlowInspector`, `FlowLayers` and `FlowLibrary` beside it) edits node diagrams, `CablePlug` hangs a cable between two widgets, `PatchPanel` is a panel of jacks, `DockArea` gives panes that dock, float and hide, and `Ribbon` gives the command pages above a document. Their options are many, so see them working first: `feature_center` gives the page that shows every feature and the command that opens it alone.

## Tokens, not literals

Interfaces must stay correct in Raven Dark, Light and Glass, so never hard-code a color.

- **Color:** use `Semantic` roles: `.foreground(Semantic::InkMuted)`, `.background(Semantic::Control)`, and `cx.theme().color(Semantic::Accent)` in a custom `View`. Do not use literal `Color` values for UI chrome.
- **Text:** use `TextStyle` steps, such as `Display`, `Title`, `Headline`, `Body`, `Callout`, `Caption` and `Metric`, rather than `font_size`.
- **Space and shape:** builders take logical pixels, so stay on the 4px grid: screens pad by 32, cards by 24, stacks by 16. In a custom `View`, read sizes from `cx.theme()`.
- **Emphasis:** use one primary action per view (`ButtonStyle::Primary`) and `Secondary` or `Ghost` for the rest. `success`, `warning` and `danger` always come with a label or icon, never color alone.

Depend on the role names rather than on how a theme is put together. The theme API is still evolving, including support for other design systems. `Semantic` and most other growing enums are `#[non_exhaustive]`, so a `match` on them needs a wildcard arm.

## Motion

Built-in components already animate, so don't add motion to them. In a custom `View`, declare motion with `cx.motion(node, Motion::new()...)` and the runtime plays it, for example `.paint(cx.theme().motion.fast)` for color on hover.

- Use the `theme.motion` tokens instead of your own numbers: `fast` for hover, press and focus color, `base` for small layout and opacity changes, `snappy` for things changing place or size, `gentle` for panels and sheets.
- Exits are shorter than entrances. Scale subtly (0.96 and up), and let popups grow from their anchor with `Motion::anchored`.
- A row in a virtualized list has no enter animation, because scrolling would set it off.

## The states a component owes

A control or screen is done when it meets the [quality bar](https://github.com/alexkads/RavenRS/blob/master/docs/QUALITY.md):

- **States:** rest, hover, pressed, focused (visible ring), disabled, selected where it applies, plus empty, loading and error. Long text, many items and a tiny viewport must not break it.
- **Names:** every control has a name for screen readers, from its text, a `label`, a `FormField` or a `Tooltip`. An `IconButton` always needs one. A custom view describes itself with `cx.semantics(node, Semantics::new(Role::Switch).name("Wi-Fi").toggled(true))`.
- **Keyboard:** reachable with Tab, Enter and Space activate, arrows follow the WAI-ARIA pattern for the widget, Escape closes overlays. A custom interactive view calls `cx.focusable` and `cx.on_key`.
- **Input:** out-of-range values are clamped, never a panic. Hit targets are at least 32px tall, 44px on touch.
- **Copy:** buttons start with a verb. Errors say what happened and how to fix it.

## The lint is the judge

Applications are checked by [`ravenrs-lint`](https://github.com/alexkads/RavenRS/tree/master/crates/ravenrs-lint), which denies what this page asks for: literal colors and font sizes, spacing off the 4px grid, captions without a verb, unnamed icon buttons, more than one primary button, `State::new` and blocking work in `body` or `build`, and files over 600 lines.

- Before saying a task is done, run `cargo ravenrs-lint --gate` (formatting, Clippy with `-D warnings`, the rules and the tests) and make it pass with no warnings.
- When it fails, fix the code as the diagnostic's `help` says. Never silence a rule with `#[allow]`, a lower level in `Cargo.toml` or a `ravenrs-lint: allow(..)` comment just to pass; an exception that is truly right carries its reason and is mentioned to the user.
- A project without it gets it with `cargo ravenrs-lint --init --language en` (or `pt-BR`), which also turns on the strictest rustc and Clippy levels and writes the same rules for every coding agent.

## Testing without a window

`Ui` runs a view without a GPU, so behavior tests drive it directly:

```rust,no_run
use ravenrs::prelude::*;

let mut ui = Ui::new(Text::new("Hello"), Theme::raven_dark());
ui.set_viewport(Size::new(800.0, 600.0), 1.0);
ui.update();
let tree = ui.access_tree(); // What a screen reader sees.
```

Send input with `ui.handle_event(...)`, then call `ui.update()` and check the state, the access tree or the scene. The tests in [`crates/ravenrs-widgets/tests`](https://github.com/alexkads/RavenRS/tree/master/crates/ravenrs-widgets/tests) show the helpers for clicks and keys.

To test a screen from the outside, as a person uses it, use [`ravenrs-e2e`](https://github.com/alexkads/RavenRS/tree/master/crates/ravenrs-e2e): find a part by its `test_id`, role or text, click and type with real events, and check what it shows; every failure has a stable `E2E_*` code and the screen. Give the parts a test reaches `.test_id("...")` as the last call of their builder chain. [Raven Test Studio](https://github.com/alexkads/RavenRS/tree/master/tools/raven-test-studio), RTS for short, runs such scenarios as a flow of blocks, tests itself, and gives an AI a JSON report with the code, the meaning, the fix and the screen of each failure; It also opens a real app apart, in a child process over the test channel ([`ravenrs-e2e-wire`](https://github.com/alexkads/RavenRS/tree/master/crates/ravenrs-e2e-wire)): Raven Finanças is the first. Scenarios are `.raventest` files, one block per line, kept in the app's `tests/e2e/` (embedded and handed to the Studio) or in a QA folder run by path; the Studio itself brings none. Pointed at a Rust project (`--project <folder>`, tool `scan_project`), it says which apps and views made with RavenRS can be tested, runs their scenarios, and has an AI (local by default) suggest new ones, which it runs. `ravenrs_tools` with name `raven-test-studio` or `RTS` says everything it offers. Without the Studio, `cargo ravenrs e2e run` runs the same scenarios in the terminal or a build (`--format json|jsonl|junit`, exit code 0, 1 or 2, each run kept in `target/e2e/`), and `cargo ravenrs e2e list` says what the project has to test; both use [`ravenrs-e2e-runner`](https://github.com/alexkads/RavenRS/tree/master/crates/ravenrs-e2e-runner), the Studio's engine. Rust tests get drivers for `DataGrid`, `FlowCanvas`, `Scheduler` and `DockArea` with the feature `testing` (`ravenrs_widgets::testing`). To watch a scenario run, both take `--headed`: the app shows its real window on its test data and the same blocks act on it (`--slow-mo <ms>` to follow, `--step` to go one block per Enter, `--keep-open on-failure` to look at where it failed); no window stays the default. An app serves it by answering `--e2e-serve --e2e-window` with `ravenrs::native::run_driven(view, options, ravenrs_e2e_wire::Headed::new(hello))`.

New apps from `cargo ravenrs new` / `create-ravenrs` already include a native test channel and
an initial scenario. For an older generated app, `cargo ravenrs e2e install --project <folder>`
adds the same artifacts without compiling or starting the app. It preserves existing scenarios
and configuration, and refuses custom startup for manual integration before writing files.
`cargo ravenrs doctor` reports static e2e configuration problems, including in `--no-ai` projects;
run the scenarios to verify the actual channel.

## Running on the web

Put the UI in `src/lib.rs`, shared by both targets, and add `#[wasm_bindgen(start)]`, as [getting started](https://github.com/alexkads/RavenRS/blob/master/docs/GETTING_STARTED.md) shows. `wasm-bindgen` must be pinned to the version RavenRS uses (`=0.2.130`), and the CLI must match it.

```bash
rustup target add wasm32-unknown-unknown
cargo install wasm-bindgen-cli --version 0.2.130 --locked
cargo build --lib --target wasm32-unknown-unknown --release
wasm-bindgen --target web --no-typescript --out-dir web/pkg target/wasm32-unknown-unknown/release/<crate_name>.wasm
```

Serve the folder over HTTP with a page that has `<canvas id="raven-canvas">`. It needs a browser with WebGPU. Threads and blocking calls are not available there, so keep them behind `cfg(not(target_arch = "wasm32"))`.

## Working inside the RavenRS repository

- `cargo xtask web <example>` builds `hello-world`, `component-gallery` or `raven-report-designer` for the browser, into `examples/<name>/web/pkg`.
- `cargo xtask pr` is the gate, because the project has no hosted CI. It runs formatting, clippy on native and wasm32, all tests, MSRV, `cargo deny`, docs and the web builds. For a quick pass use `cargo fmt --all --check`, `cargo clippy --workspace --all-targets -- -D warnings` and `cargo test -p <crate>`.
- A new worktree does not have to compile again what another one compiled. `cargo xtask pr` uses a compiler cache that worktrees share: the repository's own [`ravenrs-xcache`](https://github.com/alexkads/RavenRS/tree/master/crates/ravenrs-xcache), on by default (`RAVENRS_XCACHE=0 cargo xtask pr` turns it off and uses [Kache](https://github.com/kunobi-ninja/kache) when it is installed). Keep one build directory per worktree; never point two worktrees at the same `CARGO_TARGET_DIR`. `ravenrs-xcache stats` and `ravenrs-xcache explain <crate>` say what came from the cache and why something did not.
- A new component needs rustdoc with an example, semantics, keyboard support, a behavior test through `Ui` and a section in `examples/component-gallery`. Update `docs/PARITY.md` and tell the change in `changelog.d/<issue>.md` (its README has the format); nobody edits `[Unreleased]` in `CHANGELOG.md` by hand.
- Use only `Semantic` tokens and existing components in the repository's own modules. If something is missing, add it to the library first.
- Versions are `YY.R.P`: until 28.1.0 any release may hold breaking changes, listed in the CHANGELOG; from then on, only in each year's `.1` release, with additions in `.2` and fixes in maintenance releases. See [docs/VERSIONING.md](https://github.com/alexkads/RavenRS/blob/master/docs/VERSIONING.md). Visual changes need a golden-image update: `RAVENRS_UPDATE_GOLDEN=1 cargo test --manifest-path camadas/plataforma/Cargo.toml -p ravenrs --test suite visual::`.

## Reusable application modules

A module meant for more than one application follows [docs/APP-CONTRACTS.md](https://github.com/alexkads/RavenRS/blob/master/docs/APP-CONTRACTS.md); `app_contracts` lists its scenarios and groups with the issue that owns each one.

- Declare what the module needs in `Module::manifest()` (`ModuleManifest`: version, accepted versions of its dependencies, targets, databases, capabilities, migrations, jobs). `ApplicationBuilder::build` refuses what does not fit, and `switch_off` keeps a module's records readable while `Application::guard` refuses changes.
- Talk to anything outside through a `Provider` that declares its capabilities; events go through `EventSink`. Report failures with the `SpaceError` meanings: `Temporary` may work later, `Unknown` may have happened (check before doing it again), `Unavailable` is a missing capability.
- Test on `ravenrs-app-testkit`: organizations T1 and T2 share keys on purpose, roles are an example policy, `Clock` moves only when told, and `FakeSink` accepts, refuses, goes down or loses its answer. `ravenrs-app-requests` and `examples/contracts` show a package used by two applications of different sectors.
- Never put a sector's rules in a generic package: the application gives steps, roles and policies.

## Expressions and reports

`ravenrs-criteria` is the expression language used by filters and reports: `[Price] * [Qty] > ?Minimum`, `Iif([Paid], 'Yes', 'No')`, `[Items][[Qty] > 0].Sum([Qty] * [Price])`. Validate expressions with `validate_expression` before putting them in code. `ravenrs-report` defines reports as JSON or with a builder. See [docs/REPORTING.md](https://github.com/alexkads/RavenRS/blob/master/docs/REPORTING.md), and check `parity_status` with `document: "reporting"` before relying on a feature. A report's `Document` becomes a PDF, XLSX or CSV file with `ravenrs-report-export` (`ravenrs_report_export::export(&document, ExportFormat::Pdf, None)`), the same call the viewer, the designer and the report server use.

## Applications and point of sale

`ravenrs-app` turns a Rust struct into an application. See `guides` with `document: "APP-FRAMEWORK"`. For an application used all day from the keyboard, `App::counter` gives a window with a bar of keys made from the actions, `KeyBar` and `ScanField` are the components behind it, and the same guide lists notices, work in the background and numbers.

Labels and receipts are ordinary reports made in the standard designer, and `ravenrs-report-label` sends them to ZPL, EPL, PPLA, TSPL and ESC/POS printers. It has not been tried on a physical printer.

`ravenrs-nfe`, `ravenrs-app-nfe`, `ravenrs-pagamento`, `ravenrs-pos` and `ravenrs-app-pos` are a **beta proof of concept for Brazilian point of sale**: they have never talked to a real SEFAZ, pinpad or payment provider, and production is blocked in the code. Never tell someone they can issue real fiscal documents with them. See `guides` with `document: "AUTOMACAO"`, `crates/ravenrs-nfe/README.md` for the local sandbox of the SEFAZ, and `crates/ravenrs-nfe/REGRAS.md` for where each rule came from.
## Documents

Four engines read and write office files without drawing anything, so they also run on a server and in WebAssembly. Each has a guide: `guides` with `document: "ravenrs-sheet"` (or `word`, `pdf`, `deck`).

| Crate | Files | Start from |
|---|---|---|
| `ravenrs-sheet` | XLSX, XLS (read), CSV and SYLK, with more than 500 functions and recalculation | `ravenrs_sheet::engine::Session`, whose actions all have undo. On a screen, the `Spreadsheet` component of `ravenrs-spreadsheet` |
| `ravenrs-word` | DOCX (password too), DOC (read), RTF, ODT, HTML, Markdown, LaTeX, plain text | `ravenrs_word::formats::import` and `export`, `ravenrs_word::docx::{read, write}` |
| `ravenrs-pdf` | PDF: read (damaged and encrypted too), write, merge, split, attachments, pages to pixels and their text | `ravenrs_pdf::cos::Document`, `ravenrs_pdf::render::PageRenderer` |
| `ravenrs-deck` | PPTX and a native format, slides to pixels, PDF with notes and handouts | `ravenrs_deck::{model, pptx, render}` |

Check `search_api` with `krate` set to the engine before writing calls: they are large, and their names come from their own domain, not from the widgets.

## Local AI and voice

`ravenrs-ai` runs text models (Qwen3, Gemma 3, Llama 3.2, LFM3 and others), a voice and Whisper on the person's own machine. Local is the default: suggest a paid service only when the person brings their own key and asks for it. `ModelManager` and `VoiceManager` are the screens that download, try and choose; `LocalModel::fits` hides what the machine cannot hold. Everything that blocks (`generate`, `speak`) runs on a thread of its own: `LocalAssistant` and `LocalVoice` already do that. A text model only chooses among the app's tools (`tool_rules`, `read_tool_call`), and the app does the work, so it never makes up a number. The voice is Kokoro in Brazilian Portuguese (`pf_dora`, `pm_alex`, `pm_santa`), and it reads digits badly, so write numbers out in words before speaking them. See `guides` with `document: "ravenrs-ai"`.

## Training films

`ravenrs::movie` makes training videos that ship inside the app: a film stores what the app drew, not pixels, so a minute costs kilobytes and stays sharp at any zoom. `Recorder` runs the real app from a script and clicks by the names screen readers see, so it needs no GPU and records again when the screens change: write the script as a test, explain each rule and its consequence with `note` and `guide`, not only the clicks, and look at the frames, since a name that was found does not prove the click worked. `MovieEditor` edits without rendering (cuts, speed, callouts, captions, zoom), `MoviePlayer` plays with chapters and steps that wait for a click, and `MovieLibrary` finds the moment that answers a question. See `guides` with `document: "ravenrs-movie"`.
<!-- ravenrs:skill:end -->
