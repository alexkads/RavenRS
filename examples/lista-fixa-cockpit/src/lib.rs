//! O cockpit de F1 da sessão do Claude Code, desenhado na GPU pelo RavenRS.
//!
//! O mod lista-fixa grava um retrato da sessão em `~/.claude/lista-fixa/cockpit/<sessão>.json`
//! a cada mudança; este app o lê numa thread, acorda a interface e redesenha.
//!
//! Tudo é componente do RavenRS com os tokens do tema: a pista é o `TrackMap`, as luzes de troca
//! o `LedBar`, a poeira do Zen o `ParticleField` e os mostradores do painel de bordo o
//! `Speedometer`. Nenhuma cor literal e nenhuma pintura à mão.

pub mod argumentos;
pub mod endereco;
pub mod foto;
mod layouts;
pub mod seguir;
#[cfg(not(target_arch = "wasm32"))]
pub mod versao;
#[cfg(target_arch = "wasm32")]
mod web;

pub use layouts::Layout;

use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::mpsc::{Receiver, channel};
use std::time::Duration;

use ravenrs::prelude::*;

use crate::foto::{Foto, Painel, Setor, Tom, painel, relogio};

/// The scenarios of Raven Test Studio the app brings, one per file of `tests/e2e/`.
pub const SCENARIOS: [&str; 1] = [include_str!("../tests/e2e/abrir.raventest")];

/// O token do tema de cada tom da sessão. É o único lugar que liga um tom a uma cor.
pub(crate) fn cor_do_tom(tom: Tom) -> Semantic {
    match tom {
        Tom::Roxo => Semantic::Accent,
        Tom::Verde => Semantic::Success,
        Tom::Amarelo => Semantic::Warning,
        Tom::Agora => Semantic::Ink,
        Tom::Futuro => Semantic::InkMuted,
    }
}

/// O token de cada nível de aviso da saúde: 0 calmo, 1 atenção, 2 crítico.
pub(crate) fn cor_do_nivel(nivel: u8) -> Semantic {
    match nivel {
        2 => Semantic::Danger,
        1 => Semantic::Warning,
        _ => Semantic::InkMuted,
    }
}

/// O `Tone` de um token, para os componentes que pedem `Tone` (`Badge`, `ProgressBar`, `Stat`,
/// `ListItem`, `Alert`). O `Tone` não tem `Ink`: os tokens de texto viram `Neutral`.
pub(crate) fn tom_do(cor: Semantic) -> Tone {
    match cor {
        Semantic::Accent => Tone::Accent,
        Semantic::Success => Tone::Success,
        Semantic::Warning => Tone::Warning,
        Semantic::Danger => Tone::Danger,
        _ => Tone::Neutral,
    }
}

/// Onde fica a escolha de layout: ao lado da pasta vigiada (`~/.claude/lista-fixa/cockpit-layout`).
fn arquivo_layout(pasta: &Path) -> Option<PathBuf> {
    pasta.parent().map(|d| d.join("cockpit-layout"))
}

fn layout_guardado(pasta: &Path) -> usize {
    arquivo_layout(pasta)
        .and_then(|a| std::fs::read_to_string(a).ok())
        .and_then(|t| t.trim().parse::<usize>().ok())
        .filter(|i| *i < Layout::TODOS.len())
        .unwrap_or(0)
}

fn guardar_layout(pasta: &Path, i: usize) {
    if let Some(a) = arquivo_layout(pasta) {
        let _ = std::fs::write(a, i.to_string());
    }
}

#[cfg(not(target_arch = "wasm32"))]
fn agora_ms() -> f64 {
    use std::time::{SystemTime, UNIX_EPOCH};
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0.0, |d| d.as_secs_f64() * 1000.0)
}

/// No navegador o `SystemTime` não existe: o relógio é o do JavaScript.
#[cfg(target_arch = "wasm32")]
fn agora_ms() -> f64 {
    js_sys::Date::now()
}

