//! Os outros layouts do painel, além do cockpit: Linha do tempo, Foco no agora, Compacto,
//! Tempo, Painel de bordo, Checklist e Zen. Todos leem o mesmo retrato e as mesmas contas.

use ravenrs::prelude::*;

use crate::foto::{Foto, Painel, Tom, relogio};
use crate::{Tela, colunas, cor_do_nivel, cor_do_tom, rotulo, tom_do, tom_do_tempo};

/// Um layout do painel.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Layout {
    /// O cockpit de F1.
    Cockpit,
    /// A lista com os horários.
    Linha,
    /// O passo atual em destaque.
    Foco,
    /// Uma linha por passo.
    Compacto,
    /// Um Gantt do tempo de cada passo.
    Tempo,
    /// Os números da sessão primeiro.
    Bordo,
    /// Só as caixas de marcar.
    Checklist,
    /// Só o passo atual.
    Zen,
}

impl Layout {
    /// Todos, na ordem da barra e dos atalhos 1 a 8.
    pub const TODOS: [Layout; 8] = [
        Layout::Cockpit,
        Layout::Linha,
        Layout::Foco,
        Layout::Compacto,
        Layout::Tempo,
        Layout::Bordo,
        Layout::Checklist,
        Layout::Zen,
    ];

    /// O nome que aparece e que o leitor de tela fala.
    pub fn nome(self) -> &'static str {
        match self {
            Layout::Cockpit => "Cockpit",
            Layout::Linha => "Linha do tempo",
            Layout::Foco => "Foco no agora",
            Layout::Compacto => "Compacto",
            Layout::Tempo => "Tempo",
            Layout::Bordo => "Painel de bordo",
            Layout::Checklist => "Checklist",
            Layout::Zen => "Zen",
        }
    }

    /// O ícone da barra.
    pub fn icone(self) -> IconName {
        match self {
            Layout::Cockpit => IconName::Trophy,
            Layout::Linha => IconName::List,
            Layout::Foco => IconName::Circle,
            Layout::Compacto => IconName::Rows3,
            Layout::Tempo => IconName::AlignLeft,
            Layout::Bordo => IconName::LayoutDashboard,
            Layout::Checklist => IconName::CircleCheck,
            Layout::Zen => IconName::Minus,
        }
    }
}

fn titulo_atual(f: &Foto, p: &Painel) -> String {
    p.atual.and_then(|i| f.lista.passos.get(i)).map(|x| x.titulo.clone()).unwrap_or_else(|| {
        if f.lista.concluida { "Lista concluída".to_owned() } else { "Nenhum passo em andamento".to_owned() }
    })
}

fn decorrido(p: &Painel) -> Option<f64> {
    p.atual.and_then(|i| p.setores.get(i)).and_then(|s| s.minutos)
}

fn legenda(s: impl Into<String>) -> Text {
    Text::new(s).style(TextStyle::Caption).foreground(Semantic::InkMuted)
}

/// A linha da saúde, discreta, no pé dos layouts: um `StatusBar` com o ponto do nível.
pub(crate) fn linha_saude(f: &Foto, p: &Painel) -> impl View + use<> {
    let ctx = f.saude.contexto.map_or_else(|| "—".to_owned(), |c| format!("{c:.0}%"));
    let disco = f.saude.disco_gb.map_or_else(|| "—".to_owned(), |d| format!("{d:.0} GB"));
    let custo = f.saude.custo.map_or_else(|| "—".to_owned(), |c| format!("US$ {c:.2}").replace('.', ","));
    let nivel = match p.nivel {
        2 => "crítico",
        1 => "atenção",
        _ => "calmo",
    };
    StatusBar::new()
        .left((Dot::new().tone(tom_do(cor_do_nivel(p.nivel))).label(format!("Saúde: {nivel}")),))
        .center((StatusBar::text(format!("Contexto {ctx} · Disco {disco} · {custo}")).truncate().grow(1.0),))
}

fn cabecalho(f: &Foto, p: &Painel, titulo: &str) -> impl View + use<> {
    let total = f.lista.passos.len();
    let ritmo = p.media.map_or_else(String::new, |m| format!(" · ~{} por passo", relogio(m)));
    VStack::new((
        HStack::new((
            Text::new(titulo.to_owned()).style(TextStyle::Headline),
            Spacer::new(),
            legenda(format!("{} de {total}{ritmo}", p.feitos)),
        ))
        .align(Align::Center),
        ProgressBar::new(if total == 0 { 0.0 } else { p.feitos as f32 / total as f32 })
            .tone(Tone::Accent)
            .height(4.0),
    ))
    .spacing(8.0)
}

/// O ícone de um passo: feito, em andamento ou por fazer.
fn icone(tom: Tom) -> IconName {
    match tom {
        Tom::Agora => IconName::LoaderCircle,
        Tom::Futuro => IconName::Circle,
        _ => IconName::CircleCheck,
    }
}

