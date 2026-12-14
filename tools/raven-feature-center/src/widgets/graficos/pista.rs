//! `TrackMap`, every feature: the release of an app as a lap of a circuit, stretch by stretch, with
//! the marker that goes on, a ghost of the plan, flags, the pit, the weather and the end of the
//! lap; the same track from a camera that rides the marker; and a delivery route that does not
//! close, told by the clock of its stretches. Every event writes what happened in a line.

use ravenrs::prelude::*;

/// The control's name, as the session knows it.
pub const ID: &str = "TrackMapDemo";
/// The page's name, as the navigation shows it.
pub const PAGE: &str = "Pista";

/// The steps of the release, in order: name, weight, how hard, and what it takes.
pub const STEPS: [(&str, f32, f32, &str); 5] = [
    ("Planejar", 8.0, 0.2, "2 h"),
    ("Construir", 16.0, 0.8, "6 h"),
    ("Testar", 10.0, 0.5, "3 h"),
    ("Revisar", 7.0, 0.3, "1 h"),
    ("Publicar", 12.0, 0.1, "20 min"),
];
/// The flags of the picker, in order.
pub const FLAGS: [&str; 5] = ["Verde", "Amarela", "Vermelha", "Azul", "Quadriculada"];
/// The weather of the picker, in order.
pub const WEATHERS: [&str; 3] = ["Seco", "Nublado", "Chuva"];
/// The stops of the route, with the minute each begins and ends.
pub const STOPS: [(&str, f64, f64); 3] =
    [("Depósito", 0.0, 10.0), ("Centro", 10.0, 35.0), ("Praia", 35.0, 60.0)];

fn heading(text: &str) -> Text {
    Text::new(text.to_owned()).style(TextStyle::Headline)
}

fn flag_of(index: usize) -> Flag {
    match index {
        0 => Flag::Green,
        1 => Flag::Yellow,
        2 => Flag::Red,
        3 => Flag::Blue,
        _ => Flag::Checkered,
    }
}

fn flag_name(flag: Flag) -> &'static str {
    (0..FLAGS.len()).find(|i| flag_of(*i) == flag).map_or("?", |i| FLAGS[i])
}

/// The release with the first `done` steps behind.
fn release(done: usize) -> Vec<TrackSegment> {
    STEPS
        .iter()
        .enumerate()
        .map(|(i, (name, weight, difficulty, takes))| {
            let state = match i.cmp(&done) {
                std::cmp::Ordering::Less => SegmentState::Done,
                std::cmp::Ordering::Equal => SegmentState::Current,
                std::cmp::Ordering::Greater => SegmentState::Upcoming,
            };
            let segment = TrackSegment::new(*weight)
                .difficulty(*difficulty)
                .seed(i as u32 + 3)
                .label(*name)
                .detail(*takes)
                .tone(if i % 2 == 0 { Tone::Success } else { Tone::Accent })
                .state(state);
            if i == 2 { segment.color(Semantic::Warning) } else { segment }
        })
        .collect()
}

