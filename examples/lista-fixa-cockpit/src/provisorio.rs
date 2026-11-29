//! O que o RavenRS ainda não tem e o cockpit desenha à mão, tudo num lugar só.
//!
//! Cada peça diz a issue do RavenRS que a substitui. Quando o componente existir, a peça sai
//! daqui e o layout passa a usá-lo. As cores vêm sempre do tema, lidas no `build`: nenhuma
//! cor fixa entra na cena.
//!
//! - [`luzes`]: as luzes de troca do cockpit. Sai com o `LedBar` (alexkads/RavenRS#1114).
//! - [`poeira`]: a poeira de luz do Zen. Sai com o `ParticleField` (alexkads/RavenRS#1115).
//! - A pista de F1 (`crate::pista`) também é provisória e usa o [`AoVivo`] daqui. Sai com o
//!   `TrackMap` (alexkads/RavenRS#1120).

use std::rc::Rc;

use ravenrs::layout::LayoutStyle;
use ravenrs::prelude::*;

/// Monta a pintura de cada quadro com as cores do tema que está valendo.
pub(crate) type Pintor = Rc<dyn Fn(&Theme) -> LiveFn>;

/// Uma caixa de tamanho fixo que repinta a cada quadro (`Paint::Live`), sem reconstruir a tela.
///
/// Provisória: é a base das peças deste módulo e da pista, e sai junto com a última delas.
pub(crate) struct AoVivo {
    pub(crate) largura: f32,
    pub(crate) altura: f32,
    pub(crate) pintor: Pintor,
}

impl std::fmt::Debug for AoVivo {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AoVivo").field("largura", &self.largura).field("altura", &self.altura).finish()
    }
}

impl View for AoVivo {
    fn build(&self, cx: &mut BuildCx<'_>) -> NodeId {
        // As cores saem do tema agora, no build, e a pintura as leva consigo.
        let pintar = (self.pintor)(cx.theme());
        let style =
            LayoutStyle { width: Some(self.largura), height: Some(self.altura), ..LayoutStyle::leaf() };
        cx.container(style, &[], Paint::Live(pintar))
    }
}

/// As 15 luzes de troca no alto do cockpit: 5 verdes, 5 vermelhas e 5 azuis, acesas da esquerda
/// para a direita conforme `leds`; no nível 2 (crítico), todas piscam.
///
/// Provisória: sai com o `LedBar` do RavenRS (alexkads/RavenRS#1114). Verde, vermelho e azul são
/// os tokens `Success`, `Danger` e `Accent`; a luz apagada é `Control` com contorno `Border`.
pub(crate) fn luzes(largura: f32, leds: usize, nivel: u8) -> AoVivo {
    AoVivo {
        largura,
        altura: 24.0,
        pintor: Rc::new(move |tema: &Theme| {
            let verde = tema.color(Semantic::Success);
            let vermelho = tema.color(Semantic::Danger);
            let azul = tema.color(Semantic::Accent);
            let apagada = tema.color(Semantic::Control);
            let contorno = tema.color(Semantic::Border);
            Rc::new(move |f: Rect, t: f64, scene: &mut Scene| {
                let n = 15;
                let passo = (f.width() - 8.0) / n as f32;
                let r = 7.0;
                // No crítico, todas piscam a 1 Hz (abaixo do limite de 3 piscadas por segundo).
                let pisca = nivel == 2 && (t.fract() >= 0.5);
                for i in 0..n {
                    let c = match i {
                        0..=4 => verde,
                        5..=9 => vermelho,
                        _ => azul,
                    };
                    let acesa = if nivel == 2 { !pisca } else { i < leds };
                    let x = f.x() + 4.0 + passo * (i as f32 + 0.5);
                    let y = f.center().y;
                    let bola = Rect::new(x - r, y - r, r * 2.0, r * 2.0);
                    if acesa {
                        let brilho = 0.75 + 0.25 * ((t * 2.0 + i as f64 * 0.35).sin() as f32);
                        scene.push_quad(Quad::new(bola, c.with_alpha(brilho)).radius(r).shadow(Shadow {
                            offset: Point::ZERO,
                            blur: 14.0,
                            color: c.with_alpha(0.8),
                        }));
                    } else {
                        scene.push_quad(Quad::new(bola, apagada).radius(r).border(1.0, contorno));
                    }
                }
            }) as LiveFn
        }),
    }
}

/// Poeira de luz que deriva devagar atrás do Zen, no tom `Accent`.
///
/// Provisória: sai com o `ParticleField` do RavenRS (alexkads/RavenRS#1115).
pub(crate) fn poeira(largura: f32, altura: f32) -> AoVivo {
    AoVivo {
        largura,
        altura,
        pintor: Rc::new(|tema: &Theme| {
            let cor = tema.color(Semantic::Accent);
            Rc::new(move |f: Rect, t: f64, scene: &mut Scene| {
                for i in 0..160u32 {
                    let h = |k: u32| {
                        let mut x = i.wrapping_mul(0x9E37_79B9) ^ k.wrapping_mul(0x85EB_CA6B);
                        x ^= x >> 15;
                        x = x.wrapping_mul(0x2C1B_3C6D);
                        (x & 0xFFFF) as f32 / 65535.0
                    };
                    let x = f.x() + f.width() * h(1);
                    let y =
                        f.y() + (f.height() * h(2) - t as f32 * (3.0 + 6.0 * h(3))).rem_euclid(f.height());
                    let a = 0.1 + 0.35 * h(4) * (((t as f32) * (0.4 + h(5)) + h(6) * 6.0).sin() * 0.5 + 0.5);
                    let s = 1.0 + 1.5 * h(7);
                    scene.push_quad(Quad::new(Rect::new(x, y, s, s), cor.with_alpha(a)).radius(s / 2.0));
                }
            }) as LiveFn
        }),
    }
}
