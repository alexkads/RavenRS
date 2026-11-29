//! O retrato da sessão que o mod lista-fixa grava em `~/.claude/lista-fixa/cockpit/<sessão>.json`
//! (versão 1), e as contas que o cockpit faz em cima dele.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

/// A versão do arquivo que este app entende.
pub const VERSAO: u32 = 1;

/// Um passo da lista de atividades.
#[derive(Clone, Debug, Default, Deserialize, Serialize, PartialEq)]
pub struct Passo {
    /// O texto do passo.
    pub titulo: String,
    /// `feito`, `agora` ou `pendente`.
    pub situacao: String,
    /// ms em que o passo começou.
    #[serde(default)]
    pub inicio: Option<f64>,
    /// ms em que o passo terminou.
    #[serde(default)]
    pub fim: Option<f64>,
}

/// A lista da sessão.
#[derive(Clone, Debug, Default, Deserialize, Serialize, PartialEq)]
pub struct Lista {
    /// Os passos, em ordem.
    #[serde(default)]
    pub passos: Vec<Passo>,
    /// ms do começo da lista.
    #[serde(default)]
    pub comecou: f64,
    /// O Claude está trabalhando agora.
    #[serde(default)]
    pub rodando: bool,
    /// Todos os passos feitos, ou o turno encerrou a lista.
    #[serde(default)]
    pub concluida: bool,
    /// Quem a sessão espera quando parada: `fundo` (uma máquina) ou `pergunta` (você).
    #[serde(default)]
    pub espera: Option<String>,
}

/// Contexto, custo e disco.
#[derive(Clone, Debug, Default, Deserialize, Serialize, PartialEq)]
pub struct Saude {
    /// Percentual do contexto usado.
    #[serde(default)]
    pub contexto: Option<f64>,
    /// US$ da sessão.
    #[serde(default)]
    pub custo: Option<f64>,
    /// GB livres no disco.
    #[serde(default, rename = "discoGB")]
    pub disco_gb: Option<f64>,
}

/// O arquivo inteiro.
#[derive(Clone, Debug, Default, Deserialize, Serialize, PartialEq)]
pub struct Foto {
    /// A versão do formato.
    #[serde(default)]
    pub versao: u32,
    /// A versão do mod que escreveu.
    #[serde(default)]
    pub r#mod: Option<String>,
    /// O id da sessão.
    #[serde(default)]
    pub sessao: String,
    /// A pasta do projeto, só o último nome.
    #[serde(default)]
    pub pasta: String,
    /// ms da escrita.
    #[serde(default)]
    pub escrito: f64,
    /// A sessão acabou.
    #[serde(default)]
    pub encerrada: bool,
    /// A lista de atividades.
    #[serde(default)]
    pub lista: Lista,
    /// A saúde da sessão.
    #[serde(default)]
    pub saude: Saude,
}

/// Lê um retrato; `None` quando o arquivo não é da versão conhecida.
pub fn ler(texto: &str) -> Option<Foto> {
    let foto: Foto = serde_json::from_str(texto).ok()?;
    (foto.versao == VERSAO).then_some(foto)
}

/// A pasta onde o mod grava: `$HOME/.claude/lista-fixa/cockpit`.
pub fn pasta_padrao() -> Option<PathBuf> {
    std::env::var_os("HOME").map(|home| Path::new(&home).join(".claude/lista-fixa/cockpit"))
}

/// O retrato da sessão `id` na pasta, ou nada se o id não puder virar nome de arquivo, o arquivo
/// não existir ou não for um retrato desta versão.
pub fn da_sessao(pasta: &Path, id: &str) -> Option<Foto> {
    // O id vira nome de arquivo: só o que não pode sair da pasta (#1185).
    if !crate::endereco::id_valido(id) {
        return None;
    }
    ler(&std::fs::read_to_string(pasta.join(format!("{id}.json"))).ok()?)
}