/// De onde vêm os dados.
#[derive(Clone, Debug)]
pub enum Fonte {
    /// A pasta onde o mod grava; uma thread a vigia e mostra a sessão viva mais recente.
    Pasta(PathBuf),
    /// Uma sessão da pasta, pelo id (`--sessao <id>`, #1185); uma thread vigia o arquivo dela.
    Sessao {
        /// A pasta onde o mod grava.
        pasta: PathBuf,
        /// O id da sessão, o nome do arquivo sem `.json`.
        id: String,
    },
    /// Um retrato fixo (demonstração e testes).
    Fixa(Foto),
    /// No navegador: o retrato que a página lê do servidor estático, pedido a cada segundo.
    #[cfg(target_arch = "wasm32")]
    Web(endereco::Alvo),
}

/// O app inteiro.
pub fn app(fonte: Fonte) -> impl View {
    Cockpit { fonte, inicial: 0 }
}

/// O app com a sessão de exemplo.
pub fn app_demo() -> impl View {
    app(Fonte::Fixa(foto::demo(agora_ms())))
}

/// O app com a sessão de exemplo, aberto no layout `layout` (0 a 7).
pub fn app_demo_em(layout: usize) -> impl View {
    Cockpit { fonte: Fonte::Fixa(foto::demo(agora_ms())), inicial: layout.min(Layout::TODOS.len() - 1) }
}

#[derive(Debug)]
struct Cockpit {
    fonte: Fonte,
    /// O layout da primeira tela quando não há escolha guardada (demonstração).
    inicial: usize,
}

/// Vigia a pasta: relê o retrato da sessão que está na tela do Claude Desktop (o `atual.json`; na
/// primeira leitura, a sessão `id` pedida) e acorda a interface quando ele muda (#1187).
fn vigiar(pasta: PathBuf, id: Option<String>, waker: UiWaker) -> Receiver<Option<Foto>> {
    let (tx, rx) = channel();
    std::thread::spawn(move || {
        let mut ultimo: Option<Foto> = None;
        let mut primeira = true;
        let mut seguidor = seguir::Seguidor::novo(id);
        loop {
            let atual = seguir::ler(&pasta, &mut seguidor);
            if primeira || atual != ultimo {
                primeira = false;
                ultimo = atual.clone();
                if tx.send(atual).is_err() {
                    return;
                }
                waker.wake();
            }
            std::thread::sleep(Duration::from_millis(400));
        }
    });
    rx
}

