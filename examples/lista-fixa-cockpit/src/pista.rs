//! O circuito como uma pista de F1: asfalto com largura, linhas brancas nas bordas, zebras
//! nas curvas, largada quadriculada, marcas de setor e a trajetória colorida pelo tempo de
//! cada setor. Cada setor é um passo da lista, e o carro marca onde o trabalho está.
//!
//! Provisório: o RavenRS ainda não tem um mapa de pista. Este módulo inteiro sai quando o
//! `TrackMap` existir (alexkads/RavenRS#1120). As cores vêm do tema, lidas no `build` pelo
//! [`AoVivo`]: carro e zebras em `Danger`, zebras e largada em `Ink`, asfalto em `Control`,
//! área de escape em `Surface`, linhas e marcas de setor em `InkMuted`.

use std::rc::Rc;

use ravenrs::core::{PathElement, PathFill};
use ravenrs::prelude::*;

use crate::cor_do_tom;
use crate::foto::{Tom, Trecho};
use crate::provisorio::AoVivo;

/// O centro e os raios do laço base, num quadro de 300 × 150.
const CENTRO: (f32, f32) = (150.0, 76.0);
const RAIO: (f32, f32) = (122.0, 56.0);
/// Expoente da superelipse: abaixo de 1, o laço ganha retas longas e curvas fechadas.
const QUINA: f32 = 0.55;

/// Um ponto do laço base na fração `u` da volta, a partir do meio do retão de baixo,
/// no sentido horário da tela.
fn laco(u: f32) -> (f32, f32) {
    let th = std::f32::consts::FRAC_PI_2 - std::f32::consts::TAU * u;
    let (c, s) = (th.cos(), th.sin());
    (
        CENTRO.0 + RAIO.0 * c.signum() * c.abs().powf(QUINA),
        CENTRO.1 + RAIO.1 * s.signum() * s.abs().powf(QUINA),
    )
}

/// Os pontos de controle e onde começa cada setor, a partir dos trechos da lista: o
/// tamanho de cada setor segue o peso, e a dificuldade vira chicanes e grampos.
fn controles(trechos: &[Trecho]) -> (Vec<(f32, f32)>, Vec<usize>) {
    let total: f32 = trechos.iter().map(|t| t.peso.max(0.1)).sum::<f32>().max(0.1);
    let mut pontos = Vec::new();
    let mut inicios = Vec::with_capacity(trechos.len());
    let mut u0 = 0.0;
    for t in trechos {
        let u1 = u0 + t.peso.max(0.1) / total;
        inicios.push(pontos.len());
        let curvas = 2 + (t.dificuldade.clamp(0.0, 1.0) * 4.0).round() as usize;
        for j in 0..curvas {
            let u = u0 + (u1 - u0) * j as f32 / curvas as f32;
            let base = laco(u);
            let (dx, dy) = (CENTRO.0 - base.0, CENTRO.1 - base.1);
            let l = dx.hypot(dy).max(f32::EPSILON);
            let dentro = (dx / l, dy / l);
            let variacao = 0.7 + 0.3 * ruido(t.semente, j as u32);
            let amplitude = t.dificuldade.clamp(0.0, 1.0) * 24.0 * variacao;
            let desloca = match j {
                0 => 0.0,
                _ if j % 2 == 1 => amplitude,
                _ => -(amplitude * 0.35).min(9.0),
            };
            pontos.push((base.0 + dentro.0 * desloca, base.1 + dentro.1 * desloca));
        }
        u0 = u1;
    }
    if pontos.len() < 4 {
        pontos = (0..8).map(|k| laco(k as f32 / 8.0)).collect();
        inicios = vec![0];
    }
    (pontos, inicios)
}

/// Um número de 0 a 1 que sempre dá o mesmo para a mesma semente.
fn ruido(semente: u32, i: u32) -> f32 {
    let mut x = semente.wrapping_mul(0x9E37_79B9) ^ i.wrapping_mul(0x85EB_CA6B);
    x ^= x >> 15;
    x = x.wrapping_mul(0x2C1B_3C6D);
    x ^= x >> 12;
    (x & 0xFFFF) as f32 / 65535.0
}

