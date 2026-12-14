//! `FlowLibrary`, every feature: the diagrams kept beside a canvas with their files, the sample an
//! empty library starts with, and the templates, with the form that asks for their parameters, the
//! diagram as it turns out while the person types, and a template made of the open diagram. What
//! happens is written on a line the tour reads.

use std::collections::BTreeMap;
use std::rc::Rc;

use ravenrs::core::{MemoryStorage, Storage};
use ravenrs::prelude::*;

/// The control's name, as the session knows it.
pub const ID: &str = "FlowLibraryDemo";
/// The page's name, as the navigation shows it.
pub const PAGE: &str = "Biblioteca de fluxos";

/// A message and what comes after it.
fn conversation(hello: &str, offer: &str) -> FlowGraph {
    FlowGraph::new()
        .node(FlowNode::new("oi", "message", hello, 0.0, 0.0).port(FlowPort::output("out")))
        .node(FlowNode::new("oferta", "message", offer, 264.0, 0.0).port(FlowPort::input("in")))
        .edge(FlowEdge::new("e1", FlowEndpoint::new("oi", "out"), FlowEndpoint::new("oferta", "in")))
}

/// The template of the page: two parameters, and an expression that only the run works out.
fn welcome() -> FlowTemplate {
    FlowTemplate::new(
        "Boas-vindas",
        conversation("Bem-vindo à {{ loja }}, {{ item.nome }}", "Use o cupom {{ cupom }} na {{ loja }}"),
    )
    .describe("Recebe quem escreve pela primeira vez")
    .tag("Vendas")
    .param("loja", "Nome da loja", "Minha loja")
    .param("cupom", "Cupom", "BEMVINDO10")
}

/// The titles of a diagram, in one line.
fn titles(graph: &FlowGraph) -> String {
    graph.nodes.iter().map(|node| node.title.as_str()).collect::<Vec<_>>().join(" → ")
}

/// A file with one title per line.
fn list_format() -> FlowFileFormat {
    FlowFileFormat::new(
        "Lista de títulos",
        "txt",
        |text| {
            let nodes = text.lines().filter(|line| !line.trim().is_empty()).enumerate();
            Ok(nodes.fold(FlowGraph::new(), |graph, (i, line)| {
                let y = 120.0 * f32::from(u16::try_from(i).unwrap_or(u16::MAX));
                graph.node(FlowNode::new(format!("n{i}"), "message", line.trim(), 0.0, y))
            }))
        },
        |graph, _| graph.nodes.iter().map(|node| format!("{}\n", node.title)).collect(),
    )
}

/// The page.
#[derive(Debug, Default)]
pub struct FlowLibraryPage;

