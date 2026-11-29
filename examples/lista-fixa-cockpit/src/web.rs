//! No navegador: a página é servida por qualquer servidor estático e lê o retrato da pasta do mod,
//! pelo symlink `web/cockpit` (#1183). O endereço sai de [`crate::endereco`]. O pedido se repete
//! a cada segundo sem timer próprio: o cockpit já se redesenha a cada segundo (`wake_at`), e cada
//! redesenho pede o retrato quando o último pedido já voltou e faz um segundo que saiu.

use std::cell::RefCell;
use std::rc::Rc;

use ravenrs::prelude::UiWaker;
use wasm_bindgen::{JsCast, JsValue};
use wasm_bindgen_futures::JsFuture;

use crate::endereco::{self, Alvo};
use crate::foto::{self, Foto};

/// O intervalo entre dois pedidos, em ms.
const INTERVALO: f64 = 1000.0;

#[derive(Debug, Default)]
struct Estado {
    /// Quando saiu o último pedido (ms).
    ultimo: f64,
    /// Um pedido está no caminho.
    em_voo: bool,
    /// O que chegou e o redesenho ainda não pegou. `Some(None)`: não há sessão.
    chegou: Option<Option<Foto>>,
    /// O último que chegou, para só acordar a interface quando muda.
    visto: Option<Option<Foto>>,
}

/// Pede o retrato de tempos em tempos.
#[derive(Clone, Debug, Default)]
pub(crate) struct Sondagem(Rc<RefCell<Estado>>);

impl Sondagem {
    /// O que chegou desde a última vez.
    pub(crate) fn tomar(&self) -> Option<Option<Foto>> {
        self.0.borrow_mut().chegou.take()
    }

    /// Pede o retrato de `alvo` se for a hora; acorda a interface quando ele muda.
    pub(crate) fn pedir(&self, alvo: &Alvo, agora: f64, waker: UiWaker) {
        {
            let mut e = self.0.borrow_mut();
            if e.em_voo || agora - e.ultimo < INTERVALO {
                return;
            }
            e.em_voo = true;
            e.ultimo = agora;
        }
        let estado = self.0.clone();
        let alvo = alvo.clone();
        wasm_bindgen_futures::spawn_local(async move {
            let lido = ler(&alvo).await;
            let mut e = estado.borrow_mut();
            e.em_voo = false;
            match lido {
                Ok(novo) => {
                    if e.visto.as_ref() != Some(&novo) {
                        e.visto = Some(novo.clone());
                        e.chegou = Some(novo);
                        waker.wake();
                    }
                }
                // O servidor caiu: fica o último retrato, e o próximo redesenho tenta de novo.
                Err(erro) => web_sys::console::warn_1(&erro),
            }
        });
    }
}

/// O retrato do alvo. `Ok(None)`: não há sessão (404, `atual.json` sem sessão válida, retrato que
/// não é JSON do mod). `Err`: a rede falhou.
async fn ler(alvo: &Alvo) -> Result<Option<Foto>, JsValue> {
    let id = match alvo {
        Alvo::Sessao(id) => Some(id.clone()),
        Alvo::Atual => buscar(endereco::ATUAL).await?.as_deref().and_then(endereco::sessao_atual),
    };
    let Some(id) = id else { return Ok(None) };
    Ok(buscar(&endereco::retrato(&id)).await?.as_deref().and_then(foto::ler))
}

/// O texto de `caminho`, sem cache. `Ok(None)` quando o servidor responde que não há o arquivo.
async fn buscar(caminho: &str) -> Result<Option<String>, JsValue> {
    let init = web_sys::RequestInit::new();
    init.set_method("GET");
    init.set_cache(web_sys::RequestCache::NoStore);
    let pedido = web_sys::Request::new_with_str_and_init(caminho, &init)?;
    let janela = web_sys::window().ok_or_else(|| JsValue::from_str("sem janela"))?;
    let resposta: web_sys::Response = JsFuture::from(janela.fetch_with_request(&pedido)).await?.dyn_into()?;
    if !resposta.ok() {
        // 404 e afins: não há sessão. O servidor estático respondeu; não é falha de rede.
        return Ok(None);
    }
    Ok(Some(JsFuture::from(resposta.text()?).await?.as_string().unwrap_or_default()))
}
