//! The stories of `CodeEditor` (feature `code`). Written by hand: its example in the gallery
//! lives behind the same feature.

use std::rc::Rc;

use ravenrs_reactive::State;
use ravenrs_widgets_base::AnyView;
use ravenrs_widgets_base::book::{ArgType, ArgValue, Args, ComponentBook, Meta};

use crate::{CodeCompletion, CodeEditor, CodeLanguage, CompletionMatch};

const TOML: &str = "# The pipeline of a job.\n[[stages]]\nname = \"Testes\"\nsteps = [\"cargo test\", { sh = \"./e2e.sh\", timeout = \"5m\" }]\nretry = 2\nparallel = true\n";

const SOURCE: &str = "fn greet(name: &str) -> String {\n    // A comment, a string and a number.\n    format!(\"Hello, {name}! {}\", 42)\n}\n";

const JSON: &str = "{\n    \"name\": \"Ana\",\n    \"age\": 42,\n    \"active\": true,\n    \"tags\": [\"first\", null]\n}\n";

const SHELL: &str = "# Sends the build.\nfor file in dist/*; do\n    echo \"sending $file to ${HOST:-staging}\"\n    scp \"$file\" 'user@host:/srv' || exit 1\ndone\n";

thread_local! {
    /// 20,000 names, as the tables of a large database, made once and shared with every editor.
    static CATALOG: Rc<[CodeCompletion]> = {
        let modules = ["AP", "AR", "GL", "HR", "INV", "OM", "PO", "WIP"];
        let things = [
            "BATCHES", "HEADERS", "INVOICES", "ITEMS", "LINES", "ORDERS", "PAYMENTS", "PERIODS", "SITES", "TAXES",
        ];
        modules
            .iter()
            .flat_map(|module| things.iter().map(move |thing| (module, thing)))
            .flat_map(|(module, thing)| (1..=250).map(move |n| format!("{module}_{thing}_{n:03}")))
            .map(|name| CodeCompletion::new(name).detail("table"))
            .collect()
    };
}

fn render(args: &Args) -> AnyView {
    let (language, text) = match args.choice("language") {
        "Plain" => (CodeLanguage::Plain, SOURCE),
        "TOML" => (CodeLanguage::Toml, TOML),
        "JSON" => (CodeLanguage::Json, JSON),
        "Shell" => (CodeLanguage::Shell, SHELL),
        _ => (CodeLanguage::Rust, SOURCE),
    };
    let source = State::new(text.to_owned());
    let editor = CodeEditor::new(source.binding())
        .language(language)
        .line_numbers(args.bool("line_numbers"))
        .rows(args.number("rows") as usize)
        .read_only(args.bool("read_only"));
    if !args.bool("suggestions") {
        return Box::new(editor);
    }
    let way = match args.choice("completion_match") {
        "Contains" => CompletionMatch::Contains,
        "Words" => CompletionMatch::Words,
        _ => CompletionMatch::Prefix,
    };
    Box::new(
        editor
            // The names are there already: nothing to ask for.
            .on_complete(|_| {})
            .completions_shared(CATALOG.with(Rc::clone))
            .completion_match(way)
            .completion_limit(args.number("completion_limit") as usize),
    )
}

impl ComponentBook for CodeEditor {
    fn book() -> Meta {
        Meta::new("Forms/CodeEditor", render)
            .summary(
                "Edits code with colors, line numbers, completions and the problems marked where they are.",
            )
            .arg(ArgType::choice("language", &["Rust", "TOML", "JSON", "Shell", "Plain"], "Rust"))
            .arg(ArgType::bool("line_numbers", true))
            .arg(ArgType::number("rows", 12.0, 3.0, 40.0, 1.0))
            .arg(ArgType::bool("read_only", false))
            .arg(
                ArgType::bool("suggestions", false)
                    .description("Offers 20,000 names under the caret, on Ctrl+Space."),
            )
            .arg(
                ArgType::choice("completion_match", &["Prefix", "Contains", "Words"], "Prefix")
                    .description("Which suggestions fit the word being typed."),
            )
            .arg(
                ArgType::number("completion_limit", 50.0, 1.0, 200.0, 1.0)
                    .description("How many the list goes through before it says how many more fit."),
            )
            .story("Rust", Args::new())
            .story("TOML", Args::new().with("language", ArgValue::choice("TOML")))
            .story("JSON", Args::new().with("language", ArgValue::choice("JSON")))
            .story("Shell", Args::new().with("language", ArgValue::choice("Shell")))
            .story("Plain", Args::new().with("language", ArgValue::choice("Plain")))
            .story("Read only, no numbers", Args::new().with("read_only", true).with("line_numbers", false))
            .story(
                "Large catalog",
                Args::new()
                    .with("language", ArgValue::choice("Plain"))
                    .with("suggestions", true)
                    .with("completion_match", ArgValue::choice("Contains"))
                    .with("completion_limit", 10.0),
            )
            .story(
                "Large catalog, by the parts of a name",
                Args::new()
                    .with("language", ArgValue::choice("Plain"))
                    .with("suggestions", true)
                    .with("completion_match", ArgValue::choice("Words")),
            )
    }
}