impl View for FlowLibraryPage {
    fn build(&self, cx: &mut BuildCx<'_>) -> NodeId {
        let graph = cx.use_state(|| conversation("Pedido chegou", "Separar na Padaria Corvo"));
        let view = cx.use_state(FlowViewport::fit);
        let selection = cx.use_state(FlowSelection::default);
        let history = cx.use_state(FlowHistory::new);
        let storage = cx.use_state(|| Rc::new(MemoryStorage::default()) as Rc<dyn Storage>);
        let templates = cx.use_state(|| vec![welcome()]);
        let arrivals = cx.use_state(|| None::<FlowDocument>);
        // The template being filled in, and what was typed for it.
        let chosen = cx.use_state(|| None::<FlowTemplate>);
        let values = cx.use_state(ParamValues::new);
        // The diagram becoming a template, and the words marked in it.
        let marking = cx.use_state(|| None::<FlowDocument>);
        let words = cx.use_state(String::new);
        let key = cx.use_state(String::new);
        let said = cx.use_state(|| "Nada aconteceu ainda.".to_string());

        let notation = FlowNotation::new()
            .look("message", FlowKind::new(IconName::MessageCircle, "Mensagem"))
            .format(list_format());
        let narrow = cx.viewport().width < 720.0;
        let wide = if narrow { (cx.viewport().width - 96.0).max(240.0) } else { 620.0 };

        let (picked, fresh, told) = (chosen.clone(), values.clone(), said.clone());
        let (marked, asked) = (marking.clone(), said.clone());
        let library = FlowLibrary::new(graph.binding())
            .title("Meus fluxos")
            .width(260.0)
            .history(history.binding())
            .selection(selection.binding())
            .view(view.binding())
            .storage(storage.get())
            .key("fluxos-da-demonstracao")
            .notation(&notation)
            .format(FlowFileFormat::new(
                "Cópia do fluxo",
                "fluxo",
                |text| FlowGraph::from_json(text).map_err(|why| why.to_string()),
                |graph, _| graph.to_json(),
            ))
            .starter("Pedido simples", conversation("Pedido chegou", "Separar na Padaria Corvo"))
            .templates(templates.get())
            .on_use(move |template| {
                fresh.set(ParamValues::new());
                picked.set(Some(template.clone()));
                told.set(format!("Modelo escolhido: {}", template.name));
            })
            .on_save_template(move |document| {
                marked.set(Some(document.clone()));
                asked.set(format!("Fluxo a virar modelo: {}", document.name));
            })
            .arrivals(arrivals.binding());
        let canvas = FlowCanvas::new(graph.binding())
            .notation(&notation)
            .history(history.binding())
            .selection(selection.binding())
            .view(view.binding())
            .label("Fluxo aberto")
            .size(wide, 420.0);

        // What the app asks before a template becomes a diagram, with the diagram as it turns out.
        let assistant = chosen.get().map(|template| {
            let typed = values.get();
            let given: BTreeMap<String, String> = template
                .params()
                .iter()
                .filter_map(|param| {
                    let text = typed.get(&param.key)?.as_str()?;
                    (!text.trim().is_empty()).then(|| (param.key.clone(), text.to_owned()))
                })
                .collect();
            let fields = template
                .params()
                .iter()
                .map(|param| {
                    ParamField::new(param.key.clone(), param.label.clone(), ParamKind::Text).hint(format!(
                        "Aparece como {{{{{}}}}}. Textos: {}. Vazio: {}",
                        param.key,
                        template.uses(&param.key),
                        param.default
                    ))
                })
                .collect();
            let made = template.instantiate(&given);
            let (preview, line) = match &made {
                Ok(graph) => (graph.clone(), titles(graph)),
                Err(why) => (FlowGraph::new(), why.to_string()),
            };
            let (arrive, done, given_up) = (arrivals.clone(), chosen.clone(), chosen.clone());
            let name = template.name.clone();
            Box::new(
                VStack::new((
                    Text::new(format!("Usar o modelo {}", template.name)).style(TextStyle::Headline),
                    VStack::new((ParameterForm::new(fields, values.binding()).live(true),)).width(wide),
                    Text::new(format!("Prévia: {line}")),
                    FlowCanvas::new(Binding::constant(preview))
                        .notation(&notation)
                        .read_only(true)
                        .controls(false)
                        .minimap(false)
                        .label("Prévia do modelo")
                        .size(wide, 200.0),
                    HStack::new((
                        Button::new("Criar fluxo").disabled(made.is_err()).on_click(move || {
                            if let Ok(graph) = &made {
                                arrive.set(Some(FlowDocument {
                                    name: name.clone(),
                                    graph: graph.clone(),
                                    ..FlowDocument::default()
                                }));
                                done.set(None);
                            }
                        }),
                        Button::new("Desistir")
                            .style(ButtonStyle::Secondary)
                            .on_click(move || given_up.set(None)),
                    ))
                    .spacing(8.0),
                ))
                .spacing(12.0)
                .align(Align::Start),
            ) as AnyView
        });

        // Which words of the open diagram become a parameter.
        let marks = marking.get().map(|document| {
            let (list, done, told) = (templates.clone(), marking.clone(), said.clone());
            let (text, name) = (words.clone(), key.clone());
            Box::new(
                VStack::new((
                    Text::new("Salvar como modelo").style(TextStyle::Headline),
                    VStack::new((
                        FormField::new("Texto que muda", TextField::new(words.binding()))
                            .hint("Como está escrito no fluxo"),
                        FormField::new("Chave do campo", TextField::new(key.binding()))
                            .hint("O nome que fica entre as chaves"),
                    ))
                    .spacing(12.0)
                    .width(wide),
                    Button::new("Guardar modelo").on_click(move || {
                        let mark = FlowMark::new(text.get(), name.get());
                        match FlowTemplate::from_graph(
                            format!("Modelo de {}", document.name),
                            document.graph.clone(),
                            [mark],
                        ) {
                            Ok(template) => {
                                told.set(format!(
                                    "Modelo guardado: {}. Textos: {}",
                                    name.get(),
                                    template.uses(&name.get())
                                ));
                                list.update(|list| list.push(template));
                                done.set(None);
                            }
                            Err(why) => told.set(format!("Não deu para guardar: {why}")),
                        }
                    }),
                ))
                .spacing(12.0)
                .align(Align::Start),
            ) as AnyView
        });

        cx.child(
            &VStack::new((
                Text::new(PAGE).style(TextStyle::Title),
                Text::new(
                    "Os fluxos ficam guardados por nome. Os modelos aparecem sempre, e cada um pergunta o \
                     que é seu antes de virar um fluxo novo.",
                )
                .foreground(Semantic::InkMuted),
                HStack::new((library, canvas)).spacing(12.0).align(Align::Start).wrap(),
                assistant,
                marks,
                Text::new("Eventos").style(TextStyle::Headline),
                Text::new(said.get()),
                Text::new(format!("No quadro: {}", titles(&graph.get()))),
            ))
            .spacing(12.0)
            .padding(16.0)
            .align(Align::Start),
        )
    }
}
