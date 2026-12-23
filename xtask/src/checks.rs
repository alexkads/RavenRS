//! The three checks and the steps they share.

use crate::run::{Check, Done, PYTHON, failure};

/// The packages a change touches and reaches, as scripts/changed-packages.py says.
#[derive(Debug, Default)]
pub struct Selection {
    /// Something every package builds with changed: the whole workspace.
    pub all: bool,
    /// The packages whose files changed.
    pub touched: Vec<String>,
    /// Those and their direct dependents, whose tests the pull request runs.
    pub tested: Vec<String>,
    /// The tested packages with doctests.
    pub documented: Vec<String>,
    /// Every package the change reaches, at any depth, which clippy proves.
    pub reached: Vec<String>,
    /// The lint of the examples changed or reaches them.
    pub lint: bool,
    /// Direct dependents left to the release check: they would build a heavy crate the change does
    /// not touch (#348).
    pub deferred: Vec<String>,
}

impl Selection {
    /// Reads the `--shell` output of changed-packages.py: `NAME="a b c"` or `NAME=1`, one a line.
    pub fn parse(text: &str) -> Selection {
        let mut selection = Selection::default();
        for line in text.lines() {
            let Some((name, value)) = line.split_once('=') else { continue };
            let value = value.trim().trim_matches('"');
            let list = || value.split_whitespace().map(str::to_owned).collect::<Vec<_>>();
            match name.trim() {
                "ALL" => selection.all = value == "1",
                "TOUCHED" => selection.touched = list(),
                "TESTED" => selection.tested = list(),
                "DOCUMENTED" => selection.documented = list(),
                "REACHED" => selection.reached = list(),
                "LINT" => selection.lint = value == "1",
                "DEFERRED" => selection.deferred = list(),
                _ => {}
            }
        }
        selection
    }
}

/// `-p a -p b …` for cargo.
fn packages(names: &[String]) -> Vec<String> {
    names.iter().flat_map(|name| ["-p".to_owned(), name.clone()]).collect()
}

fn strs(owned: &[String]) -> Vec<&str> {
    owned.iter().map(String::as_str).collect()
}

/// The checks of the whole workspace that cost seconds, which every check runs first.
pub fn cheap(check: &mut Check) -> Done {
    check.step("rustfmt");
    check.run("cargo", &["fmt", "--all", "--check"])?;

    check.step(
        "the shell check does not come back: not the old scripts, no new *.sh, no citation of them (#1068)",
    );
    let listed = check.output("git", &["ls-files", "-z", "--cached", "--others", "--exclude-standard"])?;
    crate::guard::shell_check_stays_gone(&check.root, &listed)?;

    check.step(
        "modules do not use each other in loops longer than each crate allows (ravenrs-lint module_cycle)",
    );
    check
        .run("cargo", &["run", "-q", "-p", "ravenrs-lint", "--", "--workspace", "--only", "module_cycle"])?;
    // The library's layers are workspaces of their own (#1086): the lint reads each through its manifest.
    for line in apart(check, true)? {
        let (folder, _) = folder_and_packages(&line);
        if is_layer(folder) {
            let manifest = format!("{folder}/Cargo.toml");
            check.run(
                "cargo",
                &[
                    "run",
                    "-q",
                    "-p",
                    "ravenrs-lint",
                    "--",
                    "--manifest-path",
                    &manifest,
                    "--workspace",
                    "--only",
                    "module_cycle",
                ],
            )?;
        }
    }

    check.step("the widgets' crates keep their layers: no family depends on another");
    check.run(PYTHON, &["scripts/check-widget-layers.py"])?;

    check.step(
        "every package is in one layer of camadas.toml, and none depends on a layer above its own (#1080)",
    );
    check.run(PYTHON, &["scripts/camadas.py", "--self-test"])?;
    check.run(PYTHON, &["scripts/camadas.py", "check"])?;

    check.step(
        "the workspaces apart from the root carry its versions, dependencies, lints and profiles, and no lock diverges (#1084)",
    );
    check.run(PYTHON, &["scripts/camadas.py", "deps"])?;

    check.step("every test file runs: tests/suite/ modules are declared");
    check.run(PYTHON, &["scripts/check-test-suites.py"])?;

    check.step("the playground's live lists are current, and name nothing another feature leaves out (#828)");
    check.run(PYTHON, &["scripts/gen-live.py", "--self-test"])?;
    check.run(PYTHON, &["scripts/gen-live.py", "--check"])?;

    check.step("every tool in tools/ is a product: version, news, installer, icons, tests (tools/README.md)");
    check.run(PYTHON, &["scripts/check-tools.py"])?;

    check.step(
        "every type keeps the testability contract of the RTS, or is pending with its issue (#734, #736)",
    );
    check.run(PYTHON, &["scripts/rts-coverage.py", "--self-test"])?;
    check.run(PYTHON, &["scripts/rts-coverage.py"])?;

    check.step("the components say no fixed words: what they show or read aloud comes from Labels (#775)");
    check.run(PYTHON, &["scripts/check-fixed-texts.py", "--self-test"])?;
    check.run(PYTHON, &["scripts/check-fixed-texts.py"])?;

    check.step("the storytold converter reads each source at the revision its project pins (#1283)");
    check.run(PYTHON, &["scripts/storytold/convert_test.py"])?;

    check.step("every row of the site's list of components makes a page, with its example (#1401)");
    check.run(PYTHON, &["scripts/check-component-list.py", "--self-test"])?;
    check.run(PYTHON, &["scripts/check-component-list.py", "--list"])?;

    check.step("every app with a window keeps scenarios the Raven Test Studio finds and runs (CONTRIBUTING.md, #702)");
    check.run(PYTHON, &["scripts/e2e-scenarios.py", "--self-test"])?;
    check.run(PYTHON, &["scripts/e2e-scenarios.py"])
}

