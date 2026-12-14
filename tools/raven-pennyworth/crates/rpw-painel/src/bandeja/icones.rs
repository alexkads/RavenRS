//! The pictures beside the clock (#1163): the bow tie of Raven Pennyworth, the one of the favicons
//! of the tab (#1144), drawn for 16 to 22 pt. The wings are ink; only the knot says the state, and
//! it changes shape as well as color, so the state reads on a bar in shades of gray and for
//! someone who does not tell the colors apart.
//!
//! They are drawn here with the rasterizer of `ravenrs-graphics`, at twice the size of the bar,
//! so the platform gets sharp pictures and the panel ships no image files for them.

use ravenrs::core::{Color, ImageData, Point, Rect, TrayIcon};
use ravenrs_graphics::vector::{PathSegment, Shape, rasterize, rectangle};

use super::Estado;

/// How many pixels a side of a picture has: 22 pt at twice the density.
pub const LADO: u32 = 44;
/// The drawing's own box, the one of the favicons.
const CAIXA: f32 = 256.0;

/// The colors of a bar: its ink, and the knot's in each state, from the tokens of the design
/// system (Raven Light on a light bar; Raven Dark on a dark one, with `focus-ring` for the ring,
/// which passes 3:1 there).
struct Tinta {
    asas: Color,
    rodando: Color,
    falhou: Color,
    instavel: Color,
    /// What the marks inside a full knot are drawn with: the bar itself.
    marca: Color,
}

fn hex(rgb: u32) -> Color {
    let canal = |deslocamento: u32| ((rgb >> deslocamento) & 0xff) as f32 / 255.0;
    Color::rgb(canal(16), canal(8), canal(0))
}

fn clara() -> Tinta {
    Tinta {
        asas: hex(0x1d1d1f),
        rodando: hex(0x3f57db),
        falhou: hex(0xc93434),
        instavel: hex(0xb26a00),
        marca: hex(0xffffff),
    }
}
fn escura() -> Tinta {
    Tinta {
        asas: hex(0xf5f5f7),
        rodando: hex(0x9db0ff),
        falhou: hex(0xef5b5b),
        instavel: hex(0xe8a23a),
        marca: hex(0x1e1e22),
    }
}

fn p(x: f32, y: f32) -> Point {
    Point::new(x, y)
}

/// A quadratic curve of the SVG, as the cubic the rasterizer takes.
fn quad(de: Point, controle: Point, ate: Point) -> PathSegment {
    let um = p(de.x + 2.0 / 3.0 * (controle.x - de.x), de.y + 2.0 / 3.0 * (controle.y - de.y));
    let dois = p(ate.x + 2.0 / 3.0 * (controle.x - ate.x), ate.y + 2.0 / 3.0 * (controle.y - ate.y));
    PathSegment::Cubic(um, dois, ate)
}

/// One wing, the left one, or the right one mirrored around the middle of the box.
fn asa(direita: bool) -> Vec<PathSegment> {
    let x = |v: f32| if direita { CAIXA - v } else { v };
    vec![
        PathSegment::Move(p(x(108.0), 108.0)),
        PathSegment::Line(p(x(48.0), 76.0)),
        quad(p(x(48.0), 76.0), p(x(30.0), 67.0), p(x(30.0), 87.0)),
        PathSegment::Line(p(x(30.0), 169.0)),
        quad(p(x(30.0), 169.0), p(x(30.0), 189.0), p(x(48.0), 180.0)),
        PathSegment::Line(p(x(108.0), 148.0)),
        PathSegment::Close,
    ]
}

fn cheio(path: Vec<PathSegment>, cor: Color) -> Shape {
    Shape::filled(path, cor)
}

fn contorno(path: Vec<PathSegment>, largura: f32, cor: Color) -> Shape {
    Shape { path, fill: None, stroke: Some((largura, cor)) }
}

fn caixa(x: f32, y: f32, largura: f32, altura: f32, raio: f32) -> Vec<PathSegment> {
    rectangle(Rect::new(x, y, largura, altura), raio)
}

