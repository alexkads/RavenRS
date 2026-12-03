//! CodeEditor: five languages colored by token, with the error of a JSON marked where it is, line
//! numbers, the caret read and moved from outside, undo from a button, suggestions, tips and going
//! to a definition answered by the app, a catalog of 20,000 names searched three ways with a limit,
//! and a read-only output that follows its end and fills the pane it is in.
use std::rc::Rc;

use ravenrs::prelude::*;

/// The control registered in the center.
pub const ID: &str = "CodeEditorDemo";
/// The page's navigation caption.
pub const PAGE: &str = "Código-fonte";

/// The languages it colors: their names, and a piece of each.
const LANGUAGES: [(&str, CodeLanguage, &str); 5] = [
    (
        "Rust",
        CodeLanguage::Rust,
        "/// Soma os preços.\nfn total(precos: &[f64]) -> f64 {\n  precos.iter().sum()\n}\n",
    ),
    ("TOML", CodeLanguage::Toml, "# O pacote.\n[package]\nname = \"loja\"\nedition = 2024\n"),
    (
        "JSON",
        CodeLanguage::Json,
        "{\n  \"cliente\": \"Ana\",\n  \"valor\": 150.5,\n  \"pago\": true,\n  \"cupom\": null\n}\n",
    ),
    (
        "Shell",
        CodeLanguage::Shell,
        "# Envia o que foi gerado.\nfor arquivo in dist/*; do\n  echo \"enviando $arquivo para ${DESTINO:-teste}\"\ndone\n",
    ),
    ("Texto", CodeLanguage::Plain, "Uma nota qualquer.\nSem cores.\n"),
];

/// The names of a large database: 20,000 of them.
fn catalog() -> Rc<[CodeCompletion]> {
    let modules = ["AP", "AR", "GL", "HR", "INV", "OM", "PO", "WIP"];
    let things = [
        "BATCHES", "HEADERS", "INVOICES", "ITEMS", "LINES", "ORDERS", "PAYMENTS", "PERIODS", "SITES", "TAXES",
    ];
    modules
        .iter()
        .flat_map(|module| things.iter().map(move |thing| (module, thing)))
        .flat_map(|(module, thing)| (1..=250).map(move |n| format!("{module}_{thing}_{n:03}")))
        .map(|name| CodeCompletion::new(name).detail("tabela"))
        .collect()
}

/// A text being edited, and what can be undone in it.
#[derive(Clone)]
struct Document {
    text: State<String>,
    history: State<TextHistory>,
}

/// Every public feature of CodeEditor on one page.
#[derive(Debug, Default)]
pub struct CodeEditorPage;

impl View for CodeEditorPage {
    fn build(&self, cx: &mut BuildCx<'_>) -> NodeId {
        let said = cx.use_state(|| "Nada aconteceu ainda.".to_owned());
        cx.child(
            &VStack::new((
                Text::new(PAGE).style(TextStyle::Title),
                Languages { said: said.clone() },
                LargeCatalog,
                Output,
                Text::new("Eventos").style(TextStyle::Headline),
                Text::new(said.get()),
            ))
            .spacing(12.0)
            .padding(16.0)
            .max_width(900.0)
            .align(Align::Stretch),
        )
    }
}

/// One editor over a text of each language.
struct Languages {
    said: State<String>,
}