fn tempo_do(s: &crate::foto::Setor) -> String {
    match (s.tom, s.minutos) {
        (Tom::Futuro, _) | (_, None) => String::new(),
        (Tom::Agora, Some(m)) => format!("há {}", relogio(m)),
        (_, Some(m)) => relogio(m),
    }
}

/// Uma linha de passo: o ícone na cor do tom, o nome, o tempo no fim na cor do tempo; o atual
/// selecionado e os que ainda não começaram em tom quieto.
fn item(s: &crate::foto::Setor, titulo: String) -> ListItem {
    let mut item = ListItem::new(titulo)
        .icon(icone(s.tom))
        .tone(tom_do(cor_do_tom(s.tom)))
        .selected(s.tom == Tom::Agora);
    let tempo = tempo_do(s);
    if !tempo.is_empty() {
        item = item.trailing(tempo);
        if let Some(tom) = tom_do_tempo(s.tom) {
            item = item.trailing_tone(tom);
        }
    }
    if s.tom == Tom::Futuro {
        item = item.muted();
    }
    item
}

/// Os passos que ainda não começaram, até `quantos`.
fn depois(p: &Painel, quantos: usize) -> Vec<ListItem> {
    p.setores
        .iter()
        .filter(|s| s.tom == Tom::Futuro)
        .take(quantos)
        .map(|s| item(s, s.titulo.clone()))
        .collect()
}

/// Linha do tempo: cada passo com o ícone, o nome e o tempo; o atual em destaque.
pub(crate) fn linha(f: &Foto, p: &Painel) -> Box<dyn View> {
    let linhas: Vec<_> = p.setores.iter().map(|s| item(s, s.titulo.clone())).collect();
    Box::new(
        VStack::new((
            cabecalho(f, p, "Atividades"),
            List::new(linhas).compact(),
            Spacer::new(),
            linha_saude(f, p),
        ))
        .spacing(14.0)
        .padding(16.0)
        .align(Align::Stretch)
        .grow(1.0),
    )
}

/// Foco no agora: o anel, o passo atual em letras grandes e o que vem depois.
pub(crate) fn foco(f: &Foto, p: &Painel, tema: &Theme, tela: Tela) -> Box<dyn View> {
    let total = f.lista.passos.len();
    let tempo = match (decorrido(p), p.media) {
        (Some(d), Some(m)) => format!("há {} · média {}", relogio(d), relogio(m)),
        (Some(d), None) => format!("há {}", relogio(d)),
        _ => String::new(),
    };
    let proximos = depois(p, 3);
    let depois: Box<dyn View> = if proximos.is_empty() {
        Box::new(legenda("Nada depois deste passo."))
    } else {
        Box::new(List::new(proximos).compact())
    };
    let agora = HStack::new((
        Chart::new(ChartKind::RadialBar)
            .categories(["Passos"])
            .series_color("Feitos", tema.color(Semantic::Success), [p.feitos as f64])
            .series_color("Agora", tema.color(Semantic::Accent), [f64::from(u8::from(p.atual.is_some()))])
            // O trilho mostra o que falta: o anel vai de 0 ao total de passos.
            .stack(ChartStack::Normal)
            .value_domain(0.0, total.max(1) as f64)
            .angles(0.0, 360.0)
            .hole(0.72)
            .tracks()
            .center_text(format!("{}/{}", p.feitos, total), "passos")
            .hide_legend()
            .size(150.0, 150.0)
            .alt(format!("{} de {} passos feitos", p.feitos, total)),
        VStack::new((rotulo("AGORA"), Text::new(titulo_atual(f, p)).style(TextStyle::Title), legenda(tempo)))
            .spacing(6.0)
            .grow(1.0),
    ))
    .spacing(16.0)
    .align(Align::Center);
    let seguintes = VStack::new((rotulo("DEPOIS"), depois)).spacing(14.0).align(Align::Stretch);
    Box::new(
        VStack::new((
            // Em janela larga, o passo atual de um lado e o que vem depois do outro.
            colunas(tela, agora, seguintes),
            legenda(format!("{} passos feitos", p.feitos)),
            Spacer::new(),
            linha_saude(f, p),
        ))
        .spacing(14.0)
        .padding(16.0)
        .align(Align::Stretch)
        .grow(1.0),
    )
}

/// Compacto: uma linha por passo, numerada, sem enfeite.
pub(crate) fn compacto(f: &Foto, p: &Painel) -> Box<dyn View> {
    let linhas: Vec<_> = p
        .setores
        .iter()
        .enumerate()
        .map(|(i, s)| item(s, s.titulo.clone()).tag(format!("{:02}", i + 1)))
        .collect();
    Box::new(
        VStack::new((
            cabecalho(f, p, "Atividades"),
            List::new(linhas).compact(),
            Spacer::new(),
            linha_saude(f, p),
        ))
        .spacing(10.0)
        .padding(16.0)
        .align(Align::Stretch)
        .grow(1.0),
    )
}