impl View for Cockpit {
    fn build(&self, cx: &mut BuildCx<'_>) -> NodeId {
        let waker = cx.ui_waker();
        let vigiada = match &self.fonte {
            Fonte::Pasta(p) => Some((p.clone(), None)),
            Fonte::Sessao { pasta, id } => Some((pasta.clone(), Some(id.clone()))),
            _ => None,
        };
        let vigia = waker.clone();
        let rx = cx.use_state(move || vigiada.map(|(p, id)| Rc::new(vigiar(p, id, vigia)))).get();
        let inicial = match &self.fonte {
            Fonte::Fixa(f) => Some(f.clone()),
            _ => None,
        };
        let dados = cx.use_state(move || inicial);
        if let Some(rx) = rx {
            while let Ok(f) = rx.try_recv() {
                dados.set(f);
            }
        }
        #[cfg(target_arch = "wasm32")]
        if let Fonte::Web(alvo) = &self.fonte {
            let sondagem = cx.use_state(web::Sondagem::default).get();
            if let Some(f) = sondagem.tomar() {
                dados.set(f);
            }
            sondagem.pedir(alvo, agora_ms(), waker);
        }
        #[cfg(not(target_arch = "wasm32"))]
        drop(waker);
        // O relógio do setor anda a cada segundo.
        let t = cx.now();
        cx.wake_at(t + 1.0);
        // O layout escolhido: barra no topo, atalhos 1 a 8, e a escolha guardada.
        let guardar = match &self.fonte {
            Fonte::Pasta(pasta) | Fonte::Sessao { pasta, .. } => Some(pasta.as_path()),
            _ => None,
        };
        let inicial = self.inicial;
        let aba = cx.use_state(|| guardar.map_or(inicial, layout_guardado));
        let salvo = cx.use_state(move || None::<usize>);
        if let Some(pasta) = guardar
            && salvo.get() != Some(aba.get())
        {
            if salvo.get().is_some() {
                guardar_layout(pasta, aba.get());
            }
            salvo.set(Some(aba.get()));
        }
        for (i, _) in Layout::TODOS.iter().enumerate() {
            let a = aba.clone();
            cx.shortcut(ravenrs::core::Key::Character((i + 1).to_string()), false, Rc::new(move || a.set(i)));
        }
        let layout = Layout::TODOS.get(aba.get()).copied().unwrap_or(Layout::Cockpit);
        // Fixar a janela por cima das outras: o mesmo botão no Mac, no Linux e no Windows.
        let pino = cx.window_pin();
        let fixada = pino.is_pinned();
        let barra = VStack::new((
            SegmentedControl::icons(aba.binding(), Layout::TODOS.iter().map(|l| (l.icone(), l.nome())))
                .fill()
                .label("Layout do painel"),
            HStack::new((
                rotulo(&layout.nome().to_uppercase()).foreground(Semantic::Ink),
                Spacer::new(),
                Text::new("teclas 1–8").style(TextStyle::Caption).foreground(Semantic::InkMuted),
                IconButton::new(if fixada { IconName::PinOff } else { IconName::Pin })
                    .label(if fixada { "Soltar a janela" } else { "Manter a janela por cima" })
                    .selected(fixada)
                    .on_click(move || pino.toggle()),
            ))
            .spacing(8.0)
            .align(Align::Center),
        ))
        .spacing(6.0)
        .align(Align::Stretch)
        .padding(Insets { top: 12.0, right: 16.0, bottom: 0.0, left: 16.0 });
        let agora = agora_ms();
        // O tamanho da janela decide entre uma coluna e duas, e quanto a pista e o Zen crescem.
        let tela_tam = Tela::de(cx.viewport());
        // A câmera e a inclinação da pista, escolhidas nos botões sobre ela.
        let perseguir = cx.use_state(|| false);
        let inclinada = cx.use_state(|| true);
        // O tema vale para o gráfico do Foco, que só aceita `Color` nas séries.
        let tema = *cx.theme();
        // A rolagem volta ao topo quando muda o layout ou a sessão; um retrato novo da mesma sessão,
        // a cada segundo, não mexe nela (#1190).
        let chave = chave_da_rolagem(aba.get(), dados.get().as_ref().map(|f| f.sessao.as_str()));
        let corpo: Box<dyn View> = match dados.get() {
            Some(f) => {
                let p = painel(&f, agora);
                match layout {
                    Layout::Cockpit => tela_cockpit(&f, agora, &perseguir, &inclinada, tela_tam),
                    Layout::Linha => layouts::linha(&f, &p),
                    Layout::Foco => layouts::foco(&f, &p, &tema, tela_tam),
                    Layout::Compacto => layouts::compacto(&f, &p),
                    Layout::Tempo => layouts::tempo(&f, &p, agora),
                    Layout::Bordo => layouts::bordo(&f, &p, tela_tam),
                    Layout::Checklist => layouts::checklist(&f, &p),
                    Layout::Zen => layouts::zen(&f, &p, tela_tam),
                }
            }
            None => Box::new(tela_vazia()),
        };
        // A barra fica fixa no topo; só o corpo rola, em qualquer layout.
        let rolagem = Keyed::new(chave, ScrollView::new((corpo,)).align(Align::Stretch));
        // A tela ocupa a janela inteira, com a margem lateral que cada layout já põe.
        let tela = VStack::new((barra, rolagem)).spacing(0.0).align(Align::Stretch).grow(1.0);
        let raiz = VStack::new((tela,)).align(Align::Stretch).grow(1.0).background(Semantic::Canvas);
        cx.child(&raiz)
    }
}

