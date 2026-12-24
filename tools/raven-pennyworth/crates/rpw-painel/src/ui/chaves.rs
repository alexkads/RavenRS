//! The keys of programs of a user (#1382): what each is called, when it was made, last used and ends, with
//! "Revogar", which counts from the next request on. The value of a key is not here: it showed once, to whoever
//! made it.

use std::rc::Rc;

use ravenrs::prelude::*;
use serde_json::Value as Json;

use super::aparelhos::when;
use super::{Pagina, S, escaped, said};

/// What the dialog keeps.
#[derive(Default)]
pub(super) struct Estado {
    open: State<bool>,
    /// Whose keys these are.
    of: State<String>,
    items: State<Json>,
    error: State<String>,
}

/// The day of `2027-01-21T21:35:00`, as `21/01/2027`: a key may last for years.
fn day(date: &Json) -> Option<String> {
    let mut parts = date.as_str()?.split('T').next()?.split('-');
    let (year, month, day) = (parts.next()?, parts.next()?, parts.next()?);
    Some(format!("{day}/{month}/{year}"))
}

/// What the list says of a key, under its name.
fn about(key: &Json) -> String {
    let made = day(&key["created"]).map(|at| format!("criada em {at}"));
    let used = match when(&key["used"]) {
        Some(at) => Some(format!("último uso {at}")),
        // One from before the server kept it: it may have been used.
        None => made.is_some().then(|| "nunca usada".to_owned()),
    };
    let ends = match day(&key["expires"]) {
        Some(at) if key["works"] == false => format!("venceu em {at}"),
        Some(at) => format!("vence em {at}"),
        None => "sem prazo".to_owned(),
    };
    let short = key["short"].as_str().unwrap_or_default().to_owned();
    [Some(short), made, used, Some(ends)].into_iter().flatten().collect::<Vec<_>>().join(" · ")
}

impl S {
    /// Opens the keys of the user `name`.
    pub(super) fn open_keys(self: &Rc<Self>, name: &str) {
        self.chaves.items.set(Json::Null);
        self.chaves.of.set(name.to_owned());
        self.chaves.open.set(true);
        self.load_keys();
    }

    fn load_keys(self: &Rc<Self>) {
        self.chaves.error.set(String::new());
        let of = self.chaves.of.get();
        self.ask("GET", &format!("/api/ci/users/keys?name={}", escaped(&of)), move |s, status, body| {
            // Somebody may have opened another user's meanwhile.
            if s.chaves.of.get() != of {
                return;
            }
            if status == 200 {
                s.chaves.items.set(body);
            } else {
                s.chaves.error.set(said(&body));
            }
        });
    }

    fn revoke_key(self: &Rc<Self>, of: &str, id: &str, name: &str) {
        let path = format!("/api/ci/users/keys?name={}&key={}", escaped(of), escaped(id));
        let told = format!("Chave {name} de {of} revogada.");
        self.ask("DELETE", &path, move |s, status, body| {
            if status == 200 {
                s.message.set(told);
                // The audit of the page behind has the line of it.
                s.go(Pagina::Usuarios);
                s.load_keys();
            } else {
                s.chaves.error.set(said(&body));
            }
        });
    }
}

fn row(s: &Rc<S>, of: &str, key: &Json) -> ListItem {
    let text = |name: &str| key[name].as_str().unwrap_or_default().to_owned();
    let (id, name, of, s) = (text("id"), text("name"), of.to_owned(), s.clone());
    ListItem::new(name.clone()).icon(IconName::Key).subtitle(about(key)).action(
        Button::new("Revogar")
            .accessible_name(format!("Revogar {name}"))
            .style(ButtonStyle::Secondary)
            .size(ButtonSize::Small)
            .on_click(move || {
                let (asked, id, name, of) = (s.clone(), id.clone(), name.clone(), of.clone());
                s.confirm.ask(
                    format!("Revogar a chave {name}?"),
                    format!("O programa que a usa deixa de entrar na hora, e ela não volta. As outras chaves de {of} seguem valendo."),
                    "Revogar chave",
                    move || asked.revoke_key(&of, &id, &name),
                );
            }),
    )
}

/// The dialog, while it is open.
pub(super) fn dialog(s: &Rc<S>) -> AnyView {
    let state = &s.chaves;
    if !state.open.get() {
        return super::nada();
    }
    let of = state.of.get();
    let error = state.error.get();
    let items = state.items.get();
    let list: AnyView = match items.as_array() {
        // Not answered yet, or refused, which the alert says.
        None => super::nada(),
        Some(keys) if keys.is_empty() => Box::new(
            EmptyState::new("Nenhuma chave")
                .icon(IconName::Key)
                .description(format!("Na máquina do servidor: rpw usuario chave {of}")),
        ),
        Some(keys) => {
            let rows: Vec<ListItem> = keys.iter().map(|key| row(s, &of, key)).collect();
            Box::new(VStack::new(rows).spacing(4.0).align(Align::Stretch))
        }
    };
    let wrong: Option<Alert> = (!error.is_empty()).then(|| Alert::message(error).tone(Tone::Danger));
    let close = {
        let open = state.open.clone();
        move || open.set(false)
    };
    Box::new(
        Dialog::new(state.open.binding(), format!("Chaves de {of}"))
            .description("Os programas que entram como este usuário. O valor de uma chave só aparece quando ela é criada.")
            .width(680.0)
            .content(VStack::new((list, wrong)).spacing(16.0).align(Align::Stretch))
            .action(Button::new("Fechar").style(ButtonStyle::Secondary).on_click(close).test_id("chaves:fechar")),
    )
}

#[cfg(test)]
mod tests {
    use super::about;
    use serde_json::json;

    #[test]
    fn a_key_says_what_helps_to_choose_which_to_revoke() {
        let used = json!({
            "short": "a1b2c3d4", "created": "2026-12-22T21:35:00", "used": "2026-12-23T08:12:00",
            "expires": "2027-01-21T21:35:00", "works": true
        });
        let said = "a1b2c3d4 · criada em 22/12/2026 · último uso 23/12 às 08:12 · vence em 21/01/2027";
        assert_eq!(about(&used), said);
        let over = json!({ "short": "a1b2c3d4", "created": "2026-12-22T21:35:00", "used": null,
            "expires": "2026-12-23T21:35:00", "works": false });
        assert_eq!(about(&over), "a1b2c3d4 · criada em 22/12/2026 · nunca usada · venceu em 23/12/2026");
        let old =
            json!({ "short": "a1b2c3d4", "created": null, "used": null, "expires": null, "works": true });
        assert_eq!(about(&old), "a1b2c3d4 · sem prazo", "from before the server kept it");
    }
}