impl View for Languages {
    fn build(&self, cx: &mut BuildCx<'_>) -> NodeId {
        let picked = cx.use_state(|| 0_usize);
        let documents = cx.use_state(|| {
            LANGUAGES.map(|(_, _, text)| Document {
                text: State::new(text.to_owned()),
                history: State::new(TextHistory::new()),
            })
        });
        let numbers = cx.use_state(|| true);
        let locked = cx.use_state(|| false);
        let caret = cx.use_state(|| Cursor::at(0));
        let focus = cx.use_state(|| false);
        let offered = cx.use_state(Vec::<CodeCompletion>::new);
        let tip = cx.use_state(|| None::<String>);

        let at = picked.get().min(LANGUAGES.len() - 1);
        let (name, language, _) = LANGUAGES[at];
        let Document { text, history } = documents.peek()[at].clone();
        let (asked, offers) = (self.said.clone(), offered.clone());
        let (tips, went) = (tip.clone(), self.said.clone());
        let mut editor = CodeEditor::new(text.binding())
            .label(format!("Código em {name}"))
            .language(language)
            .line_numbers(numbers.get())
            .read_only(locked.get())
            .indent(2)
            .rows(8)
            .caret(caret.clone())
            .focus_request(focus.clone())
            .history(history.clone())
            .on_complete(move |at| {
                asked.set(format!("Sugestões pedidas na posição {at}."));
                offers.set(vec![
                    CodeCompletion::new("iter").detail("fn(&self) -> Iter").insert("iter()"),
                    CodeCompletion::new("is_empty").detail("fn(&self) -> bool").insert("is_empty()"),
                ]);
            })
            .completions(offered.get())
            .on_hover(move |at| tips.set(Some(format!("O que está na posição {at}."))))
            .hover(tip.get())
            .on_go_to(move |at| went.set(format!("Ir à definição do que está na posição {at}.")));
        if language == CodeLanguage::Rust {
            editor = editor.diagnostics(vec![CodeDiagnostic::warning(3, 3, 6, "`precos` pode estar vazio")]);
        }

        let (line, column) = line_and_column(&text.get(), caret.get().caret);
        let (second, to, take) = (text.clone(), caret.clone(), focus.clone());
        let can_undo = history.with(TextHistory::can_undo);
        let undo = move || {
            let (mut now, mut cursor) = (text.get(), caret.get());
            let mut undone = false;
            history.update(|steps| undone = steps.undo(&mut now, &mut cursor));
            if undone {
                text.set(now);
                caret.set(cursor);
            }
        };
        cx.child(
            &VStack::new((
                Text::new(
                    "Cada tipo de palavra tem a cor dele. No JSON, o editor marca sozinho onde o texto deixa de ser \
                     JSON. Ctrl+Espaço pede sugestões, F12 vai à definição, e parar o mouse sobre o código mostra uma dica.",
                )
                .foreground(Semantic::InkMuted),
                HStack::new((
                    SegmentedControl::new(picked.binding(), LANGUAGES.map(|(name, _, _)| name)).label("Linguagem"),
                    Toggle::new(numbers.binding()).label("Números das linhas"),
                    Toggle::new(locked.binding()).label("Só leitura"),
                ))
                .spacing(16.0)
                .align(Align::Center)
                .wrap(),
                editor,
                HStack::new((
                    Button::new("Ir para a linha 2").style(ButtonStyle::Secondary).on_click(move || {
                        to.set(Cursor::at(offset_of(&second.get(), 2, 1)));
                        take.set(true);
                    }),
                    Button::new("Desfazer").style(ButtonStyle::Ghost).disabled(!can_undo).on_click(undo),
                    Text::new(format!("Linha {line}, coluna {column}")).foreground(Semantic::InkMuted),
                ))
                .spacing(12.0)
                .align(Align::Center)
                .wrap(),
            ))
            .spacing(12.0)
            .align(Align::Stretch),
        )
    }
}

/// A list of 20,000 names made once, searched as the person types.
struct LargeCatalog;

impl View for LargeCatalog {
    fn build(&self, cx: &mut BuildCx<'_>) -> NodeId {
        let names = cx.use_state(catalog).get();
        let query = cx.use_state(|| "SELECT * FROM ".to_owned());
        let way = cx.use_state(|| 0_usize);
        let short = cx.use_state(|| false);
        let found_by = match way.get() {
            0 => CompletionMatch::Prefix,
            1 => CompletionMatch::Contains,
            _ => CompletionMatch::Words,
        };
        cx.child(
            &VStack::new((
                Text::new("Sugestões de um catálogo grande").style(TextStyle::Headline),
                Text::new(
                    "São 20 mil nomes numa lista só, que o editor não copia. Ctrl+Espaço abre, e a última linha diz \
                     quantos ficaram de fora. Contém acha LINES em PO_LINES_001, e Partes do nome acha com pol001.",
                )
                .foreground(Semantic::InkMuted),
                HStack::new((
                    SegmentedControl::new(way.binding(), ["Começa com", "Contém", "Partes do nome"])
                        .label("Como a palavra acha a sugestão"),
                    Toggle::new(short.binding()).label("No máximo 10"),
                ))
                .spacing(16.0)
                .align(Align::Center)
                .wrap(),
                CodeEditor::new(query.binding())
                    .label("Consulta")
                    .language(CodeLanguage::Plain)
                    .line_numbers(false)
                    .rows(3)
                    // The names are all there already: nothing to ask for.
                    .on_complete(|_| {})
                    .completions_shared(names)
                    .completion_match(found_by)
                    .completion_limit(if short.get() { 10 } else { 50 }),
            ))
            .spacing(12.0)
            .align(Align::Stretch),
        )
    }
}

/// What a program prints, following its end in a pane of a fixed height.
struct Output;

impl View for Output {
    fn build(&self, cx: &mut BuildCx<'_>) -> NodeId {
        let printed = cx.use_state(|| (1..=40).map(|n| format!("linha {n}\n")).collect::<String>());
        let count = cx.use_state(|| 40_u32);
        let more = printed.clone();
        cx.child(
            &VStack::new((
                Text::new("Saída que segue o fim").style(TextStyle::Headline),
                VStack::new((CodeEditor::new(printed.binding())
                    .label("Saída")
                    .language(CodeLanguage::Plain)
                    .line_numbers(false)
                    .read_only(true)
                    .follow_end(true)
                    .fill(),))
                .height(140.0)
                .align(Align::Stretch),
                HStack::new((Button::new("Chegar linha").style(ButtonStyle::Secondary).on_click(
                    move || {
                        count.update(|n| *n += 1);
                        more.update(|text| text.push_str(&format!("linha {}\n", count.get())));
                    },
                ),)),
            ))
            .spacing(12.0)
            .align(Align::Stretch),
        )
    }
}