/// What the change touches and reaches. The selector's own tests run first: what it leaves out
/// goes unchecked.
pub fn select(check: &mut Check) -> Result<Selection, crate::run::Failed> {
    check.step("what the change reaches");
    if check.output(PYTHON, &["scripts/changed_packages_test.py"]).is_err() {
        check.run(PYTHON, &["scripts/changed_packages_test.py"])?;
    }
    let shell = check.output(PYTHON, &["scripts/changed-packages.py", "--shell"])?;
    Ok(Selection::parse(&shell))
}

fn clippy(check: &mut Check, selection: &[String]) -> Done {
    let mut args = vec!["clippy".to_owned()];
    args.extend(selection.iter().cloned());
    args.push("--all-targets".to_owned());
    if check.cargo_timings {
        args.push("--timings".to_owned());
    }
    args.extend(["--", "-D", "warnings"].map(str::to_owned));
    check.run("cargo", &strs(&args))
}

/// The configuration of nextest every workspace runs with, at the root of the repository, found
/// from xtask's own folder so it holds whatever folder `cargo xtask` runs from.
const NEXTEST_CONFIG: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../.config/nextest.toml");

/// The tests of a selection on nextest, compiling and running apart so the table says where the
/// time went, then the doctests, which nextest does not run, through `cargo test --doc`.
///
/// `pr` and `release` run every test even after one fails (`--no-fail-fast`), so a red run lists
/// all that broke at once instead of the first; `dev` stops at the first, to answer fast while
/// one works.
fn tests(check: &mut Check, selection: &[String], documented: Option<&[String]>) -> Done {
    let whole_report = !check.mode.starts_with("dev");
    let mut compile = vec!["nextest".to_owned(), "run".to_owned()];
    // One configuration for every workspace: nextest reads `.config/nextest.toml` from the root
    // of the workspace it runs, and the layers (`camadas/*`) and apps are workspaces of their own,
    // so without this only the root one followed the slow tests, the JUnit and the guards of time.
    compile.extend(["--config-file".to_owned(), NEXTEST_CONFIG.to_owned()]);
    compile.extend(selection.iter().cloned());
    let mut run = compile.clone();
    compile.push("--no-run".to_owned());
    if check.cargo_timings {
        compile.push("--timings".to_owned());
    }
    run.push("--no-tests=pass".to_owned());
    if whole_report {
        run.push("--no-fail-fast".to_owned());
    }
    check.substep("compile the tests", "cargo", &strs(&compile))?;
    check.substep("run the tests", "cargo", &strs(&run))?;
    let mut doc = match documented {
        None => [vec!["test".to_owned(), "--doc".to_owned()], selection.to_vec()].concat(),
        Some([]) => return Ok(()),
        Some(names) => [vec!["test".to_owned(), "--doc".to_owned()], packages(names)].concat(),
    };
    if whole_report {
        doc.push("--no-fail-fast".to_owned());
    }
    check.substep("doctests (compile and run)", "cargo", &strs(&doc))
}

fn public_api(check: &mut Check) -> Done {
    check.step("the public API of ravenrs-widgets is unchanged (rustdoc JSON, on nightly)");
    check.run(PYTHON, &["scripts/public-api.py", "--check"])
}

fn design_system(check: &mut Check) -> Done {
    // RCB measures every story again: only when the change reaches it (#1000).
    check.step("the design system in docs/design-system/export is what RCB writes (#1000)");
    check.run(PYTHON, &["scripts/gen-design-system.py", "--self-test"])?;
    check.run(PYTHON, &["scripts/gen-design-system.py", "--check"])
}

/// The examples ravenrs-lint runs on: the house follows its own rules.
const LINTED: &[(&str, &str)] =
    &[("examples/component-gallery", "component-gallery"), ("examples/family-finance", "family-finance")];

fn lint_examples(check: &mut Check) -> Done {
    check.step("ravenrs-lint on the examples");
    for (folder, package) in LINTED {
        lint_example(check, folder, package)?;
    }
    Ok(())
}

/// Each linted example is a workspace of its own (#1084, #1085): the lint reads it through its manifest.
fn lint_example(check: &mut Check, folder: &str, package: &str) -> Done {
    let manifest = format!("{folder}/Cargo.toml");
    check
        .run("cargo", &["run", "-q", "-p", "ravenrs-lint", "--", "--manifest-path", &manifest, "-p", package])
}

/// The showcase: the feature center, the gallery and the ComponentBook, each a workspace of its
/// own (#1085). A component's pull request is its layer's; its page in the feature center and its
/// stories come in the batch's pull request to the showcase, which these checks gate.
const SHOWCASE: &[&str] =
    &["tools/raven-feature-center", "examples/component-gallery", "tools/raven-component-book"];

/// The checks of the showcase's batch: every component in the feature center with every feature and
/// on the site's list, every component following RCB, and the design system RCB writes.
fn showcase(check: &mut Check) -> Done {
    check.step("the feature center shows every component with every feature (skill ravenrs-feature-center)");
    check.run(PYTHON, &["scripts/feature-center-coverage.py"])?;
    check.step("the site lists every component (#1401)");
    check.run(PYTHON, &["scripts/check-component-list.py", "--components"])?;
    check.step(
        "every component follows RCB: ComponentBook with its stories, or pending with its issue (#754, #768)",
    );
    check.run(PYTHON, &["scripts/rcb-coverage.py", "--self-test"])?;
    check.run(PYTHON, &["scripts/rcb-coverage.py"])?;
    design_system(check)
}

