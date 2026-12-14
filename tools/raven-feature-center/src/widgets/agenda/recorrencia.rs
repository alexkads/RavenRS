//! `RecurrenceEditor`, every feature: the rule of a bill that repeats, edited in place, with the
//! days it falls on in the coming year and its iCalendar text.

use ravenrs::prelude::*;

/// The control's name, as the session knows it.
pub const ID: &str = "RecurrenceDemo";
/// The page's name, as the navigation shows it.
pub const PAGE: &str = "Repetição";

/// How many of the coming days the page lists.
const LISTED: usize = 6;

/// The first day of the bill, fixed so the page reads the same every time.
pub fn bill_start() -> Date {
    Date::new(2026, 11, 10).unwrap_or_else(|| unreachable!("a real date"))
}

fn written(day: Date) -> String {
    format!("{:02}/{:02}/{}", day.day(), day.month(), day.year())
}

/// The page: the rule, and what it comes to.
#[derive(Debug, Default)]
pub struct RecurrencePage;

impl View for RecurrencePage {
    fn build(&self, cx: &mut BuildCx<'_>) -> NodeId {
        let narrow = cx.viewport().width < 720.0;
        let rule = cx.use_state(|| RecurrenceRule::new(Frequency::Monthly).end(RecurrenceEnd::After(12)));
        let current = rule.get();
        let days = current.occurrences(bill_start(), bill_start(), bill_start().add_days(365));
        let coming: Vec<Text> = days.iter().take(LISTED).map(|day| Text::new(written(*day))).collect();

        let editor = VStack::new((
            Text::new("Conta de luz que se repete").style(TextStyle::Headline),
            Text::new(format!("Primeira em {}", written(bill_start())))
                .style(TextStyle::Caption)
                .foreground(Semantic::InkMuted),
            RecurrenceEditor::new(rule.binding(), bill_start()),
        ))
        .spacing(8.0)
        .width(if narrow { 327.0 } else { 420.0 })
        .align(Align::Stretch);
        let result = VStack::new((
            Text::new("Próximos vencimentos").style(TextStyle::Headline),
            VStack::new(coming).spacing(4.0).align(Align::Start),
            Text::new(format!("{} vencimentos em um ano", days.len())),
            Text::new(format!("iCalendar: {}", current.to_text()))
                .style(TextStyle::Caption)
                .foreground(Semantic::InkMuted),
        ))
        .spacing(8.0)
        .align(Align::Start);

        cx.child(
            &HStack::new((editor, result))
                .spacing(24.0)
                .wrap()
                .padding(if narrow { 0.0 } else { 16.0 })
                .align(Align::Start),
        )
    }
}
