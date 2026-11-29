//! De onde a página do navegador lê o retrato, servida por qualquer servidor estático (#1183).
//!
//! A pasta `web/` tem o symlink `cockpit -> ~/.claude/lista-fixa/cockpit`, onde o mod grava
//! `<id>.json`. Com `?sessao=<id>` na URL, a página lê `/cockpit/<id>.json`; sem ele, lê
//! `/cockpit/atual.json` (`{"versao":1,"sessao":"<id>"}`, gravado pelo mod) para saber qual.
//!
//! Tudo aqui é puro e compila em qualquer alvo, para os testes rodarem sem navegador.

use serde::Deserialize;

/// O arquivo que diz qual é a sessão atual.
pub const ATUAL: &str = "/cockpit/atual.json";

/// A versão do `atual.json` que a página entende.
const VERSAO_ATUAL: u32 = 1;

/// O tamanho máximo de um id: os do Claude Code são UUIDs de 36 letras.
const ID_MAXIMO: usize = 128;

/// Que retrato a página lê.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Alvo {
    /// O desta sessão, pedido na URL.
    Sessao(String),
    /// O da sessão que `atual.json` apontar.
    Atual,
}

/// Um id que pode virar nome de arquivo: letras, números, `-` e `_`, sem barra nem ponto. Assim
/// `?sessao=../x` nunca sai da pasta `cockpit/`.
pub fn id_valido(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= ID_MAXIMO
        && id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
}

/// O alvo da busca de uma URL (`?sessao=abc&x=1`, com ou sem o `?`). Um `sessao` vazio ou
/// inválido vale como ausente: a página lê a sessão atual.
pub fn alvo(busca: &str) -> Alvo {
    busca
        .trim_start_matches('?')
        .split('&')
        .filter_map(|par| par.split_once('='))
        .find(|(chave, _)| *chave == "sessao")
        .map(|(_, valor)| valor)
        .filter(|id| id_valido(id))
        .map_or(Alvo::Atual, |id| Alvo::Sessao(id.to_owned()))
}

/// O caminho do retrato da sessão `id`.
pub fn retrato(id: &str) -> String {
    format!("/cockpit/{id}.json")
}

#[derive(Deserialize)]
struct Atual {
    versao: u32,
    sessao: String,
}

/// O id que `atual.json` aponta, ou nada se o arquivo for de outra versão, não for JSON ou trouxer
/// um id que não pode virar nome de arquivo.
pub fn sessao_atual(texto: &str) -> Option<String> {
    let atual: Atual = serde_json::from_str(texto).ok()?;
    (atual.versao == VERSAO_ATUAL && id_valido(&atual.sessao)).then_some(atual.sessao)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_url_com_sessao_le_o_retrato_dela() {
        assert_eq!(alvo("?sessao=abc-123"), Alvo::Sessao("abc-123".to_owned()));
        assert_eq!(alvo("demo=0&sessao=0146dd3c_f3ce"), Alvo::Sessao("0146dd3c_f3ce".to_owned()));
        assert_eq!(retrato("abc-123"), "/cockpit/abc-123.json");
    }

    #[test]
    fn sem_sessao_ou_com_sessao_invalida_le_a_atual() {
        for busca in [
            "",
            "?",
            "?demo",
            "?sessao=",
            "?sessao=../etc/passwd",
            "?sessao=a/b",
            "?sessao=a.json",
            "?sessao",
        ] {
            assert_eq!(alvo(busca), Alvo::Atual, "{busca}");
        }
        assert_eq!(alvo(&format!("?sessao={}", "a".repeat(ID_MAXIMO + 1))), Alvo::Atual);
    }

    #[test]
    fn a_atual_aponta_a_sessao_e_recusa_outra_versao_ou_id_ruim() {
        assert_eq!(sessao_atual(r#"{"versao":1,"sessao":"abc"}"#), Some("abc".to_owned()));
        assert_eq!(sessao_atual(r#"{"versao":2,"sessao":"abc"}"#), None);
        assert_eq!(sessao_atual(r#"{"versao":1,"sessao":"../abc"}"#), None);
        assert_eq!(sessao_atual(r#"{"versao":1}"#), None);
        assert_eq!(sessao_atual("<html>404</html>"), None);
    }
}