/// Amostras por trecho entre dois pontos de controle.
const AMOSTRAS: usize = 16;
/// Meia largura do asfalto, no quadro de 300 × 150.
const MEIA: f32 = 5.0;

/// Um ponto do traçado já amostrado: posição, direção, normal e curvatura.
#[derive(Clone, Copy)]
struct Amostra {
    p: (f32, f32),
    dir: (f32, f32),
    curva: f32,
}

/// A pista amostrada.
struct Pista {
    amostras: Vec<Amostra>,
}

fn catmull(p0: (f32, f32), p1: (f32, f32), p2: (f32, f32), p3: (f32, f32), t: f32) -> (f32, f32) {
    let t2 = t * t;
    let t3 = t2 * t;
    let f = |a: f32, b: f32, c: f32, d: f32| {
        0.5 * (2.0 * b
            + (-a + c) * t
            + (2.0 * a - 5.0 * b + 4.0 * c - d) * t2
            + (-a + 3.0 * b - 3.0 * c + d) * t3)
    };
    (f(p0.0, p1.0, p2.0, p3.0), f(p0.1, p1.1, p2.1, p3.1))
}

impl Pista {
    fn nova(controle: &[(f32, f32)]) -> Self {
        let n = controle.len();
        let mut pontos = Vec::with_capacity(n * AMOSTRAS);
        for i in 0..n {
            let (p0, p1, p2, p3) =
                (controle[(i + n - 1) % n], controle[i], controle[(i + 1) % n], controle[(i + 2) % n]);
            for k in 0..AMOSTRAS {
                pontos.push(catmull(p0, p1, p2, p3, k as f32 / AMOSTRAS as f32));
            }
        }
        let m = pontos.len();
        let dir = |i: usize| {
            let (a, b) = (pontos[(i + m - 1) % m], pontos[(i + 1) % m]);
            let (dx, dy) = (b.0 - a.0, b.1 - a.1);
            let l = dx.hypot(dy).max(f32::EPSILON);
            (dx / l, dy / l)
        };
        let dirs: Vec<(f32, f32)> = (0..m).map(dir).collect();
        let amostras: Vec<Amostra> = (0..m)
            .map(|i| {
                let (a, b) = (dirs[(i + m - 2) % m], dirs[(i + 2) % m]);
                let curva = (a.0 * b.1 - a.1 * b.0).abs();
                Amostra { p: pontos[i], dir: dirs[i], curva }
            })
            .collect();
        Self { amostras }
    }
}

/// O contorno de uma faixa ao longo das amostras `de..ate` (com volta), deslocada `lado`
/// da linha central e com `largura`, no espaço da tela dado por `tela`.
fn faixa(
    pista: &Pista,
    de: usize,
    ate: usize,
    lado: f32,
    largura: f32,
    tela: &dyn Fn((f32, f32)) -> Point,
) -> Vec<PathElement> {
    let m = pista.amostras.len();
    // `de == ate` é a volta inteira.
    let conta = if ate > de { ate - de } else { ate + m - de };
    let em = |k: usize, d: f32| {
        let a = pista.amostras[(de + k) % m];
        let n = (-a.dir.1, a.dir.0);
        tela((a.p.0 + n.0 * d, a.p.1 + n.1 * d))
    };
    let (dentro, fora) = (lado - largura / 2.0, lado + largura / 2.0);
    let mut el = Vec::with_capacity(conta * 2 + 4);
    el.push(PathElement::MoveTo(em(0, dentro)));
    for k in 1..=conta {
        el.push(PathElement::LineTo(em(k, dentro)));
    }
    for k in (0..=conta).rev() {
        el.push(PathElement::LineTo(em(k, fora)));
    }
    el.push(PathElement::Close);
    el
}