/// The shapes of a state on a bar of these colors.
fn formas(estado: Estado, tinta: &Tinta) -> Vec<Shape> {
    let asas = |cor: Color| vec![cheio(asa(false), cor), cheio(asa(true), cor)];
    let no_normal = || caixa(98.0, 94.0, 60.0, 68.0, 20.0);
    let no_grande = || caixa(92.0, 88.0, 72.0, 80.0, 22.0);
    let mut formas = Vec::new();
    match estado {
        Estado::Ocioso => {
            formas.extend(asas(tinta.asas));
            formas.push(cheio(no_normal(), tinta.asas));
        }
        Estado::Rodando => {
            formas.extend(asas(tinta.asas));
            formas.push(contorno(no_normal(), 18.0, tinta.rodando));
        }
        Estado::Falhou => {
            formas.extend(asas(tinta.asas));
            formas.push(cheio(no_grande(), tinta.falhou));
            formas.push(cheio(caixa(121.0, 104.0, 14.0, 34.0, 7.0), tinta.marca));
            formas.push(cheio(caixa(121.0, 144.0, 14.0, 14.0, 7.0), tinta.marca));
        }
        Estado::Instavel => {
            formas.extend(asas(tinta.asas));
            formas.push(cheio(no_grande(), tinta.instavel));
            formas.push(cheio(caixa(108.0, 121.0, 40.0, 14.0, 7.0), tinta.marca));
        }
        Estado::Pausada => {
            formas.extend(asas(tinta.asas));
            formas.push(contorno(no_normal(), 12.0, tinta.asas));
            formas.push(cheio(caixa(113.0, 110.0, 10.0, 36.0, 4.0), tinta.asas));
            formas.push(cheio(caixa(133.0, 110.0, 10.0, 36.0, 4.0), tinta.asas));
        }
        Estado::ForaDoAr => {
            let apagada = tinta.asas.with_alpha(0.4);
            formas.extend(asas(apagada));
            formas.push(cheio(no_normal(), apagada));
            let risco = vec![PathSegment::Move(p(40.0, 216.0)), PathSegment::Line(p(216.0, 40.0))];
            formas.push(contorno(risco, 20.0, tinta.asas));
        }
    }
    formas
}

/// Whether the state is drawn in one color only, which macOS paints to match the bar.
fn modelo(estado: Estado) -> bool {
    matches!(estado, Estado::Ocioso | Estado::Pausada | Estado::ForaDoAr)
}

/// The picture of `estado` on a bar of these colors, `lado` pixels a side.
fn desenho(estado: Estado, tinta: &Tinta, lado: u32) -> Option<ImageData> {
    rasterize(&formas(estado, tinta), Rect::new(0.0, 0.0, CAIXA, CAIXA), lado as f32 / CAIXA)
}

/// The icon of `estado`: a one-color template for the calm states, and colors for the others,
/// with a second picture for a dark bar.
pub fn icone(estado: Estado) -> Option<TrayIcon> {
    let clara = desenho(estado, &clara(), LADO)?;
    let escura = desenho(estado, &escura(), LADO)?;
    let icone = if modelo(estado) { TrayIcon::template(clara) } else { TrayIcon::new(clara) };
    Some(icone.on_dark(escura))
}

/// The app's own icon, for the window and the Dock: the bow tie on its dark square, as the
/// favicon draws it.
pub fn icone_do_app(lado: u32) -> Option<ImageData> {
    let creme = hex(0xf3efe6);
    let formas = vec![
        cheio(caixa(0.0, 0.0, CAIXA, CAIXA, 56.0), hex(0x171b2e)),
        cheio(asa(false), creme),
        cheio(asa(true), creme),
        cheio(caixa(98.0, 94.0, 60.0, 68.0, 20.0), hex(0x3fb984)),
    ];
    rasterize(&formas, Rect::new(0.0, 0.0, CAIXA, CAIXA), lado as f32 / CAIXA)
}

#[cfg(test)]
mod testes {
    use super::*;

    /// The alpha of the pixel at (x, y).
    fn alfa(imagem: &ImageData, x: u32, y: u32) -> u8 {
        imagem.pixels()[((y * imagem.width() + x) * 4 + 3) as usize]
    }

    #[test]
    fn cada_estado_tem_um_desenho_do_tamanho_da_barra() {
        for estado in Estado::TODOS {
            let icone = icone(estado).unwrap_or_else(|| panic!("o desenho de {estado:?}"));
            let imagem = icone.image(false);
            assert_eq!((imagem.width(), imagem.height()), (LADO, LADO), "{estado:?}");
            assert_eq!(icone.is_template(), modelo(estado), "{estado:?}");
        }
    }

    #[test]
    fn o_anel_de_rodando_e_vazado_e_o_no_de_ocioso_e_cheio() {
        // The middle of the knot: (128, 128) of the box, (22, 22) of the picture.
        let meio = LADO / 2;
        let ocioso = icone(Estado::Ocioso).map(|i| i.image(false).clone());
        let rodando = icone(Estado::Rodando).map(|i| i.image(false).clone());
        assert!(ocioso.is_some_and(|i| alfa(&i, meio, meio) > 200), "o nó cheio");
        assert!(rodando.is_some_and(|i| alfa(&i, meio, meio) < 40), "o anel vazado no meio");
    }

    #[test]
    fn a_barra_escura_tem_o_seu_desenho() {
        let icone = icone(Estado::Falhou).expect("o desenho");
        assert!(icone.image(true) != icone.image(false));
    }

    #[test]
    fn o_icone_do_app_e_quadrado_e_cheio_nos_cantos_de_dentro() {
        let imagem = icone_do_app(64).expect("o ícone");
        assert_eq!(imagem.width(), 64);
        assert!(alfa(&imagem, 32, 4) > 200, "o quadrado escuro");
    }
}