/// O retrato mais recente da pasta, deixando de lado as sessões encerradas quando há outra viva.
pub fn mais_recente(pasta: &Path) -> Option<Foto> {
    let mut fotos: Vec<Foto> = std::fs::read_dir(pasta)
        .ok()?
        .filter_map(Result::ok)
        .filter(|e| e.path().extension().is_some_and(|x| x == "json"))
        .filter_map(|e| std::fs::read_to_string(e.path()).ok())
        .filter_map(|t| ler(&t))
        .collect();
    fotos.sort_by(|a, b| b.escrito.total_cmp(&a.escrito));
    let viva = fotos.iter().position(|f| !f.encerrada);
    match viva {
        Some(i) => Some(fotos.swap_remove(i)),
        None => fotos.into_iter().next(),
    }
}

/// A cor de um setor na tela de tempos, como na F1.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tom {
    /// O setor mais rápido da sessão.
    Roxo,
    /// Abaixo da média.
    Verde,
    /// Acima da média.
    Amarelo,
    /// O setor em andamento.
    Agora,
    /// Ainda não começou.
    Futuro,
}

/// Um setor já com o tempo e a cor.
#[derive(Clone, Debug, PartialEq)]
pub struct Setor {
    /// O título do passo.
    pub titulo: String,
    /// Minutos gastos (ou até agora, no setor em andamento).
    pub minutos: Option<f64>,
    /// A cor.
    pub tom: Tom,
}

/// As contas do cockpit num instante.
#[derive(Clone, Debug, PartialEq)]
pub struct Painel {
    /// Os setores, um por passo.
    pub setores: Vec<Setor>,
    /// Passos feitos.
    pub feitos: usize,
    /// Índice do setor em andamento.
    pub atual: Option<usize>,
    /// Média dos setores feitos, em minutos.
    pub media: Option<f64>,
    /// Setor atual menos a média, em minutos.
    pub delta: Option<f64>,
    /// Minutos que faltam, pela média.
    pub faltam: Option<f64>,
    /// Combustível: o contexto livre, 0 a 100.
    pub combustivel: Option<f64>,
    /// Quantos dos 15 LEDs acendem.
    pub leds: usize,
    /// O nível do aviso: 0 calmo, 1 atenção, 2 crítico.
    pub nivel: u8,
    /// O rádio do box: título e mensagem.
    pub radio: (String, String),
}

fn minutos(ms: f64) -> f64 {
    (ms / 60_000.0).max(0.0)
}

