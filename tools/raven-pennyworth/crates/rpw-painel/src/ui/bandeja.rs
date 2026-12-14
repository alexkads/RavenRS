//! The icon beside the clock, kept by the panel's own builds (#1163). With the window closed
//! behind the icon a build still runs when the live channel wakes the panel, so the menu, the icon
//! and the notices change with the server even with nothing on screen.

use std::rc::Rc;

use ravenrs::prelude::*;
use ravenrs_app_remote::LiveState;
use serde_json::{Value as Json, json};

use super::{Pagina, S, jobs};
use crate::bandeja::{self, Leitura, Pedido};

/// How long the live channel may try to come back before the icon says the server is down.
const FORA_DO_AR_DEPOIS: f64 = 5.0;
/// The page of the machines, of the plugin `fleet`.
const MACHINES: &str = "machines";

impl S {
    /// Reads the queue for the menu, when the panel keeps an icon.
    pub(super) fn load_queue_for_tray(self: &Rc<Self>) {
        if self.bandeja.borrow().is_some() {
            self.read("/api/ci/queue", |s, body| s.tray_queue.set(body));
            // With the plugin of the machines on, as their page in the menu says.
            if self.screens.get().as_array().into_iter().flatten().any(|sc| sc["name"] == MACHINES) {
                self.read("/api/ci/machines", |s, body| s.tray_machines.set(body));
            } else {
                self.tray_machines.set(Json::Null);
            }
        }
    }

    /// Acts on what was chosen on the menu or on a notice, marks the task on screen as seen,
    /// draws the menu again and tells what ended since the last reading.
    pub(super) fn keep_tray(self: &Rc<Self>, cx: &mut BuildCx<'_>) {
        let Some(link) = self.bandeja.borrow().clone() else { return };
        link.acordar_com(cx.ui_waker());
        if !self.tray_started.get() {
            self.tray_started.set(true);
            self.load_overview();
            self.load_queue_for_tray();
        }
        for id in link.tomar() {
            self.choose_on_tray(&id);
        }
        if let Pagina::Build(job, number) = self.page.get() {
            self.tray_seen.borrow_mut().insert(bandeja::chave(&job, number));
        }

        // The server is down when the channel that was open keeps trying to come back.
        let now = cx.now();
        let down = match self.live_state() {
            Some(LiveState::Connecting) => {
                let since = *self.tray_down_since.borrow_mut().get_or_insert(now);
                if now - since < FORA_DO_AR_DEPOIS {
                    cx.wake_at(since + FORA_DO_AR_DEPOIS);
                    false
                } else {
                    true
                }
            }
            _ => {
                self.tray_down_since.replace(None);
                false
            }
        };
        let address = self.client.url_of("");
        let address = address.trim_start_matches("http://").trim_start_matches("https://").to_owned();
        let here = ["127.0.0.1", "localhost", "[::1]"].iter().any(|host| address.starts_with(host));
        let machines = self.tray_machines.get();
        let overview = self.overview.get();
        let queue = self.tray_queue.get();
        let seen = self.tray_seen.borrow().clone();
        let roles = self.roles.get();
        let newer = self.version_to_get();
        let reads_only = !roles.iter().any(|r| r == super::ADMIN || r == super::RUN);
        let quadro = bandeja::quadro(&Leitura {
            visao: &overview,
            fila: &queue,
            maquinas: &machines,
            pausa_esta: here && self.admin(),
            atualizar: newer.as_deref(),
            vistos: &seen,
            so_le: reads_only,
            avisar: self.tray_notices.get(),
            fora_do_ar: down.then_some(address.as_str()),
        });
        link.mostrar(quadro);

        // What ended since the last reading.
        let before = self.tray_before.replace(overview.clone());
        if self.tray_notices.get() && overview["jobs"].is_array() {
            for aviso in bandeja::avisos(&before, &overview, &self.me.get(), reads_only) {
                link.avisar(&aviso);
            }
        }
    }

    fn choose_on_tray(self: &Rc<Self>, id: &str) {
        match bandeja::pedido(id) {
            Some(Pedido::Build(job, number)) => {
                self.tray_seen.borrow_mut().insert(bandeja::chave(&job, number));
                self.go(Pagina::Build(job, number));
            }
            Some(Pedido::Fila) => self.go(Pagina::Fila),
            Some(Pedido::Maquinas) => self.go(Pagina::Plugin(MACHINES.to_owned())),
            Some(Pedido::Pausar(machine)) => {
                let route = format!("/api/ci/agents/{}/pause", super::escaped(&machine));
                self.send(&route, &json!({ "minutes": 30 }), |s, status, body| {
                    s.message.set(match (status, body["words"].as_str()) {
                        (200, Some(words)) => format!("Esta máquina: {words}."),
                        _ => super::said(&body),
                    });
                    s.load_queue_for_tray();
                });
            }
            Some(Pedido::Disparar(job) | Pedido::DispararNoPainel(job)) => jobs::ask_build(self, &job),
            Some(Pedido::Repetir(job, number)) => {
                let message = format!("{job} #{number} na fila de novo.");
                self.send(
                    "/api/ci/rebuild",
                    &json!({ "job": job, "number": number }),
                    move |s, status, body| {
                        if (200..300).contains(&status) {
                            s.message.set(message);
                            s.load_overview();
                        } else {
                            s.message
                                .set(body["message"].as_str().unwrap_or("o servidor recusou").to_owned());
                        }
                    },
                );
            }
            Some(Pedido::Atualizar) => self.open_news(),
            Some(Pedido::Avisar) => self.tray_notices.set(!self.tray_notices.get()),
            None => {}
        }
    }
}

/// The queue's reading when there is none yet.
pub(super) fn empty_queue() -> Json {
    json!([])
}