/// A identidade da rolagem do corpo: muda com o layout e com a sessão, e só com eles.
fn chave_da_rolagem(layout: usize, sessao: Option<&str>) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    layout.hash(&mut h);
    sessao.hash(&mut h);
    h.finish()
}

/// O título pequeno em caixa alta de um grupo ("AGORA", "DEPOIS"). O RavenRS não tem um estilo
/// de sobretítulo: é `Caption` com peso semibold.
fn rotulo(s: &str) -> Text {
    Text::new(s).style(TextStyle::Caption).font_weight(Weight::SEMIBOLD).foreground(Semantic::InkMuted)
}

fn tela_vazia() -> impl View {
    VStack::new((
        Spacer::new(),
        EmptyState::new("Sem sinal do carro").icon(IconName::WifiOff).description(
            "Esperando o lista-fixa gravar a primeira volta. Abra uma sessão do Claude Code com o mod \
             lista-fixa 0.6 ou mais novo. Ele grava em ~/.claude/lista-fixa/cockpit.",
        ),
        Spacer::new(),
    ))
    .padding(24.0)
    .align(Align::Stretch)
    .grow(1.0)
}

/// A partir desta largura de janela, os layouts usam duas colunas.
///
/// Provisório: o tema do RavenRS ainda não tem token de breakpoint (alexkads/RavenRS#1179).
/// Quando tiver, a troca passa a ser pela classe de tamanho do tema.
const DUAS_COLUNAS: f32 = 720.0;

/// A margem de cada lado da tela, a mesma do `padding(16.0)` dos layouts.
const MARGEM: f32 = 16.0;

/// O espaço entre as duas colunas.
const ENTRE_COLUNAS: f32 = 16.0;

/// O tamanho da janela, lido no `build`, e o que ele decide.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Tela {
    /// Largura da janela, em pontos.
    pub(crate) largura: f32,
    /// Altura da janela, em pontos.
    pub(crate) altura: f32,
}

impl Tela {
    fn de(tamanho: Size) -> Self {
        Self { largura: tamanho.width, altura: tamanho.height }
    }

    /// Duas colunas em vez de uma.
    pub(crate) fn larga(self) -> bool {
        self.largura >= DUAS_COLUNAS
    }

    /// A largura de uma coluna de conteúdo: a janela menos as margens, dividida por duas quando
    /// a tela é larga.
    pub(crate) fn coluna(self) -> f32 {
        let util = (self.largura - 2.0 * MARGEM).max(0.0);
        if self.larga() { (util - ENTRE_COLUNAS) / 2.0 } else { util }
    }
}

/// Uma coluna ou duas, conforme a tela: em janela larga, `esquerda` e `direita` lado a lado com a
/// mesma largura; em janela estreita, uma embaixo da outra.
pub(crate) fn colunas(
    tela: Tela,
    esquerda: impl View + 'static,
    direita: impl View + 'static,
) -> Box<dyn View> {
    if tela.larga() {
        Box::new(Grid::new(2, (esquerda, direita)).spacing(ENTRE_COLUNAS))
    } else {
        Box::new(VStack::new((esquerda, direita)).spacing(8.0).align(Align::Stretch))
    }
}

/// O tom do tempo de um setor, para o tempo no fim da linha: roxo o mais rápido, verde abaixo da
/// média, amarelo acima.
pub(crate) fn tom_do_tempo(tom: Tom) -> Option<Tone> {
    match tom {
        Tom::Roxo | Tom::Verde | Tom::Amarelo => Some(tom_do(cor_do_tom(tom))),
        Tom::Agora | Tom::Futuro => None,
    }
}