/// Faz as contas do cockpit para o instante `agora` (ms).
pub fn painel(f: &Foto, agora: f64) -> Painel {
    let passos = &f.lista.passos;
    let feitos = passos.iter().filter(|p| p.situacao == "feito").count();
    let atual = passos.iter().position(|p| p.situacao == "agora");
    let tempos: Vec<Option<f64>> = passos
        .iter()
        .map(|p| match (p.situacao.as_str(), p.inicio, p.fim) {
            ("feito", Some(i), Some(f)) => Some(minutos(f - i)),
            ("agora", Some(i), _) => Some(minutos(agora - i)),
            _ => None,
        })
        .collect();
    let feitos_t: Vec<f64> =
        passos.iter().zip(&tempos).filter(|(p, _)| p.situacao == "feito").filter_map(|(_, t)| *t).collect();
    let media = (!feitos_t.is_empty()).then(|| feitos_t.iter().sum::<f64>() / feitos_t.len() as f64);
    let melhor = feitos_t.iter().copied().reduce(f64::min);
    let setores = passos
        .iter()
        .zip(&tempos)
        .map(|(p, t)| Setor {
            titulo: p.titulo.clone(),
            minutos: *t,
            tom: match p.situacao.as_str() {
                "agora" => Tom::Agora,
                "feito" => match (t, melhor, media) {
                    (Some(t), Some(m), _) if (*t - m).abs() < 1e-9 => Tom::Roxo,
                    (Some(t), _, Some(md)) if *t <= md => Tom::Verde,
                    (Some(_), _, Some(_)) => Tom::Amarelo,
                    _ => Tom::Verde,
                },
                _ => Tom::Futuro,
            },
        })
        .collect();
    let decorrido = atual.and_then(|i| tempos.get(i).copied().flatten());
    let delta = decorrido.zip(media).map(|(d, m)| d - m);
    let restantes = passos.iter().filter(|p| p.situacao == "pendente").count() as f64;
    let faltam = media.map(|m| restantes * m + decorrido.map_or(0.0, |d| (m - d).max(0.0)));
    let contexto = f.saude.contexto;
    let nivel_ctx = match contexto {
        Some(c) if c >= 80.0 => 2,
        Some(c) if c >= 60.0 => 1,
        _ => 0,
    };
    let nivel_disco = match f.saude.disco_gb {
        Some(d) if d < 30.0 => 2,
        Some(d) if d < 60.0 => 1,
        _ => 0,
    };
    let nivel = nivel_ctx.max(nivel_disco);
    let leds = contexto.map_or(0, |c| ((c / 100.0) * 15.0).round().clamp(0.0, 15.0) as usize);
    let nome_atual = atual.and_then(|i| passos.get(i)).map(|p| p.titulo.clone()).unwrap_or_default();
    let radio = if f.lista.concluida {
        ("BANDEIRA QUADRICULADA".to_owned(), format!("Corrida completa: {feitos} setores. Bom trabalho."))
    } else if nivel_ctx == 2 {
        (
            "BOX, BOX".to_owned(),
            format!(
                "Combustível em {:.0}%. Entra no box agora: /compact foco no passo \"{nome_atual}\".",
                100.0 - contexto.unwrap_or(0.0)
            ),
        )
    } else if nivel_disco == 2 {
        (
            "BOX, BOX".to_owned(),
            format!(
                "Disco com {:.0} GB livres. Limpe antes da próxima compilação.",
                f.saude.disco_gb.unwrap_or(0.0)
            ),
        )
    } else if f.lista.espera.as_deref() == Some("pergunta") {
        ("RÁDIO DO BOX".to_owned(), "O carro está parado esperando a sua resposta.".to_owned())
    } else if f.lista.espera.as_deref() == Some("fundo") {
        (
            "RÁDIO DO BOX".to_owned(),
            "Parado no box: esperando um comando em segundo plano terminar.".to_owned(),
        )
    } else if nivel_ctx == 1 {
        (
            "RÁDIO DO BOX".to_owned(),
            format!(
                "Combustível em {:.0}%. Dá para fechar este setor; planeje o box.",
                100.0 - contexto.unwrap_or(0.0)
            ),
        )
    } else {
        let msg = match (delta, melhor) {
            (Some(d), _) if d > 0.0 => {
                format!("Setor {:+.0} min acima da média. Sem pressa, mantém a linha.", d)
            }
            (_, Some(_)) => "Ritmo bom. Mantém.".to_owned(),
            _ => "Volta de apresentação. Boa corrida.".to_owned(),
        };
        ("RÁDIO DO BOX".to_owned(), msg)
    };
    Painel {
        setores,
        feitos,
        atual,
        media,
        delta,
        faltam,
        combustivel: contexto.map(|c| (100.0 - c).clamp(0.0, 100.0)),
        leds,
        nivel,
        radio,
    }
}

/// Um setor do circuito: a cor, o tamanho na volta e quão sinuoso ele é.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Trecho {
    /// A cor do tempo do setor.
    pub tom: Tom,
    /// O tamanho relativo do setor na volta (minutos, medidos ou previstos).
    pub peso: f32,
    /// De 0 (reta) a 1 (chicanes e grampos).
    pub dificuldade: f32,
    /// Fixa o desenho do setor: vem do título do passo.
    pub semente: u32,
}