/// The design system needs checking, outside the showcase's batch, when the change touches the
/// copy, its script or a file RCB embeds from outside any package (the guide and the catalog).
fn design_reached(check: &Check) -> bool {
    let base = std::env::var("CHECK_BASE").unwrap_or_else(|_| "origin/master".to_owned());
    let Ok(fork) = check.output("git", &["merge-base", "HEAD", &base]) else { return false };
    let paths = [
        "docs/design-system/export",
        "scripts/gen-design-system.py",
        "docs/design-system/README.md",
        "site/public/components/index.html",
    ];
    let mut diff = vec!["diff", "--quiet", fork.trim(), "--"];
    diff.extend(paths);
    let changed = !check.command("git", &diff).status().is_ok_and(|s| s.success());
    let untracked = check
        .output("git", &["ls-files", "--others", "--exclude-standard", "--", "docs/design-system/export"])
        .is_ok_and(|out| !out.trim().is_empty());
    changed || untracked
}

/// The ComponentBook, and the two tests of it that hold for every component of the library: one test
/// id reaches each, and its preview fits the design tool. They run in seconds; the rest of its suite
/// is about the book itself and runs when the book changes.
const BOOK: &str = "tools/raven-component-book";
const BOOK_RULES: [&str; 2] = [
    "a_test_id_reaches_every_component_but_those_with_nothing_to_find",
    "the_design_system_has_a_card_a_preview_and_a_json_for_every_component",
];

/// Whether a change to the file can break those two tests: a story, which every component of the
/// widgets keeps in its crate's `src/book`, or the contract they read.
fn is_story(path: &str) -> bool {
    (path.starts_with("crates/") && (path.contains("/src/book/") || path.ends_with("/src/book.rs")))
        || path == "tools/raven-test-studio/contrato.json"
}

/// Runs the rules of the ComponentBook when a story changed and the book itself did not: the book is
/// a workspace of its own, so a pull request in the widgets' layer alone would not run them (#1178).
fn book_rules(check: &mut Check) -> Done {
    let base = base_name();
    let fork = check.output("git", &["merge-base", "HEAD", &base])?;
    let changed = check.output("git", &["diff", "--name-only", fork.trim()])?;
    let new = check.output("git", &["ls-files", "--others", "--exclude-standard"])?;
    if !changed.lines().chain(new.lines()).any(is_story) {
        return Ok(());
    }
    check.step("a story changed: the rules of the ComponentBook for every component (#1178)");
    let manifest = format!("{BOOK}/Cargo.toml");
    let filter = BOOK_RULES.map(|name| format!("test({name})")).join(" | ");
    let args =
        ["nextest", "run", "--config-file", NEXTEST_CONFIG, "--manifest-path", &manifest, "-E", &filter];
    check.substep("compile the tests", "cargo", &[&args[..], &["--no-run"]].concat())?;
    check.substep("run the tests", "cargo", &[&args[..], &["--no-fail-fast"]].concat())
}

/// The workspaces apart from the root's (camadas.toml, #1084): the applications and Raven Pennyworth. With
/// `all`, every one, in the order of the layers; otherwise only those the change touches. A change
/// in the library does not build them: `cargo xtask release` does.
fn apart(check: &mut Check, all: bool) -> Result<Vec<String>, crate::run::Failed> {
    let args: &[&str] = if all {
        &["scripts/camadas.py", "workspaces"]
    } else {
        &["scripts/camadas.py", "workspaces", "--mudados"]
    };
    let listed = check.output(PYTHON, args)?;
    Ok(listed.lines().map(str::trim).filter(|line| !line.is_empty()).map(str::to_owned).collect())
}

/// A layer of the library (W1 to W13): a workspace in `camadas/` whose members stay in `crates/` (#1086).
fn is_layer(folder: &str) -> bool {
    folder.starts_with("camadas/")
}

/// The optional features a layer is checked with. It is a workspace of its own and nothing in it
/// asks for these, so without them the code and the tests behind them are left out, unsaid.
const LAYER_FEATURES: &[(&str, &str)] = &[
    ("camadas/fluxos", "ravenrs-data-validation/flows"),
    ("camadas/fiscal-motores", "ravenrs-pagamento/auxiliar-bin"),
    ("camadas/rede", "ravenrs-metrics/disk"),
    ("camadas/rede", "ravenrs-metrics/machine"),
    ("camadas/rede", "ravenrs-metrics/process"),
    ("camadas/telas", "ravenrs-app-update/ui"),
    ("camadas/widgets", "ravenrs-widgets/code"),
];

/// The features with tests that only the release waits for, each run apart: `live` gives the
/// playground's interpreter every method of the library, `http` and `serial` bring crates that a
/// light layer goes without, and with `e2e-source` on, the tests of an app without it do not run.
const RELEASE_FEATURES: &[(&str, &str)] = &[
    ("ravenrs-app", "live"),
    ("ravenrs-e2e", "e2e-source"),
    ("ravenrs-e2e-wire", "e2e-source"),
    ("ravenrs-pagamento", "http"),
    ("ravenrs-pagamento", "serial"),
    ("ravenrs-perifericos", "http"),
    ("ravenrs-widgets", "live"),
];

fn layer_features(folder: &str) -> Vec<String> {
    let mine = LAYER_FEATURES.iter().filter(|(layer, _)| *layer == folder);
    mine.flat_map(|(_, feature)| ["--features".to_owned(), (*feature).to_owned()]).collect()
}