/// A tabela dos setores: "S1" na etiqueta, o tom no ícone, o nome no título e o tempo no fim,
/// na cor do tempo.
fn linha_setor(i: usize, s: &Setor, atual: bool) -> ListItem {
    let tempo = match (s.tom, s.minutos) {
        (Tom::Futuro, _) => "—".to_owned(),
        (_, Some(m)) => relogio(m),
        _ => "·".to_owned(),
    };
    let icone = match s.tom {
        Tom::Futuro => IconName::Circle,
        Tom::Agora => IconName::LoaderCircle,
        _ => IconName::Flag,
    };
    let mut linha = ListItem::new(s.titulo.clone())
        .tag(format!("S{}", i + 1))
        .icon(icone)
        .tone(tom_do(cor_do_tom(s.tom)))
        .trailing(tempo)
        .selected(atual);
    if let Some(tom) = tom_do_tempo(s.tom) {
        linha = linha.trailing_tone(tom);
    }
    if s.tom == Tom::Futuro {
        linha = linha.muted();
    }
    linha
}

/// O estado de um setor na pista.
fn estado(tom: Tom) -> SegmentState {
    match tom {
        Tom::Agora => SegmentState::Current,
        Tom::Futuro => SegmentState::Upcoming,
        _ => SegmentState::Done,
    }
}

/// A pista da sessão: um setor por passo, do tamanho do tempo dele, mais sinuoso quanto mais
/// difícil; o carro onde o trabalho está, as bandeiras pela saúde e o box quando o rádio chama.
fn pista(
    f: &Foto,
    p: &Painel,
    carro: f32,
    perseguir: &State<bool>,
    inclinada: &State<bool>,
    altura: f32,
) -> impl View + use<> {
    let segmentos: Vec<TrackSegment> = foto::trechos(f, p)
        .into_iter()
        .zip(&p.setores)
        .enumerate()
        .map(|(i, (t, s))| {
            TrackSegment::new(t.peso)
                .difficulty(t.dificuldade)
                .seed(t.semente)
                .tone(tom_do(cor_do_tom(t.tom)))
                .label(format!("S{}", i + 1))
                .detail(s.titulo.clone())
                .state(estado(t.tom))
        })
        .collect();
    let setores = segmentos.len().max(1);
    let setor = (carro.max(0.0) as usize).min(setores - 1);
    let fracao = (carro - setor as f32).clamp(0.0, 0.999);
    let concluida = f.lista.concluida;
    let bandeira = match (concluida, p.nivel) {
        (true, _) => Flag::Checkered,
        (_, 2) => Flag::Red,
        (_, 1) => Flag::Yellow,
        _ => Flag::Green,
    };
    let box_chamado = p.radio.0 == "BOX, BOX";
    let mapa = TrackMap::new(segmentos)
        .perspective(if inclinada.get() { TrackView::tilted() } else { TrackView::Flat })
        .camera(if perseguir.get() { TrackCamera::Chase } else { TrackCamera::Overview })
        .marker(setor, fracao)
        .marker_shape(MarkerShape::Car)
        .flag(bandeira)
        .pit_lane(true)
        .marker_in_pit(box_chamado)
        .drs_zones(true)
        .celebrate(concluida)
        .height(altura)
        .label("Pista da sessão");
    let (c, t) = (perseguir.clone(), inclinada.clone());
    let botoes = HStack::new((
        IconButton::new(IconName::Map).label("Pista inteira").selected(!perseguir.get()).on_click({
            let c = c.clone();
            move || c.set(false)
        }),
        IconButton::new(IconName::Navigation)
            .label("Câmera atrás do carro")
            .selected(perseguir.get())
            .on_click(move || c.set(true)),
        Spacer::new(),
        IconButton::new(IconName::Eye)
            .label("Pista inclinada")
            .selected(inclinada.get())
            .on_click(move || t.set(!t.get())),
    ))
    .spacing(4.0)
    .align(Align::Center);
    VStack::new((botoes, mapa)).spacing(4.0).align(Align::Stretch)
}

fn telemetria(titulo: &str, valor: String, nota: String, tom: Tone) -> impl View + use<> {
    Card::new(Stat::new(titulo, valor).caption(nota).value_tone(tom)).padding(10.0).grow(1.0)
}

