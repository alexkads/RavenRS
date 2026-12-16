//! The stories of `Chat`. Written by hand: the gallery's example keeps its messages inside a view
//! of its own, which the scaffold does not take apart.

use ravenrs_reactive::State;
use ravenrs_widgets_base::book::{ArgType, Args, ComponentBook, Meta};
use ravenrs_widgets_base::{AnyView, VStack};

use crate::{Chat, ChatMessage, ChatParticipant, ChatReceipt};

fn render(args: &Args) -> AnyView {
    if args.bool("team") {
        // The inbox of the team: the customer on the left, the bot and Ana on the right.
        let messages = State::new(vec![
            ChatMessage::from("customer", "Hi! Can I see yesterday's photos?"),
            ChatMessage::from("bot", "Here is the gallery of the Souza family").receipt(ChatReceipt::Read),
            ChatMessage::system("Ana took over · bot paused"),
            ChatMessage::from("ana", "She asked for a discount on the photo book").internal(),
            ChatMessage::from("ana", "I picked your favorites").receipt(ChatReceipt::Failed),
        ]);
        let chat = Chat::new(messages.binding())
            .participants([
                ChatParticipant::new("customer", "Maria"),
                ChatParticipant::new("bot", "Session bot"),
                ChatParticipant::new("ana", "Ana"),
            ])
            .viewer(args.text("viewer"))
            .controlled(true)
            .placeholder(args.text("placeholder"))
            .on_retry(|_| {});
        return Box::new(VStack::new((chat,)).height(460.0).width(420.0));
    }
    let messages = if args.bool("conversation") {
        vec![
            ChatMessage::person("Where are my files?"),
            ChatMessage::assistant("In *Documents*, sorted by the day you added them.").formatted(),
        ]
    } else {
        Vec::new()
    };
    let messages = State::new(messages);
    let chat = Chat::new(messages.binding())
        .placeholder(args.text("placeholder"))
        .intro(args.text("intro"))
        .examples(["How do I start?", "Where are my files?"])
        .busy(args.bool("busy"));
    let chat = if args.bool("on_stop") { chat.on_stop(|| {}) } else { chat };
    Box::new(VStack::new((chat,)).height(380.0).width(420.0))
}

impl ComponentBook for Chat {
    fn book() -> Meta {
        Meta::new("Forms/Chat", render)
            .summary(
                "A conversation: messages, a field to write, examples to start and an answer on its way.",
            )
            .arg(ArgType::text("placeholder", "Ask something"))
            .arg(ArgType::text(
                "intro",
                "It does not know who answers: yours adds to the messages, now or later.",
            ))
            .arg(
                ArgType::bool("conversation", false)
                    .description("Messages already there; off, the intro and the examples."),
            )
            .arg(ArgType::bool("busy", false).description("An answer on its way."))
            .arg(
                ArgType::bool("team", false)
                    .description("Three participants: the customer, a bot and someone on the team."),
            )
            .arg(ArgType::text("viewer", "ana").description("Whose messages go on the right, with team on."))
            .arg(
                ArgType::bool("on_stop", false)
                    .description("While an answer is on its way, the button that sends interrupts it."),
            )
            .story("Empty", Args::new())
            .story("Conversation", Args::new().with("conversation", true))
            .story("Answering", Args::new().with("conversation", true).with("busy", true))
            .story(
                "Answering, with a stop",
                Args::new().with("conversation", true).with("busy", true).with("on_stop", true),
            )
            .story("Team inbox", Args::new().with("team", true))
            .story("Customer side", Args::new().with("team", true).with("viewer", "customer"))
    }
}