/// The manifest of the layer that has `package`, from the lines of `camadas.py workspaces`.
fn layer_manifest(lines: &[String], package: &str) -> Result<String, crate::run::Failed> {
    lines
        .iter()
        .map(|line| folder_and_packages(line))
        .find(|(folder, own)| is_layer(folder) && own.contains(&package))
        .map(|(folder, _)| format!("{folder}/Cargo.toml"))
        .ok_or_else(|| failure(format!("{package} is in no layer of camadas.toml")))
}

/// `packages` grouped by the manifest of their layer, in the order of the layers.
fn by_layer(lines: &[String], packages: &[&str]) -> Result<Vec<(String, Vec<String>)>, crate::run::Failed> {
    let mut groups: Vec<(String, Vec<String>)> = Vec::new();
    for line in lines {
        let (folder, own) = folder_and_packages(line);
        let mine: Vec<String> =
            packages.iter().filter(|name| own.contains(name)).map(|name| (*name).to_owned()).collect();
        if is_layer(folder) && !mine.is_empty() {
            groups.push((format!("{folder}/Cargo.toml"), mine));
        }
    }
    Ok(groups)
}

/// The workspaces apart a check covers: those the change touches and, when something every package
/// builds with changed, every layer of the library too.
fn apart_for(check: &mut Check, all: bool) -> Result<Vec<String>, crate::run::Failed> {
    let touched = apart(check, false)?;
    if !all {
        return Ok(touched);
    }
    let mut lines: Vec<String> =
        apart(check, true)?.into_iter().filter(|line| is_layer(folder_and_packages(line).0)).collect();
    lines.extend(touched.into_iter().filter(|line| !is_layer(folder_and_packages(line).0)));
    Ok(lines)
}

/// A line of `camadas.py workspaces`: the folder, then its packages.
fn folder_and_packages(line: &str) -> (&str, Vec<&str>) {
    let mut words = line.split_whitespace();
    let folder = words.next().unwrap_or_default();
    (folder, words.collect())
}

/// rustfmt, clippy and, unless `lint`, the tests of each workspace apart that `folders` names.
/// Clippy for wasm32 on a browser application of [`WASM_APPS`], a workspace of its own: the whole
/// workspace, or only the packages [`WASM_APPS`] names when the rest is not for the browser.
fn clippy_wasm_app(check: &mut Check, folder: &str) -> Done {
    let manifest = format!("{folder}/Cargo.toml");
    let mut args = vec!["clippy", "--manifest-path", &manifest];
    for package in wasm_packages(folder) {
        args.extend(["-p", package]);
    }
    args.extend(["--target", "wasm32-unknown-unknown", "--", "-D", "warnings"]);
    check.run("cargo", &args)
}

/// The packages of `folder` that [`WASM_APPS`] builds for the browser; none means all of them.
fn wasm_packages(folder: &str) -> &'static [&'static str] {
    WASM_APPS.iter().find(|(app, _)| *app == folder).map_or(&[], |(_, packages)| *packages)
}

fn is_wasm_app(folder: &str) -> bool {
    WASM_APPS.iter().any(|(app, _)| *app == folder)
}

fn check_apart(check: &mut Check, lines: &[String], with_tests: bool) -> Done {
    let mut folders = Vec::new();
    for line in lines {
        let (folder, own) = folder_and_packages(line);
        folders.push(folder.to_owned());
        let manifest = format!("{folder}/Cargo.toml");
        let mut on = vec!["--manifest-path".to_owned(), manifest.clone(), "--workspace".to_owned()];
        on.extend(layer_features(folder));
        check.step(&format!(
            "{folder}, a workspace of its own: rustfmt, clippy{}",
            if with_tests { ", tests" } else { "" }
        ));
        // Only its own packages: `--all` would also format every path dependency, the library.
        let mut fmt = vec!["fmt", "--check", "--manifest-path", manifest.as_str()];
        for package in &own {
            fmt.extend(["-p", package]);
        }
        check.run("cargo", &fmt)?;
        clippy(check, &on)?;
        if let Some((_, package)) = LINTED.iter().find(|(linted, _)| *linted == folder) {
            lint_example(check, folder, package)?;
        }
        // A browser application is checked for wasm32 too, before the pull request and not only in
        // the release: its web entry builds only there.
        if is_wasm_app(folder) {
            check.step(&format!("{folder}: clippy (wasm32)"));
            clippy_wasm_app(check, folder)?;
        }
        if with_tests {
            // A layer of the library has doctests; an application, none worth the build.
            tests(check, &on, if is_layer(folder) { None } else { Some(&[]) })?;
        }
    }
    if folders.iter().any(|folder| SHOWCASE.contains(&folder.as_str())) {
        showcase(check)?;
    }
    Ok(())
}

/// `cargo xtask lint`: the fastest loop, with no tests at all. Formatting, the cheap checks and
/// clippy on the packages changed, the same as `dev` up to its tests. It never stands in for a
/// gate: the tests are `dev`'s while working and `pr`'s before a merge.
pub fn lint(check: &mut Check) -> Result<&'static str, crate::run::Failed> {
    cheap(check)?;
    let selection = select(check)?;
    let touched_apart = apart_for(check, selection.all)?;
    check_apart(check, &touched_apart, false)?;
    if selection.all {
        println!("something every package builds with changed: clippy on the whole workspace");
        check.mode = "lint, ALL".to_owned();
        check.step("clippy (native), the whole workspace");
        clippy(check, &["--workspace".to_owned()])?;
        return Ok("Lint passed, no tests run (before the pull request: cargo xtask pr)");
    }
    if selection.touched.is_empty() {
        println!("no package changed against {}: nothing to lint", base_name());
        return Ok("Lint passed");
    }
    println!("changed: {}", selection.touched.join(" "));
    check.step("clippy (native), on the packages changed");
    clippy(check, &packages(&selection.touched))?;
    Ok(
        "Lint passed, no tests run (before a commit: cargo xtask dev; before the pull request: cargo xtask pr)",
    )
}

