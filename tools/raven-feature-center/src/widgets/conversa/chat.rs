//! Chat: the text before the first message and its examples, what is sent by Enter, by the button
//! or by an example, an answer on its way that the button and Escape interrupt, and an answer with
//! marks, a link, a document and a button to hear it.
use ravenrs::prelude::*;

/// The control registered in the center.
pub const ID: &str = "ChatDemo";
/// The page's navigation caption.
pub const PAGE: &str = "Conversa";
/// The address in the answer.
pub const ADDRESS: &str = "https://alexkads.github.io/RavenRS/";

/// Every public feature of Chat on one page.
#[derive(Debug, Default)]
pub struct ChatPage;

impl View for ChatPage {
    fn build(&self, cx: &mut BuildCx<'_>) -> NodeId {
        let messages = cx.use_state(Vec::<ChatMessage>::new);
        let waiting = cx.use_state(|| false);
        let stoppable = cx.use_state(|| true);
        let stops = cx.use_state(|| 0_u32);
        let said = cx.use_state(|| "Nada aconteceu ainda.".to_owned());

        let (asking, sent, heard, linked) = (waiting.clone(), said.clone(), said.clone(), said.clone());
        let mut chat = Chat::new(messages.binding())
            .placeholder("Pergunte algo")
            .intro("Quem responde é o aplicativo: aqui, o botão Chegar a resposta.")
            .examples(["Como eu começo?", "Onde fica o contrato?"])
            .busy(waiting.get())
            .on_send(move |text| {
                sent.set(format!("Enviado: {text}"));
                asking.set(true);
            })
            .on_listen(move |text| heard.set(format!("Ouvir: {text}")))
            .on_link(move |address| linked.set(format!("Link: {address}")));
        if stoppable.get() {
            let (count, answering) = (stops.clone(), waiting.clone());
            chat = chat.on_stop(move || {
                count.update(|n| *n += 1);
                answering.set(false);
            });
        }

        let (answers, arrived, opened) = (messages.clone(), waiting.clone(), said.clone());
        cx.child(
            &VStack::new((
                Text::new(PAGE).style(TextStyle::Title),
                Text::new(
                    "Enquanto a resposta não chega, nada é enviado, e o botão de enviar vira o de interromper. O Esc \
                     faz o mesmo. A conversa só avisa: quem para o modelo ou o processo é o aplicativo.",
                )
                .foreground(Semantic::InkMuted),
                HStack::new((
                    Toggle::new(stoppable.binding()).label("Pode interromper"),
                    Button::new("Chegar a resposta").style(ButtonStyle::Secondary).on_click(move || {
                        let open = opened.clone();
                        answers.update(|all| {
                            all.push(
                                ChatMessage::assistant(format!("Está em *Documentos*. O guia: {ADDRESS}"))
                                    .formatted()
                                    .media(
                                        ChatMedia::document("contrato.pdf")
                                            .size(240_000)
                                            .on_open(move || open.set("Documento aberto.".to_owned())),
                                    ),
                            );
                        });
                        arrived.set(false);
                    }),
                ))
                .spacing(16.0)
                .align(Align::Center)
                .wrap(),
                VStack::new((chat,)).height(420.0).align(Align::Stretch),
                Text::new("Eventos").style(TextStyle::Headline),
                Text::new(said.get()),
                Text::new(format!("Respostas interrompidas: {}", stops.get())).foreground(Semantic::InkMuted),
            ))
            .spacing(12.0)
            .padding(16.0)
            .max_width(720.0)
            .align(Align::Stretch),
        )
    }
}