/// Palavras que marcam um passo de risco: ele vira um setor mais sinuoso.
const DESAFIOS: [&str; 14] = [
    "testar",
    "teste",
    "validar",
    "migrar",
    "migração",
    "refator",
    "deploy",
    "release",
    "corrigir",
    "bug",
    "investigar",
    "pr",
    "merge",
    "produção",
];

fn semente(texto: &str) -> u32 {
    texto.bytes().fold(0x811C_9DC5_u32, |h, b| (h ^ u32::from(b)).wrapping_mul(0x0100_0193))
}

/// Os setores do circuito a partir da lista: um por passo. O tamanho segue o tempo (gasto,
/// ou a média para o que não começou); a dificuldade sobe quando o passo levou mais que a
/// média ou tem cara de desafio (testar, validar, migrar, deploy, PR…).
pub fn trechos(_f: &Foto, p: &Painel) -> Vec<Trecho> {
    let media = p.media.unwrap_or(8.0).max(1.0);
    p.setores
        .iter()
        .map(|s| {
            let titulo = s.titulo.to_lowercase();
            let desafio = titulo
                .split(|c: char| !c.is_alphanumeric() && c != 'ç' && c != 'ã')
                .any(|palavra| DESAFIOS.iter().any(|d| palavra.starts_with(d)));
            let pelo_tempo = match (s.tom, s.minutos) {
                (Tom::Futuro, _) | (_, None) => 0.25,
                (_, Some(m)) => ((m / media) - 0.6) / 1.4,
            };
            let dificuldade = (pelo_tempo as f32 + if desafio { 0.4 } else { 0.0 }).clamp(0.0, 1.0);
            let peso = match (s.tom, s.minutos) {
                (Tom::Futuro, _) | (_, None) => media,
                (Tom::Agora, Some(m)) => m.max(media),
                (_, Some(m)) => m,
            };
            Trecho {
                tom: s.tom,
                peso: peso.max(media * 0.35) as f32,
                dificuldade,
                semente: semente(&s.titulo),
            }
        })
        .collect()
}

/// `12:05` a partir de minutos.
pub fn relogio(min: f64) -> String {
    let s = (min * 60.0).round().max(0.0) as u64;
    format!("{}:{:02}", s / 60, s % 60)
}

