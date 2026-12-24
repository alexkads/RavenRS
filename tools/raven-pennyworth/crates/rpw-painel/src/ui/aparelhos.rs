//! Where people are signed in with no password (#1175): "Meus aparelhos", for whoever signed in, and for
//! administrators also those of everyone. Each one has "Desconectar", which counts in seconds; the one in use has
//! none, as leaving it is "Sair".

use std::rc::Rc;

use ravenrs::prelude::*;
use serde_json::Value as Json;

use super::{S, escaped, said};

/// What the dialog keeps.
#[derive(Default)]
pub(super) struct Estado {
    open: State<bool>,
    everyone: State<usize>,
    items: State<Json>,
    error: State<String>,
}

/// `2026-12-03T08:12:00`, in the time of the server, as `03/12 às 08:12`.
pub(super) fn when(date: &Json) -> Option<String> {
    let (day, time) = date.as_str()?.split_once(['T', ' '])?;
    let mut parts = day.split('-').skip(1);
    let (month, day) = (parts.next()?, parts.next()?);
    Some(format!("{day}/{month} às {}", time.get(..5)?))
}

/// The icon of a device, by the name it gave.
fn icon(name: &str) -> IconName {
    let name = name.to_lowercase();
    if ["iphone", "android", "ipad"].iter().any(|phone| name.contains(phone)) {
        IconName::Smartphone
    } else if name.contains("painel em") {
        IconName::Monitor
    } else {
        IconName::Globe
    }
}