/// O circuito desenhado a cada quadro: a pista parada e, por cima, a trajetória e o carro.
///
/// `carro` conta em setores: 3,4 é 40% do quarto setor.
pub(crate) fn circuito(largura: f32, altura: f32, trechos: Vec<Trecho>, carro: f32) -> AoVivo {
    let (controle, inicios_ctl) = controles(&trechos);
    let pista = Rc::new(Pista::nova(&controle));
    let m_total = pista.amostras.len();
    let inicios: Vec<usize> = inicios_ctl.iter().map(|c| (c * AMOSTRAS) % m_total).collect();
    let tons: Vec<Tom> = trechos.iter().map(|t| t.tom).collect();
    let setores = tons.len().max(1);
    let limites = Rc::new(move |s: usize| -> (usize, usize) {
        let de = inicios.get(s).copied().unwrap_or(0);
        let ate = inicios.get(s + 1).copied().unwrap_or(0);
        (de, ate)
    });
    let tons_c = tons.clone();
    AoVivo {
        largura,
        altura,
        pintor: Rc::new(move |tema: &Theme| {
            let tons = tons_c.clone();
            let pista = pista.clone();
            let limites = limites.clone();
            let cor_tom: Vec<Color> = tons.iter().map(|t| tema.color(cor_do_tom(*t))).collect();
            let escape = tema.color(Semantic::Surface);
            let asfalto = tema.color(Semantic::Control);
            let tinta = tema.color(Semantic::Ink);
            let fundo = tema.color(Semantic::Canvas);
            let perigo = tema.color(Semantic::Danger);
            let linha = tema.color(Semantic::InkMuted);
            Rc::new(move |f: Rect, t: f64, scene: &mut Scene| {
                let escala = (f.width() / 300.0).min(f.height() / 150.0);
                let ox = f.x() + (f.width() - 300.0 * escala) / 2.0;
                let oy = f.y() + (f.height() - 150.0 * escala) / 2.0;
                let tela = move |(x, y): (f32, f32)| Point::new(ox + x * escala, oy + y * escala);
                let m = pista.amostras.len();
                let pinta = |scene: &mut Scene, el: Vec<PathElement>, c: Color| {
                    scene.push_path(PathFill::solid(el, c))
                };

                // Área de escape e asfalto.
                pinta(scene, faixa(&pista, 0, 0, 0.0, MEIA * 2.0 + 7.0, &tela), escape);
                pinta(scene, faixa(&pista, 0, 0, 0.0, MEIA * 2.0, &tela), asfalto);

                // Zebras nas curvas: blocos vermelhos e brancos por fora do asfalto.
                for i in 0..m {
                    let a = pista.amostras[i];
                    if a.curva < 0.3 {
                        continue;
                    }
                    let c = if (i / 2) % 2 == 0 { perigo } else { tinta };
                    for lado in [-(MEIA + 1.0), MEIA + 1.0] {
                        pinta(scene, faixa(&pista, i, (i + 1) % m, lado, 2.0, &tela), c);
                    }
                }

                // Linhas brancas das bordas.
                for lado in [-MEIA + 0.35, MEIA - 0.35] {
                    pinta(scene, faixa(&pista, 0, 0, lado, 0.45, &tela), linha.with_alpha(0.8));
                }

                // A trajetória: cada setor feito com a cor do tempo; o atual, tracejado andando.
                for s in 0..setores {
                    let tom = tons.get(s).copied().unwrap_or(Tom::Futuro);
                    let (de, ate) = limites(s);
                    let c = cor_tom.get(s).copied().unwrap_or(linha);
                    match tom {
                        Tom::Futuro => {}
                        Tom::Agora => {
                            let passo = 6;
                            let desloca = (t * 12.0) as usize % (passo * 2);
                            let mut k = de;
                            let mut n = 0;
                            while k != ate {
                                if (n + desloca) % (passo * 2) < passo {
                                    pinta(scene, faixa(&pista, k, (k + 1) % m, 0.0, 1.4, &tela), c);
                                }
                                k = (k + 1) % m;
                                n += 1;
                            }
                        }
                        _ => {
                            pinta(scene, faixa(&pista, de, ate, 0.0, 4.0, &tela), c.with_alpha(0.18));
                            pinta(scene, faixa(&pista, de, ate, 0.0, 1.4, &tela), c);
                        }
                    }
                    // A marca do começo do setor, atravessando a pista.
                    if s > 0 {
                        let a = pista.amostras[de];
                        let n = (-a.dir.1, a.dir.0);
                        for k in 0..5 {
                            let d = -MEIA + k as f32 * (MEIA * 2.0 / 4.0);
                            let p = tela((a.p.0 + n.0 * d, a.p.1 + n.1 * d));
                            scene.push_quad(
                                Quad::new(Rect::new(p.x - 0.8, p.y - 0.8, 1.6, 1.6), linha.with_alpha(0.7))
                                    .radius(0.8),
                            );
                        }
                    }
                }

                // Largada quadriculada atravessando o asfalto.
                let a = pista.amostras[0];
                let n = (-a.dir.1, a.dir.0);
                let lado = MEIA * 2.0 / 6.0;
                for fila in 0..2 {
                    for k in 0..6 {
                        let d = -MEIA + (k as f32 + 0.5) * lado;
                        let ao_longo = (fila as f32 - 0.5) * lado;
                        let p = tela((
                            a.p.0 + n.0 * d + a.dir.0 * ao_longo,
                            a.p.1 + n.1 * d + a.dir.1 * ao_longo,
                        ));
                        let c = if (k + fila) % 2 == 0 { tinta } else { fundo };
                        let q = lado * escala;
                        scene.push_quad(
                            Quad::new(Rect::new(p.x - q / 2.0, p.y - q / 2.0, q, q), c)
                                .rotated(a.dir.1.atan2(a.dir.0)),
                        );
                    }
                }

                // O carro: um F1 visto de cima, girando com a pista, sobre um anel de "você está aqui".
                let setor = (carro.max(0.0) as usize).min(setores - 1);
                let (de, ate) = limites(setor);
                let conta = if ate > de { ate - de } else { ate + m - de };
                let i = (de + (conta as f32 * (carro - setor as f32).clamp(0.0, 0.999)) as usize) % m;
                let a = pista.amostras[i];
                let centro = tela(a.p);
                let angulo = a.dir.1.atan2(a.dir.0);
                let (cs, sn) = (angulo.cos(), angulo.sin());
                let pulso = (t * 2.0).sin() as f32 * 0.5 + 0.5;
                let anel = 11.0 + 3.0 * pulso;
                scene.push_quad(
                    Quad::new(
                        Rect::new(centro.x - anel, centro.y - anel, anel * 2.0, anel * 2.0),
                        tinta.with_alpha(0.06),
                    )
                    .radius(anel)
                    .border(1.5, tinta.with_alpha(0.35 + 0.4 * (1.0 - pulso)))
                    .shadow(Shadow {
                        offset: Point::ZERO,
                        blur: 18.0,
                        color: perigo.with_alpha(0.55),
                    }),
                );
                let mut peca = |dx: f32, dy: f32, w: f32, h: f32, c: Color, r: f32| {
                    let (x, y) = (centro.x + dx * cs - dy * sn, centro.y + dx * sn + dy * cs);
                    scene.push_quad(
                        Quad::new(Rect::new(x - w / 2.0, y - h / 2.0, w, h), c).radius(r).rotated(angulo),
                    );
                };
                let pneu = fundo;
                for (dx, dy) in [(5.0, -4.4), (5.0, 4.4), (-5.5, -4.6), (-5.5, 4.6)] {
                    peca(dx, dy, 3.8, 2.6, pneu, 0.8);
                }
                peca(-8.6, 0.0, 2.2, 9.0, fundo, 0.6); // asa traseira
                peca(0.0, 0.0, 15.0, 4.6, perigo, 2.2); // corpo
                peca(-1.0, 0.0, 6.0, 2.0, fundo, 1.0); // cockpit
                peca(9.2, 0.0, 5.0, 2.2, perigo, 1.1); // bico
                peca(11.4, 0.0, 1.8, 9.6, tinta, 0.6); // asa dianteira
            }) as LiveFn
        }),
    }
}
