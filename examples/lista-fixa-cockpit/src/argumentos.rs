//! A linha de comando da janela nativa, lida numa função pura para os testes (#1185).
//!
//! `lista-fixa-cockpit [pasta] [--sessao <id>] [--demo [--layout N]] [--versao]`. O mod abre o app
//! com `open -a "Lista Fixa Cockpit" --args --sessao <id>`.

use std::path::PathBuf;

use crate::endereco;

/// O que a linha de comando pede.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Argumentos {
    /// `--versao`: responde a versão e sai (o instalador confere o binário novo assim).
    pub versao: bool,
    /// `--demo`: a sessão de exemplo.
    pub demo: bool,
    /// `--layout N`, de 1 a 8, com `--demo`.
    pub layout: Option<usize>,
    /// `--sessao <id>`: esta sessão, e não a viva mais recente. Só um id que pode virar nome de
    /// arquivo ([`endereco::id_valido`]); outro vale como ausente.
    pub sessao: Option<String>,
    /// A pasta dos retratos, quando não é a do mod.
    pub pasta: Option<PathBuf>,
}

/// As opções que levam um valor logo depois.
const COM_VALOR: [&str; 2] = ["--sessao", "--layout"];

/// Lê os argumentos, sem o nome do programa. O valor de `--sessao` e de `--layout` não vira
/// pasta, e um argumento com um traço só (o `-psn_…` que o macOS às vezes passa) é ignorado.
pub fn ler(args: &[String]) -> Argumentos {
    let valor = |opcao: &str| {
        args.iter().position(|a| a == opcao).and_then(|i| args.get(i + 1)).filter(|v| !v.starts_with('-'))
    };
    let pasta = args
        .iter()
        .enumerate()
        .filter(|(i, a)| {
            let depois_de_opcao = i
                .checked_sub(1)
                .and_then(|j| args.get(j))
                .is_some_and(|antes| COM_VALOR.contains(&antes.as_str()));
            !a.starts_with('-') && !depois_de_opcao
        })
        .map(|(_, a)| PathBuf::from(a))
        .next();
    Argumentos {
        versao: args.iter().any(|a| a == "--versao"),
        demo: args.iter().any(|a| a == "--demo"),
        layout: valor("--layout").and_then(|n| n.parse().ok()),
        sessao: valor("--sessao").filter(|id| endereco::id_valido(id)).cloned(),
        pasta,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn de(linha: &str) -> Argumentos {
        ler(&linha.split_whitespace().map(str::to_owned).collect::<Vec<_>>())
    }

    #[test]
    fn a_sessao_pedida_pelo_mod_e_lida_e_nao_vira_pasta() {
        let a = de("--sessao 0146dd3c-f3ce-44d4-8ca3-637473cc6551");
        assert_eq!(a.sessao.as_deref(), Some("0146dd3c-f3ce-44d4-8ca3-637473cc6551"));
        assert_eq!(a.pasta, None);
    }

    #[test]
    fn uma_sessao_invalida_ou_sem_valor_vale_como_ausente() {
        for linha in ["--sessao ../x", "--sessao a/b", "--sessao a.json", "--sessao", "--sessao --demo"] {
            assert_eq!(de(linha).sessao, None, "{linha}");
        }
        // O valor recusado também não vira pasta.
        assert_eq!(de("--sessao ../x").pasta, None);
    }

    #[test]
    fn a_pasta_o_demo_o_layout_e_a_versao() {
        let a = de("/tmp/retratos --demo --layout 5");
        assert_eq!(a.pasta, Some(PathBuf::from("/tmp/retratos")));
        assert!(a.demo);
        assert_eq!(a.layout, Some(5));
        assert!(de("--versao").versao);
        // O número do layout não vira pasta.
        assert_eq!(de("--demo --layout 3").pasta, None);
    }

    #[test]
    fn o_psn_que_o_macos_passa_e_ignorado() {
        let a = de("-psn_0_123456");
        assert_eq!(a, Argumentos::default());
    }
}