/// How a browser is called in the list, from what it says of itself.
#[cfg_attr(not(target_arch = "wasm32"), allow(dead_code, reason = "only a browser says it"))]
pub(crate) fn browser_name(agent: &str) -> String {
    let find = |known: &[(&str, &'static str)]| {
        known.iter().find(|(mark, _)| agent.contains(mark)).map(|(_, name)| *name)
    };
    // The order counts: Edge and Opera also say they are Chrome, and Chrome that it is Safari.
    let browser = find(&[
        ("Edg/", "Edge"),
        ("OPR/", "Opera"),
        ("Firefox/", "Firefox"),
        ("Chrome/", "Chrome"),
        ("Safari/", "Safari"),
    ]);
    let system = find(&[
        ("iPhone", "iPhone"),
        ("iPad", "iPad"),
        ("Android", "Android"),
        ("Windows", "Windows"),
        ("Mac OS X", "macOS"),
        ("Linux", "Linux"),
    ]);
    match (browser, system) {
        (Some(browser), Some(system)) => format!("{browser} no {system}"),
        (Some(browser), None) => browser.to_owned(),
        _ => "Navegador".to_owned(),
    }
}

impl S {
    /// Opens "Meus aparelhos".
    pub(super) fn open_devices(self: &Rc<Self>) {
        self.aparelhos.everyone.set(0);
        self.aparelhos.open.set(true);
        self.load_devices();
    }

    fn load_devices(self: &Rc<Self>) {
        self.aparelhos.error.set(String::new());
        let everyone = self.aparelhos.everyone.get() == 1;
        let path = if everyone { "/api/auth/sessions?all=true" } else { "/api/auth/sessions" };
        self.read(path, |s, body| s.aparelhos.items.set(body["items"].clone()));
    }

    fn end_device(self: &Rc<Self>, id: &str) {
        self.ask("DELETE", &format!("/api/auth/sessions/{}", escaped(id)), |s, status, body| {
            // One that is not there any more is what was asked.
            if matches!(status, 200 | 404) {
                s.load_devices();
            } else {
                s.aparelhos.error.set(said(&body));
            }
        });
    }
}

/// One device, with "Desconectar" unless it is this one.
fn row(s: &Rc<S>, device: &Json, with_owner: bool) -> ListItem {
    let text = |name: &str| device[name].as_str().unwrap_or_default().to_owned();
    let (id, name) = (text("id"), text("name"));
    let name = if name.is_empty() { "Aparelho sem nome".to_owned() } else { name };
    let current = device["current"] == true;
    let mut about: Vec<String> = Vec::new();
    if with_owner {
        about.push(text("user"));
    }
    about.extend(when(&device["created"]).map(|at| format!("desde {at}")));
    if current {
        about.push("usando agora".to_owned());
    } else {
        about.extend(when(&device["used"]).map(|at| format!("último uso {at}")));
    }
    let address = text("address");
    if !address.is_empty() {
        about.push(address);
    }
    let item = ListItem::new(name.clone()).icon(icon(&name)).subtitle(about.join(" · "));
    if current {
        return item.trailing("este aparelho");
    }
    let s = s.clone();
    let who = if with_owner { format!("{name} de {}", text("user")) } else { name };
    item.action(
        Button::new("Desconectar")
            .accessible_name(format!("Desconectar {who}"))
            .style(ButtonStyle::Secondary)
            .size(ButtonSize::Small)
            .on_click(move || s.end_device(&id)),
    )
}

/// The dialog, while it is open.
pub(super) fn dialog(s: &Rc<S>) -> AnyView {
    let state = &s.aparelhos;
    if !state.open.get() {
        return super::nada();
    }
    let everyone = state.everyone.get() == 1;
    let items = state.items.get();
    let rows: Vec<ListItem> =
        items.as_array().into_iter().flatten().map(|device| row(s, device, everyone)).collect();
    let others: Vec<String> = items
        .as_array()
        .into_iter()
        .flatten()
        .filter(|device| device["current"] != true)
        .filter_map(|device| device["id"].as_str().map(str::to_owned))
        .collect();
    let list: AnyView = if rows.is_empty() {
        Box::new(
            EmptyState::new("Nenhum aparelho conectado")
                .icon(IconName::Monitor)
                .description("Marque “Manter conectado” ao entrar, e ele aparece aqui."),
        )
    } else {
        Box::new(VStack::new(rows).spacing(4.0).align(Align::Stretch))
    };
    let whose: Option<AnyView> = s.admin().then(|| {
        let reading = s.clone();
        let write = state.everyone.clone();
        let read = state.everyone.clone();
        let choice = Binding::new(
            move || read.get(),
            move |at| {
                write.set(at);
                reading.load_devices();
            },
        );
        Box::new(SegmentedControl::new(choice, ["Meus", "De todos"]).label("De quem")) as AnyView
    });
    let error = state.error.get();
    let wrong: Option<Alert> = (!error.is_empty()).then(|| Alert::message(error).tone(Tone::Danger));
    let close = {
        let open = state.open.clone();
        move || open.set(false)
    };
    let mut dialog = Dialog::new(state.open.binding(), "Aparelhos conectados")
        .description("Onde se entra sem digitar a senha. Desconectar vale em segundos; trocar a senha desconecta todos os outros.")
        .width(600.0)
        .content(VStack::new((whose, list, wrong)).spacing(16.0).align(Align::Stretch))
        .action(Button::new("Fechar").style(ButtonStyle::Secondary).on_click(close));
    if !everyone && !others.is_empty() {
        let s = s.clone();
        dialog = dialog.action(
            Button::new("Sair de todos os outros")
                .icon(IconName::LogOut)
                .style(ButtonStyle::Secondary)
                .on_click(move || others.iter().for_each(|id| s.end_device(id))),
        );
    }
    Box::new(dialog)
}

#[cfg(test)]
mod tests {
    use super::{browser_name, when};
    use serde_json::json;

    #[test]
    fn a_browser_is_called_by_its_name_and_system() {
        let edge = "Mozilla/5.0 (Windows NT 10.0) AppleWebKit/537.36 Chrome/130.0 Safari/537.36 Edg/130.0";
        assert_eq!(browser_name(edge), "Edge no Windows");
        let phone = "Mozilla/5.0 (iPhone; CPU iPhone OS 19_0 like Mac OS X) Version/19.0 Mobile Safari/604.1";
        assert_eq!(browser_name(phone), "Safari no iPhone");
        assert_eq!(browser_name("curl/8"), "Navegador");
    }

    #[test]
    fn a_date_is_said_short() {
        assert_eq!(when(&json!("2026-12-03T08:12:00")).as_deref(), Some("03/12 às 08:12"));
        assert_eq!(when(&json!(null)), None);
    }
}