/// As 15 luzes de troca: 5 verdes, 5 vermelhas e 5 azuis, acesas conforme o contexto gasto; no
/// nível crítico, todas acendem e piscam.
fn luzes(leds: usize, nivel: u8) -> LedBar {
    let barra = LedBar::new(15)
        .zones(vec![(1.0 / 3.0, Semantic::Success), (2.0 / 3.0, Semantic::Danger), (1.0, Semantic::Accent)])
        .label("Luzes de troca");
    if nivel == 2 { barra.value(1.0).alarm(1.0) } else { barra.value(leds.min(15) as f32 / 15.0) }
}

/// A legenda das cores da trajetória.
fn legenda(tom: Tom, s: &str) -> impl View + use<> {
    HStack::new((
        Dot::new().tone(tom_do(cor_do_tom(tom))),
        Text::new(s).style(TextStyle::Caption).foreground(Semantic::InkMuted),
    ))
    .spacing(4.0)
    .align(Align::Center)
}

fn tela_cockpit(
    f: &Foto,
    agora: f64,
    perseguir: &State<bool>,
    inclinada: &State<bool>,
    tela: Tela,
) -> Box<dyn View> {
    let p: Painel = painel(f, agora);
    let total = f.lista.passos.len().max(1);
    let volta = (p.feitos + 1).min(total);
    let (delta_txt, delta_tom) = match p.delta {
        Some(d) if d > 0.0 => (format!("+{}", relogio(d)), Tone::Danger),
        Some(d) => (format!("−{}", relogio(-d)), Tone::Success),
        None => ("±0:00".to_owned(), Tone::Neutral),
    };
    let chegada = p.faltam.map_or_else(|| "chegada —".to_owned(), |m| format!("faltam ~{}", relogio(m)));
    let versao = f.r#mod.clone().unwrap_or_default();
    let progresso = {
        let frac = match (p.atual, p.media, p.setores.get(p.atual.unwrap_or(0)).and_then(|s| s.minutos)) {
            (Some(_), Some(m), Some(d)) if m > 0.0 => (d / m).min(0.95),
            (Some(_), _, _) => 0.5,
            _ => 0.0,
        };
        ((p.feitos as f64 + frac) / total as f64) as f32
    };
    let combustivel = p.combustivel.unwrap_or(100.0);
    let tom_comb = match p.nivel {
        0 => Tone::Success,
        n => tom_do(cor_do_nivel(n)),
    };
    let disco = f.saude.disco_gb;
    let tom_disco = match disco {
        Some(d) if d < 30.0 => Tone::Danger,
        Some(d) if d < 60.0 => Tone::Warning,
        _ => Tone::Neutral,
    };
    let (radio_t, radio_m) = p.radio.clone();
    let radio_tom = match radio_t.as_str() {
        "BOX, BOX" => Tone::Danger,
        "BANDEIRA QUADRICULADA" => Tone::Neutral,
        _ if p.nivel == 1 => Tone::Warning,
        _ => Tone::Success,
    };
    let setores: Vec<_> =
        p.setores.iter().enumerate().map(|(i, s)| linha_setor(i, s, Some(i) == p.atual)).collect();
    let custo = f.saude.custo.map_or_else(|| "—".to_owned(), |c| format!("US$ {c:.2}").replace('.', ","));

    // A pista acompanha a largura da coluna: 150 de altura na janela de 400 pt, até 360 numa tela
    // larga. O card tira 20 de borda e de recuo.
    let altura_pista = ((tela.coluna() - 20.0) * 0.42).clamp(150.0, 360.0);
    let placar = HStack::new((
        Stat::new("Volta", format!("{volta}/{total}")).large(),
        Spacer::new(),
        VStack::new((
            Badge::new(delta_txt).tone(delta_tom),
            Text::new(format!("{chegada} · {versao}"))
                .style(TextStyle::Caption)
                .foreground(Semantic::InkMuted),
            Text::new(f.pasta.clone()).style(TextStyle::Caption).foreground(Semantic::InkMuted),
        ))
        .spacing(4.0)
        .align(Align::End),
    ))
    .align(Align::Center);
    let mapa = Card::new(
        VStack::new((
            pista(f, &p, progresso * total as f32, perseguir, inclinada, altura_pista),
            // A legenda no meio; a pista estica na largura do card.
            HStack::new((
                Spacer::new(),
                legenda(Tom::Roxo, "mais rápido"),
                legenda(Tom::Verde, "abaixo da média"),
                legenda(Tom::Amarelo, "acima"),
                Spacer::new(),
            ))
            .spacing(12.0),
        ))
        .spacing(6.0)
        .align(Align::Stretch),
    )
    .padding(8.0);
    let telemetria = HStack::new((
        telemetria("Combustível", format!("{combustivel:.0}%"), "contexto livre".to_owned(), tom_comb),
        telemetria(
            "Ritmo",
            p.media.map_or_else(|| "—".to_owned(), relogio),
            "por setor".to_owned(),
            Tone::Neutral,
        ),
        telemetria("Disco", disco.map_or_else(|| "—".to_owned(), |d| format!("{d:.0} GB")), custo, tom_disco),
    ))
    .spacing(6.0);
    let radio = Alert::new(radio_t, radio_m).tone(radio_tom);
    let lista = List::new(setores).compact();
    // A rolagem é a do corpo, em `Cockpit::build`, a mesma dos outros layouts (#1190).
    if tela.larga() {
        // À esquerda o carro (placar, luzes, pista e telemetria); à direita os setores e o rádio.
        let esquerda = VStack::new((placar, luzes(p.leds, p.nivel), mapa, telemetria))
            .spacing(8.0)
            .align(Align::Stretch);
        let direita = VStack::new((lista, radio)).spacing(8.0).align(Align::Stretch);
        Box::new(
            VStack::new((colunas(tela, esquerda, direita),))
                .spacing(8.0)
                .padding(MARGEM)
                .align(Align::Stretch),
        )
    } else {
        Box::new(
            VStack::new((placar, luzes(p.leds, p.nivel), mapa, lista, telemetria, radio))
                .spacing(8.0)
                .padding(MARGEM)
                .align(Align::Stretch),
        )
    }
}

