//! `Speedometer` and `LedBar`, every feature: the dashboard of a car that speeds up and brakes from
//! two buttons, in the four styles of the dial, with its red line, its zones, a goal and the highest
//! seen; a thermometer with a scale of its own; and the bars of lights: the shift lights, a level
//! meter standing up and one that fills from the other end. A line says where things are.

use ravenrs::prelude::*;

/// The control's name, as the session knows it.
pub const ID: &str = "DialsDemo";
/// The page's name, as the navigation shows it.
pub const PAGE: &str = "Velocímetro e luzes";

/// The top of the scale, in km/h.
pub const TOP: f32 = 240.0;
/// Where the red line begins, in km/h.
pub const RED: f32 = 200.0;
/// How much each press of the pedals changes the speed, in km/h.
pub const STEP: f32 = 40.0;

fn heading(text: &str) -> Text {
    Text::new(text.to_owned()).style(TextStyle::Headline)
}

/// A dial or a bar over its caption.
fn captioned(view: impl View + 'static, caption: &str) -> AnyView {
    Box::new(
        VStack::new((
            view,
            Text::new(caption.to_owned()).style(TextStyle::Caption).foreground(Semantic::InkMuted),
        ))
        // Room for the unit of a small dial, which is written under its box (#1318).
        .spacing(20.0)
        .align(Align::Center),
    )
}

/// The page: the pedals, the dials and the bars, and a line with the speed and the highest seen.
#[derive(Debug, Default)]
pub struct DialsPage;

impl View for DialsPage {
    fn build(&self, cx: &mut BuildCx<'_>) -> NodeId {
        let narrow = cx.viewport().width < 720.0;
        let speed = cx.use_state(|| 120.0_f32);
        let highest = cx.use_state(|| 120.0_f32);
        let now = speed.get();
        let peak = highest.get();

        let pedal = |change: f32| {
            let (speed, highest) = (speed.clone(), highest.clone());
            move || {
                let next = (*speed.peek() + change).clamp(0.0, TOP);
                speed.set(next);
                if next > *highest.peek() {
                    highest.set(next);
                }
            }
        };
        let pedals = HStack::new((
            Button::new("Acelerar").icon(IconName::Plus).on_click(pedal(STEP)),
            Button::new("Frear").icon(IconName::Minus).style(ButtonStyle::Secondary).on_click(pedal(-STEP)),
        ))
        .spacing(8.0);

        let size = if narrow { 150.0 } else { 190.0 };
        let dial = |style: SpeedometerStyle, label: &str| {
            Speedometer::new(now)
                .range(0.0, TOP)
                .unit("km/h")
                .redline(RED)
                .style(style)
                .label(label.to_owned())
                .size(size)
        };
        let dials = HStack::new(vec![
            captioned(
                dial(SpeedometerStyle::Classic, "Velocidade")
                    .ticks(40.0, 3)
                    .peak(peak)
                    .target(110.0)
                    .sweep_on_appear(true),
                "Clássico: máxima, meta e varredura",
            ),
            captioned(dial(SpeedometerStyle::Racing, "Velocidade na pista").ticks(40.0, 1), "De corrida"),
            captioned(
                dial(SpeedometerStyle::Arc, "Velocidade em arco").color(Semantic::Success),
                "Em arco, na cor escolhida",
            ),
            captioned(dial(SpeedometerStyle::Digital, "Velocidade digital"), "Digital"),
        ])
        .spacing(20.0)
        .wrap();

        // The same speed as the heat of the engine: a half turn, zones and numbers with a comma.
        let heat = 70.0 + now / TOP * 50.0;
        let thermometer = captioned(
            Speedometer::new(heat)
                .range(60.0, 130.0)
                .unit("°C")
                .label("Temperatura do motor")
                .format(|v| format!("{v:.1}").replace('.', ","))
                .sweep(180.0)
                .start_angle(180.0)
                .ticks(35.0, 4)
                .zones(vec![
                    (60.0, 95.0, Semantic::Success),
                    (95.0, 110.0, Semantic::Warning),
                    (110.0, 130.0, Semantic::Danger),
                ])
                .size(size),
            "Meia volta, com faixas de cor",
        );

        let part = now / TOP;
        let levels = || vec![(0.6, Semantic::Success), (0.85, Semantic::Warning), (1.0, Semantic::Danger)];
        let shift = captioned(
            LedBar::new(15).value(part).alarm(0.95).blink(2.0).size(12.0).gap(4.0).label("Luzes de troca"),
            "Luzes de troca: piscam todas no limite",
        );
        let reversed = captioned(
            LedBar::new(10)
                .value(part)
                .zones(levels())
                .shape(LedShape::Square)
                .reverse()
                .glow(false)
                .label("Carga, ao contrário"),
            "Quadradas, da ponta de lá, sem brilho",
        );
        let meter = captioned(
            LedBar::new(12)
                .value(part)
                .peak(peak / TOP)
                .zones(levels())
                .shape(LedShape::Bar)
                .vertical()
                .unlit_tint(true)
                .size(10.0)
                .label("Nível do som"),
            "Em pé, com o pico",
        );
        let bars = HStack::new((VStack::new((shift, reversed)).spacing(16.0).align(Align::Start), meter))
            .spacing(32.0)
            .align(Align::Start);

        cx.child(
            &VStack::new((
                Text::new(PAGE).style(TextStyle::Title),
                pedals,
                Text::new(format!(
                    "{now:.0} km/h · máxima {peak:.0} km/h · {}",
                    if now >= RED { "na faixa vermelha" } else { "abaixo da faixa vermelha" }
                )),
                heading("Mostradores"),
                dials,
                heading("Outra escala"),
                thermometer,
                heading("Luzes"),
                bars,
            ))
            .spacing(12.0)
            .padding(if narrow { 0.0 } else { 16.0 })
            .align(Align::Start),
        )
    }
}
