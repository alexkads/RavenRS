//! Timeline: blocks along time on named tracks, every public feature on one page. A slideshow in
//! seconds with the click of each change of slide as marks on its own track, a marker on the
//! ruler, a stretch shaded and the playhead; blocks that move, are trimmed and selected; and a
//! session of an hour in minutes, fitted to the width, with a grid, stripes and the time at the
//! playhead. Each event writes what happened on a line.
use ravenrs::prelude::*;

/// The control registered in the center.
pub const ID: &str = "TimelineDemo";
/// The page's navigation caption.
pub const PAGE: &str = "Linha do tempo";

const MIN: u64 = 60_000;
/// How long each slide stays on the screen, in milliseconds.
const SLIDE: u64 = 5_000;

/// Every public feature of Timeline on one page.
#[derive(Debug, Default)]
pub struct TimelinePage;

impl View for TimelinePage {
    fn build(&self, cx: &mut BuildCx<'_>) -> NodeId {
        let position = cx.use_state(|| 2_000_u64);
        let selected: State<Option<u64>> = cx.use_state(|| None);
        let music = cx.use_state(|| (0_u64, 20_000_u64));
        let said = cx.use_state(|| "Nada aconteceu ainda.".to_owned());
        let chosen = selected.get();
        let (start, length) = music.get();
        let slides: Vec<TimelineItem> = (0..4_u64)
            .map(|i| {
                TimelineItem::new(i + 1, i * SLIDE, SLIDE, format!("Slide {}", i + 1))
                    .tone(Tone::Accent)
                    .selected(chosen == Some(i + 1))
            })
            .collect();
        // The click of each change of slide: a moment with no length, on its own track.
        let clacks: Vec<TimelineMarker> = (1..4_u64)
            .map(|i| TimelineMarker { at_ms: i * SLIDE, title: format!("Clack · slide {}", i + 1) })
            .collect();
        let slideshow = Timeline::new(vec![
            TimelineTrack::new("Slides", 44.0, slides),
            TimelineTrack::new(
                "Trilha",
                34.0,
                vec![TimelineItem::new(10, start, length, "Música").movable().trimmable()],
            ),
            TimelineTrack::new("Clack", 28.0, Vec::new()).icon(IconName::Music, Tone::Warning).marks(clacks),
        ])
        .markers(vec![TimelineMarker { at_ms: 10_000, title: "Metade".to_owned() }])
        .ranges(vec![TimelineRange {
            from_ms: 15_000,
            to_ms: 20_000,
            tone: Tone::Success,
            title: "Final".to_owned(),
        }])
        .position_ms(position.get())
        .pixels_per_second(40.0)
        .heads_width(120.0)
        .playhead_label(true)
        .on_seek({
            let (position, said) = (position.clone(), said.clone());
            move |ms| {
                position.set(ms);
                said.set(format!("Cabeça em {ms} ms"));
            }
        })
        .on_select({
            let (selected, said) = (selected.clone(), said.clone());
            move |id| {
                selected.set(Some(id));
                said.set(format!("Escolhido o bloco {id}"));
            }
        })
        .on_edit({
            let music = music.clone();
            move |edit| {
                let (start, length) = music.get();
                let next = match edit {
                    TimelineEdit::Moved { start_ms, .. } => (start_ms, length),
                    TimelineEdit::TrimmedStart { by_ms, .. } => {
                        let start = start.saturating_add_signed(by_ms);
                        (start, length.saturating_add_signed(-by_ms).max(500))
                    }
                    TimelineEdit::TrimmedEnd { by_ms, .. } => {
                        (start, length.saturating_add_signed(by_ms).max(500))
                    }
                    _ => (start, length),
                };
                // A line of its own: letting go also selects the block, and that writes the other one.
                music.set(next);
            }
        });
        let height = slideshow.total_height();
        let session = Timeline::new(vec![
            TimelineTrack::new(
                "Ler a issue",
                30.0,
                vec![TimelineItem::new(1, 0, 12 * MIN, "12 min").tone(Tone::Success)],
            ),
            TimelineTrack::new(
                "Escrever o código",
                30.0,
                vec![TimelineItem::new(2, 12 * MIN, 30 * MIN, "30 min").progress(0.6)],
            ),
            TimelineTrack::new(
                "Abrir o PR",
                30.0,
                vec![TimelineItem::new(3, 42 * MIN, 8 * MIN, "~8 min").planned()],
            ),
        ])
        .unit(TimeUnit::Minutes)
        .fit()
        .until_ms(60 * MIN)
        .grid(true)
        .striped(true)
        .playhead(true)
        .position_ms(30 * MIN)
        .playhead_label(true);
        cx.child(
            &VStack::new((
                Text::new(PAGE).style(TextStyle::Title),
                Text::new("Blocos ao longo do tempo em trilhas com nome: um diaporama em segundos, com o clack de cada troca de slide como marca na trilha, e uma sessão de uma hora em minutos, cabendo na largura.")
                    .foreground(Semantic::InkMuted),
                Text::new("Diaporama").style(TextStyle::Headline),
                slideshow,
                Text::new(format!("Altura: {height:.0} pt")),
                Text::new(said.get()),
                Text::new(format!("Música de {start} a {} ms", start + length)),
                Text::new("Sessão de uma hora").style(TextStyle::Headline),
                session,
            ))
            .spacing(12.0)
            .padding(16.0)
            .align(Align::Stretch),
        )
    }
}