/// `cargo xtask dev`: while working, before a commit. Formatting, the cheap checks, then clippy,
/// the tests and the doctests of the packages changed only. Their dependents, the design system
/// and the public API are the pull request's.
pub fn dev(check: &mut Check) -> Result<&'static str, crate::run::Failed> {
    cheap(check)?;
    let selection = select(check)?;
    let touched_apart = apart_for(check, selection.all)?;
    check_apart(check, &touched_apart, true)?;
    if selection.all {
        println!("something every package builds with changed: clippy proves the whole workspace compiles;");
        println!("its tests are the pull request's (cargo xtask pr)");
        check.mode = "dev, ALL".to_owned();
        check.step("clippy (native), the whole workspace");
        clippy(check, &["--workspace".to_owned()])?;
        return Ok("Dev checks passed (the tests: cargo xtask pr)");
    }
    if selection.touched.is_empty() {
        println!("no package changed against {}: nothing to build", base_name());
        return Ok("Dev checks passed");
    }
    println!("changed: {}", selection.touched.join(" "));
    println!(
        "left to cargo xtask pr: the {} other packages it reaches",
        selection.reached.len().saturating_sub(selection.touched.len())
    );
    let touched = packages(&selection.touched);
    check.step("clippy (native), on the packages changed");
    clippy(check, &touched)?;
    check.step("tests, on the packages changed");
    let documented: Vec<String> =
        selection.documented.iter().filter(|name| selection.touched.contains(name)).cloned().collect();
    tests(check, &touched, Some(documented.as_slice()))?;
    Ok("Dev checks passed (for the pull request: cargo xtask pr)")
}

fn base_name() -> String {
    std::env::var("CHECK_BASE").unwrap_or_else(|_| "origin/master".to_owned())
}

/// `cargo xtask pr`: the pull request's gate. Clippy on every package the change reaches, at any
/// depth; the tests of the packages changed and of their direct dependents; the design system and
/// the public API when the change reaches them.
pub fn pr(check: &mut Check) -> Result<&'static str, crate::run::Failed> {
    check.step("the change is told in a note of its own, in changelog.d (#1151)");
    crate::changelog::pull_request(check, &base_name())?;
    cheap(check)?;
    let selection = select(check)?;
    let touched_apart = apart_for(check, selection.all)?;
    check_apart(check, &touched_apart, true)?;
    if !touched_apart.iter().any(|line| folder_and_packages(line).0 == BOOK) {
        book_rules(check)?;
    }
    if selection.all {
        println!("something every package builds with changed: the whole workspace");
        check.mode = "pr, ALL".to_owned();
        lint_examples(check)?;
        public_api(check)?;
        check.step("clippy (native), the whole workspace");
        clippy(check, &["--workspace".to_owned()])?;
        check.step("tests, the whole workspace");
        tests(check, &["--workspace".to_owned()], None)?;
        return Ok("Pull request checks passed (before a release: cargo xtask release)");
    }
    if selection.lint {
        lint_examples(check)?;
    }
    // rustdoc on nightly takes a while: only when the change reaches the facade it reads, which
    // only the core's and the widgets' layers do (#1086).
    if touched_apart
        .iter()
        .any(|line| ["camadas/nucleo", "camadas/widgets"].contains(&folder_and_packages(line).0))
    {
        public_api(check)?;
    }
    let showcase_checked = touched_apart.iter().any(|line| SHOWCASE.contains(&folder_and_packages(line).0));
    if !showcase_checked && design_reached(check) {
        design_system(check)?;
    }
    if selection.reached.is_empty() {
        println!("no package changed against {}: nothing to build", base_name());
        return Ok("Pull request checks passed");
    }
    println!("changed:         {}", selection.touched.join(" "));
    println!("tested:          {}", selection.tested.join(" "));
    println!("linted, at most: {}", selection.reached.join(" "));
    if !selection.deferred.is_empty() {
        // Their tests would compile the local AI or the video encoder the change does not touch (#348).
        println!("tested in cargo xtask release: {}", selection.deferred.join(" "));
    }
    check.step("clippy (native), on every package the change reaches");
    clippy(check, &packages(&selection.reached))?;
    check.step("tests, on the packages changed and their direct dependents");
    tests(check, &packages(&selection.tested), Some(selection.documented.as_slice()))?;
    Ok("Pull request checks passed (before a release: cargo xtask release)")
}

/// The crates the wasm32 clippy covers together.
const WASM: &[&str] = &[
    "ravenrs",
    "ravenrs-widgets",
    "ravenrs-widgets-base",
    "ravenrs-widgets-kit",
    "ravenrs-widgets-grid",
    "ravenrs-widgets-lists",
    "ravenrs-widgets-scheduler",
    "ravenrs-widgets-dock",
    "ravenrs-widgets-imaging",
    "ravenrs-widgets-charts",
    "ravenrs-widgets-chat",
    "ravenrs-platform-web",
    "ravenrs-report",
    "ravenrs-report-pdf",
    "ravenrs-report-xlsx",
    "ravenrs-report-viewer",
    "ravenrs-grid-export",
    "ravenrs-app",
    "ravenrs-app-i18n",
    "ravenrs-app-a11y",
    "ravenrs-app-ui",
    "ravenrs-app-remote",
    "ravenrs-app-library",
    "ravenrs-app-report",
    "ravenrs-report-designer",
    "ravenrs-sheet",
    "ravenrs-spreadsheet",
    "ravenrs-barcode",
    "ravenrs-progress",
    "ravenrs-pos",
    "ravenrs-report-label",
];