/// Uma sessão de exemplo, para o modo `--demo` e os testes.
pub fn demo(agora: f64) -> Foto {
    let m = 60_000.0;
    let c = agora - 47.0 * m;
    let passo = |t: &str, s: &str, i: Option<f64>, f: Option<f64>| Passo {
        titulo: t.to_owned(),
        situacao: s.to_owned(),
        inicio: i,
        fim: f,
    };
    Foto {
        versao: VERSAO,
        r#mod: Some("v0.6.0".to_owned()),
        sessao: "demo".to_owned(),
        pasta: "RavenRS".to_owned(),
        escrito: agora,
        encerrada: false,
        lista: Lista {
            passos: vec![
                passo("Levantar pendências do Comunhão", "feito", Some(c), Some(c + 4.0 * m)),
                passo("Subir o RavenRS para o master", "feito", Some(c + 4.0 * m), Some(c + 23.0 * m)),
                passo("Trocar leituras tipadas (#866)", "feito", Some(c + 23.0 * m), Some(c + 29.0 * m)),
                passo("Trocar money.rs e rateio (#858)", "agora", Some(c + 29.0 * m), None),
                passo("Trocar ComunhaoLista (#865)", "pendente", None, None),
                passo("Validar, abrir PR e limpar disco", "pendente", None, None),
            ],
            comecou: c,
            rodando: true,
            concluida: false,
            espera: None,
        },
        saude: Saude { contexto: Some(49.0), custo: Some(26.92), disco_gb: Some(58.0) },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn le_o_arquivo_do_mod_e_recusa_outra_versao() {
        let texto = r#"{"versao":1,"sessao":"s","pasta":"app","escrito":5,"encerrada":false,
            "lista":{"passos":[{"titulo":"Ler","situacao":"feito","inicio":0,"fim":60000}],"comecou":0,"rodando":true,"concluida":false,"espera":null},
            "saude":{"contexto":72,"tokens":1,"janela":2,"custo":1.5,"discoGB":58,"limites":[]},"trabalhos":[]}"#;
        let foto = ler(texto).unwrap_or_default();
        assert_eq!(foto.pasta, "app");
        assert_eq!(foto.saude.disco_gb, Some(58.0));
        assert_eq!(ler(&texto.replace("\"versao\":1", "\"versao\":2")), None);
    }

    #[test]
    fn abre_a_sessao_pedida_pelo_id_e_recusa_id_que_sai_da_pasta() {
        let pasta = std::env::temp_dir().join(format!("cockpit-sessao-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&pasta);
        let texto = r#"{"versao":1,"sessao":"abc-1","pasta":"app","escrito":5,"encerrada":false,
            "lista":{"passos":[],"comecou":0,"rodando":true,"concluida":false,"espera":null},
            "saude":{}}"#;
        let _ = std::fs::write(pasta.join("abc-1.json"), texto);
        // Outra sessão mais nova na mesma pasta: o --sessao escolhe a pedida, não a mais recente.
        let _ = std::fs::write(
            pasta.join("xyz-2.json"),
            texto.replace("abc-1", "xyz-2").replace("\"escrito\":5", "\"escrito\":9"),
        );
        assert_eq!(da_sessao(&pasta, "abc-1").map(|f| f.sessao), Some("abc-1".to_owned()));
        assert_eq!(mais_recente(&pasta).map(|f| f.sessao), Some("xyz-2".to_owned()));
        assert_eq!(da_sessao(&pasta, "nao-existe"), None);
        for ruim in ["../abc-1", "a/b", "abc-1.json", ""] {
            assert_eq!(da_sessao(&pasta, ruim), None, "{ruim}");
        }
        let _ = std::fs::remove_dir_all(&pasta);
    }

    #[test]
    fn setores_ganham_as_cores_da_f1() {
        let agora = 1_000_000_000.0;
        let p = painel(&demo(agora), agora);
        let tons: Vec<Tom> = p.setores.iter().map(|s| s.tom).collect();
        assert_eq!(tons, vec![Tom::Roxo, Tom::Amarelo, Tom::Verde, Tom::Agora, Tom::Futuro, Tom::Futuro]);
        assert_eq!(p.feitos, 3);
        assert_eq!(p.atual, Some(3));
        assert_eq!(p.leds, 7);
        assert_eq!(p.nivel, 1, "disco abaixo de 60 GB é atenção");
        assert_eq!(relogio(p.media.unwrap_or_default()), "9:40");
    }

    #[test]
    fn o_circuito_segue_as_tarefas() {
        let agora = 1_000_000_000.0;
        let f = demo(agora);
        let t = trechos(&f, &painel(&f, agora));
        assert_eq!(t.len(), 6, "um setor por passo");
        // "Subir o RavenRS" levou 19 min contra 9:40 de média: setor sinuoso.
        assert!(t[1].dificuldade > 0.6, "{:?}", t[1]);
        // "Levantar pendências" levou 4 min: quase reta.
        assert!(t[0].dificuldade < 0.1, "{:?}", t[0]);
        // "Validar, abrir PR" ainda não começou, mas tem cara de desafio.
        assert!(t[5].dificuldade > t[4].dificuldade, "{:?} {:?}", t[4], t[5]);
        // O mesmo título dá sempre o mesmo desenho.
        assert_eq!(trechos(&f, &painel(&f, agora)), t);
    }

    #[test]
    fn contexto_alto_chama_o_box() {
        let agora = 1_000_000_000.0;
        let mut f = demo(agora);
        f.saude.contexto = Some(91.0);
        let p = painel(&f, agora);
        assert_eq!(p.nivel, 2);
        assert_eq!(p.radio.0, "BOX, BOX");
        assert!(p.radio.1.contains("/compact foco no passo \"Trocar money.rs e rateio (#858)\""));
    }
}