/// Tempo: o `Timeline` do RavenRS com uma trilha por passo, do começo da sessão até a chegada
/// prevista, em horas e minutos e caber na largura do painel. Os passos que ainda não começaram
/// são previsões pela média, em contorno tracejado.
pub(crate) fn tempo(f: &Foto, p: &Painel, agora: f64) -> Box<dyn View> {
    const CABECAS: f32 = 128.0;
    let minutos = |ms: f64| ((ms - f.lista.comecou) / 60_000.0).max(0.0);
    let ms = |min: f64| (min.max(0.0) * 60_000.0) as u64;
    let media = p.media.unwrap_or(8.0);
    let ate_agora = minutos(agora);
    let mut cursor = ate_agora;
    let trilhas: Vec<TimelineTrack> = f
        .lista
        .passos
        .iter()
        .zip(&p.setores)
        .enumerate()
        .map(|(i, (x, s))| {
            let (de, dur) = match (s.tom, x.inicio, x.fim) {
                (Tom::Futuro, _, _) | (_, None, _) => {
                    let d = cursor;
                    cursor += media;
                    (d, media)
                }
                (Tom::Agora, Some(ini), _) => {
                    cursor = cursor.max(minutos(ini) + media);
                    (minutos(ini), ate_agora - minutos(ini))
                }
                (_, Some(ini), Some(fim)) => (minutos(ini), minutos(fim) - minutos(ini)),
                (_, Some(ini), None) => (minutos(ini), ate_agora - minutos(ini)),
            };
            let rotulo_bloco = match s.minutos {
                Some(m) if s.tom != Tom::Futuro => relogio(m),
                _ => format!("~{}", relogio(media)),
            };
            let mut bloco = TimelineItem::new(i as u64, ms(de), ms(dur.max(0.3)), rotulo_bloco)
                .tone(tom_do(cor_do_tom(s.tom)))
                .selected(s.tom == Tom::Agora)
                .tooltip(s.titulo.clone());
            if s.tom == Tom::Futuro {
                bloco = bloco.planned();
            }
            TimelineTrack::new(s.titulo.clone(), 34.0, vec![bloco])
        })
        .collect();
    Box::new(
        VStack::new((
            HStack::new((
                Text::new(format!("{} até agora", relogio(ate_agora))).style(TextStyle::Headline),
                Spacer::new(),
                legenda(p.faltam.map_or_else(String::new, |m| format!("faltam ~{}", relogio(m)))),
            ))
            .align(Align::Center),
            Timeline::new(trilhas)
                .unit(TimeUnit::Minutes)
                .fit()
                .until_ms(ms(ate_agora + p.faltam.unwrap_or(0.0)))
                .position_ms(ms(ate_agora))
                .heads_width(CABECAS)
                .grid(true)
                .playhead_label(true),
            legenda("Os blocos tracejados são previsões pela média."),
            Spacer::new(),
            linha_saude(f, p),
        ))
        .spacing(14.0)
        .padding(16.0)
        .align(Align::Stretch)
        .grow(1.0),
    )
}

fn cartao<V: View + 'static>(v: V) -> impl View + use<V> {
    Card::new(v).padding(12.0)
}

