//! Chat: the text before the first message and its examples, what is sent by Enter, by the button
//! or by an example, an answer on its way that the button and Escape interrupt, and an answer with
//! marks, a link, a document and a button to hear it. And the same conversation from both sides:
//! the customer's phone and the team's inbox over one list of messages, each with its own viewer,
//! with names, a line of the conversation, a note of the team and where each message stands.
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

        // The same messages read from two places: kept by the page, never added twice.
        let shared = cx.use_state(|| {
            vec![
                ChatMessage::from("cliente", "Oi! Quero ver as fotos de ontem"),
                ChatMessage::from("bot", "Aqui está a galeria da Família Souza").receipt(ChatReceipt::Read),
                ChatMessage::system("Ana assumiu · bot pausado"),
                ChatMessage::from("ana", "Cliente pediu desconto no fotolivro").internal(),
                ChatMessage::from("ana", "Separei as suas favoritas").receipt(ChatReceipt::Failed),
            ]
        });
        let people = || {
            [
                ChatParticipant::new("cliente", "Maria"),
                ChatParticipant::new("bot", "Bot da sessão"),
                ChatParticipant::new("ana", "Ana"),
            ]
        };
        let side = |viewer: &'static str| {
            let (kept, line, again, retry_line) =
                (shared.clone(), said.clone(), shared.clone(), said.clone());
            let receipt = if viewer == "ana" { Some(ChatReceipt::Sent) } else { None };
            Chat::new(shared.binding())
                .participants(people())
                .viewer(viewer)
                .controlled(true)
                .placeholder("Escreva")
                .on_send(move |text| {
                    line.set(format!("{viewer} enviou: {text}"));
                    kept.update(|all| {
                        let message = ChatMessage::from(viewer, text);
                        all.push(match receipt {
                            Some(receipt) => message.receipt(receipt),
                            None => message,
                        });
                    });
                })
                .on_retry(move |index| {
                    retry_line.set(format!("De novo: a mensagem {}", index + 1));
                    again.update(|all| {
                        if let Some(message) = all.get_mut(index) {
                            *message =
                                ChatMessage::from("ana", message.text()).receipt(ChatReceipt::Delivered);
                        }
                    });
                })
        };
        let phone = side("cliente");
        let inbox = side("ana");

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
                Text::new("A mesma conversa dos dois lados").style(TextStyle::Headline),
                Text::new(
                    "À esquerda, o celular da cliente; à direita, a caixa de entrada da equipe. As duas leem a mesma lista, \
                     e quem acrescenta o que se envia é a página: nada entra duas vezes.",
                )
                .foreground(Semantic::InkMuted),
                HStack::new((
                    VStack::new((Text::new("Celular da Maria").style(TextStyle::Caption), phone))
                        .height(420.0)
                        .grow(1.0)
                        .align(Align::Stretch),
                    VStack::new((Text::new("Caixa de entrada da Ana").style(TextStyle::Caption), inbox))
                        .height(420.0)
                        .grow(1.0)
                        .align(Align::Stretch),
                ))
                .spacing(16.0)
                .align(Align::Stretch),
            ))
            .spacing(12.0)
            .padding(16.0)
            .max_width(720.0)
            .align(Align::Stretch),
        )
    }
}