/// A picker that is a list where there is little room.
fn picker<const N: usize>(
    narrow: bool,
    chosen: Binding<usize>,
    names: [&'static str; N],
    label: &str,
) -> AnyView {
    if narrow {
        Box::new(Select::new(chosen, names).label(label.to_owned()))
    } else {
        Box::new(SegmentedControl::new(chosen, names).label(label.to_owned()))
    }
}

/// The page.
#[derive(Debug, Default)]
pub struct TrackMapPage;

impl View for TrackMapPage {
    fn build(&self, cx: &mut BuildCx<'_>) -> NodeId {
        let room = cx.viewport().width;
        let narrow = room < 720.0;
        let said = cx.use_state(|| "Avance uma etapa ou clique num trecho.".to_string());
        let pointed = cx.use_state(|| None::<usize>);
        let step = cx.use_state(|| 1_usize);
        let flag = cx.use_state(|| 0_usize);
        let weather = cx.use_state(|| 0_usize);
        let tilted = cx.use_state(|| false);
        let pit = cx.use_state(|| false);
        let safety = cx.use_state(|| false);
        let drs = cx.use_state(|| false);
        let dressed = cx.use_state(|| true);
        let moving = cx.use_state(|| true);
        let zoom = cx.use_state(ZoomView::fit);
        let minute = cx.use_state(|| 20.0_f32);

        let done = step.get();
        let over = done >= STEPS.len();
        let place = done.min(STEPS.len() - 1);
        let sky = match weather.get() {
            0 => Weather::Dry,
            1 => Weather::Overcast,
            _ => Weather::Rain,
        };

        // The lap of the release, with everything a track can wear.
        let (clicked, closed, raised, hover) = (said.clone(), said.clone(), said.clone(), pointed.clone());
        let lap = TrackMap::new(release(done))
            .label("Versão 2.0")
            .closed(true)
            .marker(place, if over { 1.0 } else { 0.5 })
            .marker_shape(MarkerShape::Car)
            .marker_color(Semantic::Danger)
            .ghost((place + 1).min(STEPS.len() - 1), 0.3)
            .flag(flag_of(flag.get()))
            .weather(sky)
            .perspective(if tilted.get() { TrackView::tilted() } else { TrackView::Flat })
            .pit_lane(true)
            .marker_in_pit(pit.get())
            .safety_car(safety.get())
            .drs_zones(drs.get())
            .drs_active(drs.get())
            .kerbs(dressed.get())
            .runoff(dressed.get())
            .edge_lines(dressed.get())
            .start_line(dressed.get())
            .sector_marks(dressed.get())
            .racing_line(dressed.get())
            .celebrate(over)
            .animated(moving.get())
            .zoom(zoom.binding())
            .zoomable(true)
            .height(if narrow { 240.0 } else { 340.0 })
            .on_segment_click(move |i| clicked.set(format!("Trecho escolhido: {}", STEPS[i].0)))
            .on_segment_hover(move |i| {
                if *hover.peek() != i {
                    hover.set(i);
                }
            })
            .on_sector_closed(move |i| closed.set(format!("Etapa concluída: {}", STEPS[i].0)))
            .on_flag(move |flag| raised.set(format!("Bandeira: {}", flag_name(flag))));

        let (forward, back) = (step.clone(), step.clone());
        let moves = HStack::new((
            Button::new("Avançar uma etapa")
                .disabled(over)
                .on_click(move || forward.update(|s| *s = (*s + 1).min(STEPS.len()))),
            Button::new("Voltar à largada").style(ButtonStyle::Secondary).on_click(move || back.set(0)),
            ZoomControl::new(zoom.binding()).range(0.5, 8.0).label("Zoom da pista"),
        ))
        .spacing(8.0)
        .wrap()
        .align(Align::Center);
        let pickers = HStack::new((
            picker(narrow, flag.binding(), FLAGS, "Bandeira"),
            picker(narrow, weather.binding(), WEATHERS, "Tempo"),
        ))
        .spacing(12.0)
        .wrap();
        let switches = HStack::new((
            Toggle::new(tilted.binding()).label("Em perspectiva"),
            Toggle::new(pit.binding()).label("Parar no box"),
            Toggle::new(safety.binding()).label("Carro de segurança"),
            Toggle::new(drs.binding()).label("Zonas de DRS"),
            Toggle::new(dressed.binding()).label("Zebras, linhas e área de escape"),
            Toggle::new(moving.binding()).label("Animada"),
        ))
        .spacing(16.0)
        .wrap();

        // The same lap from the marker, with the whole track small in a corner.
        let riding = TrackMap::new(release(done))
            .label("Câmera no carro")
            .marker(place, 0.5)
            .marker_shape(MarkerShape::Car)
            .camera(TrackCamera::Chase)
            .minimap(TrackCorner::TopRight)
            .perspective(TrackView::tilted())
            .zoomable(false)
            .animated(moving.get())
            .width(if narrow { (room - 48.0).max(240.0) } else { 420.0 })
            .height(220.0);

        // A route from one end to the other, told by the clock.
        let route = TrackMap::new(
            STOPS
                .iter()
                .map(|(name, from, to)| {
                    TrackSegment::new((to - from) as f32).label(*name).timed(*from, *to).tone(Tone::Accent)
                })
                .collect(),
        )
        .label("Rota de entrega")
        .closed(false)
        .time(f64::from(minute.get()))
        .animated(false)
        .grow(1.0)
        .height(160.0);

        cx.child(
            &VStack::new((
                Text::new(PAGE).style(TextStyle::Title),
                heading("Uma versão, volta a volta"),
                moves,
                lap,
                pickers,
                switches,
                Text::new(said.get()),
                Text::new(format!(
                    "Etapa: {} · sob o ponteiro: {}",
                    if over { "volta completa" } else { STEPS[place].0 },
                    pointed.get().map_or("nenhum trecho", |i| STEPS[i].0)
                )),
                VStack::new((heading("Com a câmera no carro"), riding)).spacing(8.0),
                heading("Uma rota, pelo relógio"),
                Slider::new(minute.binding())
                    .range(0.0, 60.0)
                    .step(5.0)
                    .width(if narrow { 220.0 } else { 320.0 })
                    .label("Minuto da rota")
                    .show_value(),
                VStack::new((route,)).height(180.0).align(Align::Stretch),
            ))
            .spacing(12.0)
            .padding(if narrow { 0.0 } else { 16.0 })
            .align(Align::Stretch),
        )
    }
}