/// The applications built for the browser, each in its own workspace (#1084).
/// A workspace with server and command-line packages names only the ones for the browser.
const WASM_APPS: &[(&str, &[&str])] = &[
    ("tools/raven-feature-center", &[]),
    ("examples/component-gallery", &[]),
    ("examples/quick-app", &[]),
    ("examples/quick-plan", &[]),
    ("examples/calculator", &[]),
    ("examples/hello-world", &[]),
    ("tools/raven-report-designer", &[]),
    ("examples/spreadsheet", &[]),
    ("examples/tutorial-tasks", &[]),
    ("examples/tasks-sqlite", &[]),
    ("examples/lista-fixa-cockpit", &[]),
    // The panel only: the server, the agent and the plugins run on the machine (#1219).
    ("tools/raven-pennyworth", &["rpw-painel"]),
];

/// On their own: together with the rest, Cargo unifies features and rand_core asks for getrandom.
const WASM_ALONE: &[&str] = &["ravenrs-dfe", "ravenrs-nfe", "ravenrs-nfse", "ravenrs-pagamento"];

/// What the minimum Rust version does not build.
const NOT_ON_MSRV: &[&str] = &[
    "ravenrs-movie-video",
    // The motion-graphics engine of EffectCraft asks for 1.95 (#1283).
    "ravenrs-effects",
    "ravenrs-sheet",
    "ravenrs-pdf",
    "ravenrs-word",
    "ravenrs-deck",
    "ravenrs-app-testkit",
    "ravenrs-spreadsheet",
    "ravenrs-app-sqlite",
    "ravenrs-flows-runtime",
];

/// The workspaces apart that the minimum Rust version does not build. Raven Pennyworth asks for 1.89.
const NOT_ON_MSRV_APART: &[&str] = &[
    "tools/raven-feature-center",
    "examples/component-gallery",
    "tools/raven-channel-video",
    "examples/tasks-sqlite",
    "examples/spreadsheet",
    "examples/raven-flows",
    "examples/mini-pdv",
    "examples/calculator",
    "examples/hello-world",
    "examples/quick-app",
    "examples/quick-plan",
    "tools/raven-report-designer",
    "examples/grid-poc",
    "examples/family-finance",
    "crates/ravenrs-perf",
    "tools/raven-pennyworth",
    // Embeds ravenrs-effects, which asks for 1.95 (#1283).
    "tools/ravenrs-effects-video-cli",
];

/// What the API docs leave out: applications, whose docs nobody reads.
const NOT_DOCUMENTED: &[&str] = &["xtask"];

/// The examples whose web build the site publishes.
const WEB: &[&str] = &[
    "hello-world",
    "calculator",
    "quick-app",
    "quick-plan",
    "raven-feature-center",
    "component-gallery",
    "raven-report-designer",
];

fn with_flag(flag: &str, names: &[&str]) -> Vec<String> {
    names.iter().flat_map(|name| [flag.to_owned(), (*name).to_owned()]).collect()
}

