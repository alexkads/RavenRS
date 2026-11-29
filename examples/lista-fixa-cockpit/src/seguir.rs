//! Qual sessão a janela nativa mostra, seguindo a que está na tela do Claude Desktop (#1187).
//!
//! O mod grava `cockpit/atual.json` (`{"versao":1,"sessao":"<id>"}`) sempre que uma sessão ganha
//! a tela e no clique do botão Cockpit. Na primeira tela vale o `--sessao <id>`; depois, cada vez
//! que o `atual.json` aponta outra sessão, a janela passa a mostrar essa.

use std::path::Path;

use crate::endereco;
use crate::foto::{self, Foto};

/// Lembra o que o `atual.json` apontou da última vez e qual sessão está na tela.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Seguidor {
    /// O `--sessao` pedido, que vale só para a primeira tela.
    inicial: Option<String>,
    /// A sessão que o `atual.json` apontou na última leitura em que ele era válido.
    apontada: Option<String>,
    /// A sessão na tela; nenhuma é a viva mais recente.
    mostrando: Option<String>,
    /// Já houve a primeira leitura.
    comecou: bool,
}

impl Seguidor {
    /// Começa pela sessão `--sessao`, se houver.
    pub fn novo(sessao: Option<String>) -> Self {
        Self { inicial: sessao, ..Self::default() }
    }

    /// Uma leitura do `atual.json`: a sessão que ele aponta agora, já validada (nenhuma se ele não
    /// existe ou não vale). Devolve a sessão a mostrar; nenhuma é a viva mais recente.
    ///
    /// Na primeira leitura vale o `--sessao`, e sem ele a apontada. Depois, só uma sessão apontada
    /// diferente da anterior troca a tela; um `atual.json` que some não troca nada.
    pub fn passo(&mut self, apontada: Option<String>) -> Option<&str> {
        if !self.comecou {
            self.comecou = true;
            self.mostrando = self.inicial.clone().or_else(|| apontada.clone());
        } else if apontada.is_some() && apontada != self.apontada {
            self.mostrando = apontada.clone();
        }
        if apontada.is_some() {
            self.apontada = apontada;
        }
        self.mostrando.as_deref()
    }
}

/// A sessão que o `atual.json` da pasta aponta, ou nenhuma se ele não existe ou não vale.
pub fn apontada(pasta: &Path) -> Option<String> {
    endereco::sessao_atual(&std::fs::read_to_string(pasta.join("atual.json")).ok()?)
}

/// Uma leitura da pasta: o retrato da sessão que o seguidor escolhe agora.
pub fn ler(pasta: &Path, seguidor: &mut Seguidor) -> Option<Foto> {
    match seguidor.passo(apontada(pasta)) {
        Some(id) => foto::da_sessao(pasta, id),
        None => foto::mais_recente(pasta),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn s(id: &str) -> Option<String> {
        Some(id.to_owned())
    }

    #[test]
    fn segue_o_atual_quando_ele_muda_de_a_para_b() {
        let mut g = Seguidor::novo(None);
        assert_eq!(g.passo(s("a")), Some("a"));
        assert_eq!(g.passo(s("a")), Some("a"));
        assert_eq!(g.passo(s("b")), Some("b"));
        // Voltar para A também é uma troca.
        assert_eq!(g.passo(s("a")), Some("a"));
    }

    #[test]
    fn o_sessao_vale_ate_o_atual_mudar() {
        let mut g = Seguidor::novo(s("a"));
        // O atual.json aponta C desde antes: a janela abre na A pedida.
        assert_eq!(g.passo(s("c")), Some("a"));
        assert_eq!(g.passo(s("c")), Some("a"));
        // O atual.json muda: a janela segue.
        assert_eq!(g.passo(s("b")), Some("b"));
    }

    #[test]
    fn sem_sessao_e_sem_atual_fica_a_mais_recente() {
        let mut g = Seguidor::novo(None);
        assert_eq!(g.passo(None), None);
        assert_eq!(g.passo(None), None);
        // Quando o atual.json aparece, a janela passa a segui-lo.
        assert_eq!(g.passo(s("b")), Some("b"));
    }

    #[test]
    fn um_atual_que_some_nao_troca_nada() {
        let mut g = Seguidor::novo(None);
        assert_eq!(g.passo(s("a")), Some("a"));
        assert_eq!(g.passo(None), Some("a"));
        // Ele volta apontando a mesma sessão: nada muda.
        assert_eq!(g.passo(s("a")), Some("a"));
    }

    #[test]
    fn na_pasta_a_troca_do_atual_de_a_para_b_mostra_b() {
        let pasta = std::env::temp_dir().join(format!("cockpit-seguir-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&pasta);
        let _ = std::fs::create_dir_all(&pasta);
        let retrato = |id: &str, escrito: u32| {
            format!(
                r#"{{"versao":1,"sessao":"{id}","pasta":"app","escrito":{escrito},"encerrada":false,
                "lista":{{"passos":[],"comecou":0,"rodando":true,"concluida":false,"espera":null}},"saude":{{}}}}"#
            )
        };
        // B é a mais recente, mas o atual.json aponta A.
        let _ = std::fs::write(pasta.join("sessao-a.json"), retrato("sessao-a", 5));
        let _ = std::fs::write(pasta.join("sessao-b.json"), retrato("sessao-b", 9));
        let atual =
            |id: &str| std::fs::write(pasta.join("atual.json"), format!(r#"{{"versao":1,"sessao":"{id}"}}"#));
        let _ = atual("sessao-a");
        let mut g = Seguidor::novo(None);
        let mostrada = |g: &mut Seguidor| ler(&pasta, g).map(|f| f.sessao);
        assert_eq!(mostrada(&mut g).as_deref(), Some("sessao-a"));
        let _ = atual("sessao-b");
        assert_eq!(mostrada(&mut g).as_deref(), Some("sessao-b"));
        // Recusas: outra versão e um id que sai da pasta não trocam a sessão na tela.
        let _ = std::fs::write(pasta.join("atual.json"), r#"{"versao":2,"sessao":"sessao-a"}"#);
        assert_eq!(mostrada(&mut g).as_deref(), Some("sessao-b"));
        let _ = std::fs::write(pasta.join("atual.json"), r#"{"versao":1,"sessao":"../sessao-a"}"#);
        assert_eq!(mostrada(&mut g).as_deref(), Some("sessao-b"));
        let _ = std::fs::remove_file(pasta.join("atual.json"));
        assert_eq!(mostrada(&mut g).as_deref(), Some("sessao-b"));
        let _ = std::fs::remove_dir_all(&pasta);
    }
}