/// A entrada do navegador: o cockpit no `<canvas id="raven-canvas">`, com o retrato vindo do
/// servidor estático (`web/cockpit/<id>.json`, #1183). Com `?demo` na URL, mostra a sessão de
/// exemplo; com `?sessao=<id>`, aquela sessão; sem nada, a que `cockpit/atual.json` apontar.
#[cfg(target_arch = "wasm32")]
mod web_entry {
    use std::cell::RefCell;

    use wasm_bindgen::prelude::*;

    thread_local! {
        static APP: RefCell<Option<ravenrs::web::WebApp>> = const { RefCell::new(None) };
    }

    /// Roda sozinha quando o módulo é instanciado.
    #[wasm_bindgen(start)]
    pub fn start() {
        console_error_panic_hook::set_once();
        let busca = web_sys::window().and_then(|w| w.location().search().ok()).unwrap_or_default();
        let fonte = if busca.contains("demo") {
            super::Fonte::Fixa(super::foto::demo(super::agora_ms()))
        } else {
            super::Fonte::Web(super::endereco::alvo(&busca))
        };
        wasm_bindgen_futures::spawn_local(async move {
            let opcoes =
                ravenrs::web::WebOptions::new("raven-canvas").theme(ravenrs::prelude::Theme::raven_dark());
            match ravenrs::web::start(super::app(fonte), opcoes).await {
                Ok(app) => APP.with(|a| *a.borrow_mut() = Some(app)),
                Err(e) => web_sys::console::error_1(&e.to_string().into()),
            }
        });
    }

    /// Desmonta o app e solta os ouvintes e a GPU.
    #[wasm_bindgen]
    pub fn stop() {
        APP.with(|a| a.borrow_mut().take());
    }
}
