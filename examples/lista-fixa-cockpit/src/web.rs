//! No navegador: o retrato vem por HTTP do `lista-fixa-cockpit --serve`, pedido de novo a cada
//! segundo. Não há timer próprio: o cockpit já se redesenha a cada segundo (`wake_at`), e cada
//! redesenho pede o retrato quando o último pedido já voltou e faz um segundo que saiu.

use std::cell::RefCell;
use std::rc::Rc;

use ravenrs::prelude::UiWaker;
use wasm_bindgen::{JsCast, JsValue};
use wasm_bindgen_futures::JsFuture;

use crate::foto::{self, Foto};

/// O intervalo entre dois pedidos, em ms.
const INTERVALO: f64 = 1000.0;

#[derive(Debug, Default)]
struct Estado {
    /// Quando saiu o último pedido (ms).
    ultimo: f64,
    /// Um pedido está no caminho.
    em_voo: bool,
    /// O que chegou e o redesenho ainda não pegou. `Some(None)`: o servidor não tem retrato.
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

    /// Pede o retrato a `endereco` se for a hora; acorda a interface quando ele muda.
    pub(crate) fn pedir(&self, endereco: &str, agora: f64, waker: UiWaker) {
        {
            let mut e = self.0.borrow_mut();
            if e.em_voo || agora - e.ultimo < INTERVALO {
                return;
            }
            e.em_voo = true;
            e.ultimo = agora;
        }
        let estado = self.0.clone();
        let endereco = endereco.to_owned();
        wasm_bindgen_futures::spawn_local(async move {
            let lido = buscar(&endereco).await;
            let mut e = estado.borrow_mut();
            e.em_voo = false;
            match lido {
                Ok(texto) => {
                    let novo = foto::ler(&texto);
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

async fn buscar(endereco: &str) -> Result<String, JsValue> {
    let init = web_sys::RequestInit::new();
    init.set_method("GET");
    init.set_cache(web_sys::RequestCache::NoStore);
    let pedido = web_sys::Request::new_with_str_and_init(endereco, &init)?;
    let janela = web_sys::window().ok_or_else(|| JsValue::from_str("sem janela"))?;
    let resposta: web_sys::Response = JsFuture::from(janela.fetch_with_request(&pedido)).await?.dyn_into()?;
    if !resposta.ok() {
        return Err(JsValue::from_str(&format!("{endereco}: {}", resposta.status())));
    }
    Ok(JsFuture::from(resposta.text()?).await?.as_string().unwrap_or_default())
}