/// `cargo xtask release`: before a release, everything. The whole workspace and all its tests,
/// wasm32, optional features, the minimum Rust version, dependencies, API docs and the web builds.
/// Benchmarks and the performance gate only with RAVENRS_GATE=1.
pub fn release(check: &mut Check) -> Result<&'static str, crate::run::Failed> {
    check.step("no note is left in changelog.d (#1151)");
    crate::changelog::none_left(&check.root)?;
    cheap(check)?;
    lint_examples(check)?;
    public_api(check)?;

    // A warning, not a failure: a light package loose in an expensive layer (#1096).
    check.step("no light package sits loose in an expensive layer");
    check.run(PYTHON, &["scripts/camadas.py", "pesos"])?;

    // Every workspace, in the order of camadas.toml (#1087): the library's layers, the root (the
    // tooling, W14), then the showcase, Raven Pennyworth and the applications.
    let every_apart = apart(check, true)?;
    let (layers, above): (Vec<String>, Vec<String>) =
        every_apart.iter().cloned().partition(|line| is_layer(folder_and_packages(line).0));
    check_apart(check, &layers, true)?;
    check.step("clippy (native), the root: the tooling (W14)");
    clippy(check, &["--workspace".to_owned()])?;
    check_apart(check, &above, true)?;
    // The library's packages are in their layers' workspaces (#1086): `-p` goes to the layer's manifest.
    let layer = |package: &str| layer_manifest(&every_apart, package);

    check.step("CLI templates: every model and target compiles");
    check.run("cargo", &["test", "-p", "cargo-ravenrs", "--test", "cli", "--", "--ignored"])?;

    check.step("clippy (wasm32)");
    for list in [WASM, WASM_ALONE] {
        for (manifest, names) in by_layer(&every_apart, list)? {
            let mut args = vec!["clippy".to_owned(), "--manifest-path".to_owned(), manifest];
            args.extend(packages(&names));
            args.extend(["--target", "wasm32-unknown-unknown", "--", "-D", "warnings"].map(str::to_owned));
            check.run("cargo", &strs(&args))?;
        }
    }
    for (folder, _) in WASM_APPS {
        clippy_wasm_app(check, folder)?;
    }

    check.step("tests: unit, behavior, property, doc, GPU pixel and golden-image (GPU tests skip without an adapter)");
    tests(check, &["--workspace".to_owned()], None)?;

    check.step("ravenrs-dfe and ravenrs-nfe with the real network code, against local servers only");
    let fiscal = layer("ravenrs-dfe")?;
    check.run(
        "cargo",
        &["test", "--manifest-path", &fiscal, "-p", "ravenrs-dfe", "-p", "ravenrs-nfe", "--all-features"],
    )?;

    check.step("tests: the optional features that no layer turns on");
    for &(package, feature) in RELEASE_FEATURES {
        let manifest = layer(package)?;
        let on = ["--manifest-path", manifest.as_str(), "-p", package, "--features", feature];
        tests(check, &on.map(str::to_owned), Some(&[]))?;
    }

    check.step("optional features are optional");
    let platform = layer("ravenrs")?;
    check.run("cargo", &["check", "--manifest-path", &platform, "-p", "ravenrs", "--no-default-features"])?;
    let families = [
        "ravenrs-widgets-base",
        "ravenrs-widgets-kit",
        "ravenrs-widgets-grid",
        "ravenrs-widgets-lists",
        "ravenrs-widgets-scheduler",
        "ravenrs-widgets-dock",
        "ravenrs-widgets-imaging",
        "ravenrs-widgets-charts",
        "ravenrs-widgets-chat",
        "ravenrs-widgets",
    ];
    let mut args = vec!["check".to_owned(), "--manifest-path".to_owned(), layer("ravenrs-widgets")?];
    args.extend(with_flag("-p", &families));
    args.push("--no-default-features".to_owned());
    check.run("cargo", &strs(&args))?;
    let tree = check.output(
        "cargo",
        &["tree", "--manifest-path", &platform, "-p", "ravenrs", "--no-default-features", "-e", "normal"],
    )?;
    if tree.lines().any(|line| line.contains("ravenrs-graphics") || line.contains("tiny-skia")) {
        return Err(failure("an app without the charts feature must not build the rasterizer"));
    }

    check.step("minimum supported Rust version (1.88)");
    let toolchains = check.output("rustup", &["toolchain", "list"]).unwrap_or_default();
    if toolchains.lines().any(|line| line.starts_with("1.88")) {
        check.run("cargo", &["+1.88", "check", "--workspace"])?;
        for line in &every_apart {
            let (folder, own) = folder_and_packages(line);
            if NOT_ON_MSRV_APART.contains(&folder) {
                continue;
            }
            let manifest = format!("{folder}/Cargo.toml");
            let mut args = ["+1.88", "check", "--workspace", "--manifest-path", manifest.as_str()]
                .map(str::to_owned)
                .to_vec();
            let left_out: Vec<&str> = NOT_ON_MSRV.iter().copied().filter(|name| own.contains(name)).collect();
            args.extend(with_flag("--exclude", &left_out));
            check.run("cargo", &strs(&args))?;
        }
    } else {
        println!("skipped: install it with 'rustup toolchain install 1.88'");
    }

    check.step("dependencies: advisories, licenses, sources (cargo-deny)");
    if check.output("cargo", &["deny", "--version"]).is_ok() {
        check.run("cargo", &["deny", "check"])?;
        for line in every_apart.iter().filter(|line| is_layer(folder_and_packages(line).0)) {
            let manifest = format!("{}/Cargo.toml", folder_and_packages(line).0);
            // The root's policy: a layer's folder has no deny.toml of its own.
            check.run("cargo", &["deny", "--manifest-path", &manifest, "--config", "deny.toml", "check"])?;
        }
    } else {
        println!("skipped: install it with 'cargo install cargo-deny --locked'");
    }

    check.step("every example downloads from the playground as a project that builds");
    check.run(
        "cargo",
        &[
            "test",
            "--manifest-path",
            "examples/component-gallery/Cargo.toml",
            "--test",
            "suite",
            "projects::",
            "--",
            "--ignored",
        ],
    )?;

    if std::env::var("RAVENRS_GATE").is_ok_and(|v| v == "1") {
        check.step("benchmarks compile");
        check.run("cargo", &["bench", "--workspace", "--no-run", "--quiet"])?;
        for line in every_apart.iter().filter(|line| is_layer(folder_and_packages(line).0)) {
            let manifest = format!("{}/Cargo.toml", folder_and_packages(line).0);
            check.run(
                "cargo",
                &["bench", "--manifest-path", &manifest, "--workspace", "--no-run", "--quiet"],
            )?;
        }
        check.step("performance gate: exact counters against perf/baseline.json");
        check.run(
            "cargo",
            &["run", "--release", "-q", "--manifest-path", "crates/ravenrs-perf/Cargo.toml", "--", "gate"],
        )?;
    }

    check.step("API docs (broken links fail)");
    let mut args = ["doc", "--no-deps", "--workspace", "--quiet"].map(str::to_owned).to_vec();
    args.extend(with_flag("--exclude", NOT_DOCUMENTED));
    let mut runs = vec![args];
    for line in every_apart.iter().filter(|line| is_layer(folder_and_packages(line).0)) {
        let (folder, _) = folder_and_packages(line);
        let mut args =
            ["doc", "--no-deps", "--workspace", "--quiet", "--manifest-path"].map(str::to_owned).to_vec();
        args.push(format!("{folder}/Cargo.toml"));
        args.extend(layer_features(folder));
        runs.push(args);
    }
    for args in runs {
        let mut doc = check.command("cargo", &strs(&args));
        doc.env("RUSTDOCFLAGS", "-D warnings");
        check.run_command(doc, "cargo", &strs(&args))?;
    }
    check.run(PYTHON, &["scripts/check-component-list.py"])?;

    check.step("web builds");
    for example in WEB {
        crate::web::build(check, example, &[])?;
    }
    Ok("All checks passed")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_selection_is_read_from_the_selector_as_it_writes_it() {
        let text = "ALL=0\nTOUCHED=\"ravenrs-widgets-base\"\nTESTED=\"ravenrs-widgets ravenrs-widgets-base\"\n\
                    DOCUMENTED=\"ravenrs-widgets-base\"\nREACHED=\"ravenrs ravenrs-widgets ravenrs-widgets-base\"\n\
                    LINT=0\nDEFERRED=\"\"\n";
        let selection = Selection::parse(text);
        assert!(!selection.all);
        assert_eq!(selection.touched, ["ravenrs-widgets-base"]);
        assert_eq!(selection.tested.len(), 2);
        assert_eq!(selection.reached.len(), 3);
        assert!(selection.deferred.is_empty());
        assert!(Selection::parse("ALL=1\n").all);
    }

    #[test]
    fn a_package_of_the_library_is_reached_through_its_layer() {
        let lines = [
            "camadas/nucleo ravenrs-core ravenrs-text".to_owned(),
            "camadas/widgets ravenrs-widgets ravenrs-widgets-base".to_owned(),
            "examples/hello-world hello-world".to_owned(),
        ];
        assert_eq!(layer_manifest(&lines, "ravenrs-widgets-base").unwrap(), "camadas/widgets/Cargo.toml");
        assert!(layer_manifest(&lines, "hello-world").is_err(), "an application is not a layer");
        let groups = by_layer(&lines, &["ravenrs-widgets", "ravenrs-core", "nowhere"]).unwrap();
        assert_eq!(
            groups,
            [
                ("camadas/nucleo/Cargo.toml".to_owned(), vec!["ravenrs-core".to_owned()]),
                ("camadas/widgets/Cargo.toml".to_owned(), vec!["ravenrs-widgets".to_owned()]),
            ]
        );
    }

    #[test]
    fn a_story_alone_brings_the_rules_of_the_component_book() {
        assert!(is_story("crates/ravenrs-widgets-charts/src/book/particle_field.rs"));
        assert!(is_story("crates/ravenrs-movie/src/book.rs"));
        assert!(is_story("tools/raven-test-studio/contrato.json"));
        assert!(!is_story("crates/ravenrs-widgets-charts/src/particle.rs"));
        assert!(!is_story("docs/QUALITY.md"));
        assert!(!is_story("examples/calculator/src/main.rs"));
    }

    #[test]
    fn the_rules_of_the_component_book_are_tests_of_its_suite() {
        // A filter of nextest that names a test no longer there runs one rule less and says nothing.
        let suite =
            std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("..").join(BOOK).join("tests/suite");
        let text =
            ["testable.rs", "export.rs"].map(|file| std::fs::read_to_string(suite.join(file)).unwrap());
        for rule in BOOK_RULES {
            assert!(text.iter().any(|file| file.contains(&format!("fn {rule}("))), "{rule}");
        }
    }

    #[test]
    fn a_test_behind_a_feature_runs_in_some_check() {
        // Cargo leaves it out without a word when nothing turns its feature on.
        let crates = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../crates");
        let mut behind = std::collections::BTreeSet::new();
        for package in std::fs::read_dir(&crates).unwrap().map(|entry| entry.unwrap().path()) {
            let manifest = std::fs::read_to_string(package.join("Cargo.toml")).unwrap_or_default();
            let on = manifest.lines().find(|line| line.starts_with("default = ")).unwrap_or_default();
            let name = package.file_name().unwrap().to_string_lossy().into_owned();
            for feature in features_of_tests(&package.join("tests")) {
                if !on.contains(&format!("\"{feature}\"")) {
                    behind.insert((name.clone(), feature));
                }
            }
        }
        assert!(!behind.is_empty(), "they are found");
        let layers = LAYER_FEATURES.iter().filter_map(|(_, named)| named.split_once('/'));
        // The release tests this one with every feature, against local servers.
        let network = ("ravenrs-nfe", "http");
        for (package, feature) in layers.chain(RELEASE_FEATURES.iter().copied()).chain([network]) {
            behind.remove(&(package.to_owned(), feature.to_owned()));
        }
        assert!(behind.is_empty(), "{behind:?}: add it to LAYER_FEATURES or to RELEASE_FEATURES");
    }

    /// The features that the tests in `folder` ask for, a whole file or a part of it.
    fn features_of_tests(folder: &std::path::Path) -> Vec<String> {
        let mut found = Vec::new();
        for path in std::fs::read_dir(folder).into_iter().flatten().map(|entry| entry.unwrap().path()) {
            if path.is_dir() {
                found.extend(features_of_tests(&path));
            } else if path.extension().is_some_and(|extension| extension == "rs") {
                let text = std::fs::read_to_string(&path).unwrap();
                let asked = |line: &&str| line.starts_with("#[cfg(") || line.starts_with("#![cfg(");
                for line in text.lines().map(str::trim_start).filter(asked) {
                    let pieces: Vec<&str> = line.split("feature = \"").collect();
                    for pair in pieces.windows(2).filter(|pair| !pair[0].ends_with("not(")) {
                        found.extend(pair[1].split('"').next().map(str::to_owned));
                    }
                }
            }
        }
        found
    }

    #[test]
    fn packages_become_one_flag_each() {
        assert_eq!(packages(&["a".to_owned(), "b".to_owned()]), ["-p", "a", "-p", "b"]);
    }
}
