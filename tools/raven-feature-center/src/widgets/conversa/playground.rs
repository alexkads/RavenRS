//! `Playground`, every feature: examples to choose, the code kept by the app, a button of the app's
//! own, a note, the download and the result that opens and closes, with the problems of the code
//! listed under it.

use ravenrs::prelude::*;

/// The control's name, as the session knows it.
pub const ID: &str = "PlaygroundDemo";
/// The page's name, as the navigation shows it.
pub const PAGE: &str = "Código que executa";

/// The examples of the playground, by name.
pub const EXAMPLES: [(&str, &str); 2] = [
    ("Saudação", "diga Olá, Raven\ndiga Tudo pronto"),
    ("Com erro", "diga Uma linha\ngrite Isso não existe"),
];

/// The playground's language: each line `diga <texto>` shows the text; anything else is a problem.
fn run(source: &str) -> Result<AnyView, Vec<CodeDiagnostic>> {
    let mut lines = Vec::new();
    let mut problems = Vec::new();
    for (i, line) in source.lines().enumerate() {
        match line.trim().strip_prefix("diga ") {
            Some(words) => lines.push(Text::new(words.to_owned())),
            None if line.trim().is_empty() => {}
            None => problems.push(
                CodeDiagnostic::error(i + 1, 1, line.trim().len(), "Comando desconhecido")
                    .hint("Comece a linha com `diga`"),
            ),
        }
    }
    if problems.is_empty() { Ok(Box::new(VStack::new(lines).spacing(4.0))) } else { Err(problems) }
}

/// The page.
#[derive(Debug, Default)]
pub struct PlaygroundPage;

impl View for PlaygroundPage {
    fn build(&self, cx: &mut BuildCx<'_>) -> NodeId {
        let source = cx.use_state(String::new);
        let example = cx.use_state(|| 0_usize);
        let said = cx.use_state(|| "Nada aconteceu ainda.".to_string());
        let narrow = cx.viewport().width < 720.0;
        let wide = if narrow { (cx.viewport().width - 32.0).max(240.0) } else { 760.0 };

        let (copied, saved) = (said.clone(), said.clone());
        let playground = Playground::new(run)
            .example(EXAMPLES[0].0, EXAMPLES[0].1)
            .example(EXAMPLES[1].0, EXAMPLES[1].1)
            .source(source.binding())
            .chosen_example(example.binding())
            .language(CodeLanguage::Plain)
            .file_name("roteiro.txt")
            .title("Roteiro")
            .note("Cada linha que começa com diga aparece no resultado.")
            .action("Contar as linhas", IconName::Sigma, move |code| {
                copied.set(format!("O roteiro tem {} linhas", code.lines().count()));
            })
            .download(move |code| {
                saved.set("Baixou o roteiro".into());
                Ok(("roteiro.txt".into(), code.as_bytes().to_vec()))
            })
            .output_open(!narrow)
            .height(if narrow { 420.0 } else { 360.0 });

        cx.child(
            &VStack::new((
                Text::new(PAGE).style(TextStyle::Title),
                VStack::new((playground,)).width(wide),
                Text::new(format!("Exemplo escolhido: {}", EXAMPLES[example.get().min(1)].0)),
                Text::new(said.get()),
            ))
            .spacing(12.0)
            .padding(if narrow { 0.0 } else { 16.0 })
            .align(Align::Start),
        )
    }
}