/// Painel de bordo: os números da sessão em cartões, a lista embaixo.
pub(crate) fn bordo(f: &Foto, p: &Painel, tela: Tela) -> Box<dyn View> {
    let total = f.lista.passos.len().max(1);
    let ctx = f.saude.contexto.unwrap_or(0.0);
    let disco = f.saude.disco_gb;
    let tom_nivel = tom_do(cor_do_nivel(p.nivel));
    let restantes = depois(p, usize::MAX);
    let restantes: Box<dyn View> =
        if restantes.is_empty() { Box::new(Spacer::new()) } else { Box::new(List::new(restantes).compact()) };
    Box::new(
        VStack::new((
            // Os quatro cartões em duas colunas; numa janela larga, todos numa linha.
            Grid::new(
                if tela.larga() { 4 } else { 2 },
                (
                    cartao(
                        VStack::new((
                            Stat::new("Progresso", format!("{} de {}", p.feitos, total)),
                            ProgressBar::new(p.feitos as f32 / total as f32).tone(Tone::Accent).height(4.0),
                        ))
                        .spacing(8.0),
                    ),
                    cartao(
                        Speedometer::new(ctx as f32)
                            .range(0.0, 100.0)
                            .unit("%")
                            .label("Contexto")
                            .zones(vec![(0.0, 60.0, Semantic::Success), (60.0, 80.0, Semantic::Warning)])
                            .redline(80.0)
                            .style(SpeedometerStyle::Arc)
                            .size(120.0),
                    ),
                    cartao(
                        VStack::new((
                            Speedometer::new(p.media.unwrap_or(0.0) as f32)
                                .range(0.0, (p.media.unwrap_or(0.0) * 2.0).max(20.0) as f32)
                                .label("Ritmo por passo")
                                .format(|m| relogio(f64::from(m)))
                                .style(SpeedometerStyle::Arc)
                                .size(120.0),
                            legenda(p.faltam.map_or_else(String::new, |m| format!("faltam ~{}", relogio(m)))),
                        ))
                        .spacing(4.0)
                        .align(Align::Center),
                    ),
                    cartao(Stat::new(
                        "Custo",
                        f.saude
                            .custo
                            .map_or_else(|| "—".to_owned(), |c| format!("US$ {c:.2}").replace('.', ",")),
                    )),
                ),
            )
            .spacing(8.0),
            Card::new(
                Stat::new("Disco livre", disco.map_or_else(|| "—".to_owned(), |d| format!("{d:.0} GB")))
                    .value_tone(tom_nivel)
                    .caption("Abaixo de 60 GB: limpe ao terminar."),
            )
            .tone(tom_nivel)
            .padding(12.0),
            Card::new(
                VStack::new((rotulo("AGORA"), Text::new(titulo_atual(f, p)).style(TextStyle::Headline)))
                    .spacing(4.0),
            )
            .padding(12.0),
            restantes,
            Spacer::new(),
        ))
        .spacing(10.0)
        .padding(16.0)
        .align(Align::Stretch)
        .grow(1.0),
    )
}

/// Checklist: só as caixas, sem cartão e sem placar grande.
pub(crate) fn checklist(f: &Foto, p: &Painel) -> Box<dyn View> {
    let linhas: Vec<_> = p
        .setores
        .iter()
        .map(|s| {
            let caixa = match s.tom {
                Tom::Futuro => IconName::Square,
                Tom::Agora => IconName::LoaderCircle,
                _ => IconName::CircleCheck,
            };
            // Feito é feito: a caixa marcada fica verde, seja qual for o tempo do setor.
            let tom = match s.tom {
                Tom::Futuro | Tom::Agora => tom_do(cor_do_tom(s.tom)),
                _ => Tone::Success,
            };
            ListItem::new(s.titulo.clone()).icon(caixa).tone(tom).selected(s.tom == Tom::Agora)
        })
        .collect();
    let hora = p.media.map_or_else(String::new, |m| format!(" · ~{} por passo", relogio(m)));
    Box::new(
        VStack::new((
            Text::new(format!("{} de {}{hora}", p.feitos, f.lista.passos.len()))
                .style(TextStyle::Callout)
                .foreground(Semantic::InkMuted),
            List::new(linhas),
            Spacer::new(),
            linha_saude(f, p),
        ))
        .spacing(14.0)
        .padding(16.0)
        .align(Align::Stretch)
        .grow(1.0),
    )
}

/// Zen: só o passo atual, no meio, e um fio de progresso, sobre a poeira de luz.
pub(crate) fn zen(f: &Foto, p: &Painel, tela: Tela) -> Box<dyn View> {
    let total = f.lista.passos.len().max(1);
    // A poeira ocupa a largura da janela e, numa janela grande, a altura que sobra da barra.
    // Provisório até o `ParticleField` ter `grow` na altura (alexkads/RavenRS#1179).
    let altura = if tela.larga() { (tela.altura - 110.0).max(520.0) } else { 520.0 };
    Box::new(
        ZStack::new((
            ParticleField::new(ParticleShape::cloud())
                .count(220)
                .color(Semantic::Accent)
                .size(1.0, 2.5)
                .drift(0.004, -0.02)
                .twinkle(0.6)
                .physics(ParticlePhysics::gentle())
                .height(altura),
            // A pilha tem a altura da poeira, para os espaçadores porem o bloco no meio; o bloco
            // tem a largura do título, e a barra a acompanha.
            VStack::new((
                Spacer::new(),
                VStack::new((
                    Text::new(titulo_atual(f, p)).style(TextStyle::Title).align(TextAlign::Center),
                    legenda(format!("{} de {}", p.feitos + usize::from(p.atual.is_some()), total))
                        .align(TextAlign::Center),
                    ProgressBar::new(p.feitos as f32 / total as f32).tone(Tone::Accent).height(2.0),
                ))
                .spacing(12.0)
                .align(Align::Stretch),
                Spacer::new(),
            ))
            .padding(32.0)
            .height(altura)
            .align(Align::Center),
        ))
        // Esticados na largura: a poeira ocupa a janela toda.
        .align(Align::Stretch)
        .grow(1.0),
    )
}
