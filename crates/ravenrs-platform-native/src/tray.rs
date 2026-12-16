//! The icon beside the clock that keeps an app running with its window closed.
//!
//! Each system has its own way of showing it. macOS and Windows use `tray-icon`, on
//! the thread of the event loop. Linux uses `ksni`, a StatusNotifierItem in pure Rust,
//! so that building an app asks for no GTK; there the icon only appears if something
//! hosts it, which plain GNOME does not. That is why [`show`] can fail, and why
//! whoever calls it then closes the app: an app hidden behind an icon nobody draws
//! could never be closed again.

use std::io::{Read, Write};
use std::net::{Ipv4Addr, SocketAddr, TcpListener, TcpStream};
use std::sync::Arc;
use std::time::Duration;

use std::rc::Rc;

use ravenrs_core::{ImageData, TrayEntry, TrayIcon, TrayMenu};

/// Keeps the app running beside the clock when its window is closed. Give it to
/// [`AppIdentity::close_to_tray`](crate::AppIdentity::close_to_tray).
///
/// The menu starts with an item that opens the window again, in the state it was left, and
/// ends with one that really closes the app. Between them go the app's own entries, a
/// [`TrayMenu`]: its state at the top, things to do, choices with a check mark, submenus and
/// separators, and an update that is ready ([#643](https://github.com/alexkads/RavenRS/issues/643)).
/// The app sets the menu whenever its state changes, from any thread, and the icon shows the
/// new one at once. A choice reaches [`Self::on_select`] on the thread of the interface; an id
/// that starts with [`OPENS_WINDOW`](ravenrs_core::OPENS_WINDOW) opens the window first.
///
/// Where the system shows no such icon, such as plain GNOME, closing the window closes the app
/// as usual: an app hidden behind an icon that nobody draws could never be closed.
///
/// With it, the app also runs as a single copy: launching it again opens the window of
/// the copy already running, which keeps two copies from working on the same data.
///
/// Needs the `tray` feature. Without it, the type still exists, so the app compiles the
/// same, and closing the window closes the app.
///
/// ```
/// use ravenrs_core::{TrayEntry, TrayMenu};
/// use ravenrs_platform_native::SystemTray;
///
/// let menu = TrayMenu::new(vec![
///     TrayEntry::status("Tudo em dia", None),
///     TrayEntry::item("open:new", "Nova nota").shortcut("CmdOrCtrl+N"),
/// ]);
/// let tray = SystemTray::new("Notes")
///     .open("Open Notes")
///     .quit("Quit")
///     .menu(menu.clone())
///     .on_select(|id| println!("chose {id}"));
/// ```
#[derive(Clone)]
#[cfg_attr(not(feature = "tray"), allow(dead_code, reason = "no icon to show them on"))]
pub struct SystemTray {
    name: String,
    open: String,
    quit: String,
    menu: TrayMenu,
    on_select: Option<OnSelect>,
    always: bool,
}

/// What hears a choice of the menu.
type OnSelect = Rc<dyn Fn(&str)>;

impl std::fmt::Debug for SystemTray {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SystemTray")
            .field("name", &self.name)
            .field("open", &self.open)
            .field("quit", &self.quit)
            .field("menu", &self.menu)
            .field("always", &self.always)
            .finish_non_exhaustive()
    }
}

impl SystemTray {
    /// An icon for the app called `name`, which is also its tooltip.
    pub fn new(name: impl Into<String>) -> Self {
        let name = name.into();
        Self {
            open: format!("Open {name}"),
            quit: "Quit".to_owned(),
            name,
            menu: TrayMenu::default(),
            on_select: None,
            always: false,
        }
    }

    /// Keeps the icon beside the clock while the window is open too, for an app whose icon says
    /// how things are, such as a queue of tasks. Without it the icon shows only while the window
    /// is closed behind it, as before.
    pub fn always_visible(mut self) -> Self {
        self.always = true;
        self
    }

    /// Whether the icon stays while the window is open.
    pub fn is_always_visible(&self) -> bool {
        self.always
    }

    /// Sets the words of the item that opens the window again.
    pub fn open(mut self, label: impl Into<String>) -> Self {
        self.open = label.into();
        self
    }

    /// Sets the words of the item that closes the app.
    pub fn quit(mut self, label: impl Into<String>) -> Self {
        self.quit = label.into();
        self
    }

    /// The app's own entries, between opening the window and quitting. Keep a clone and
    /// [`TrayMenu::set`] it when the app's state changes; the icon redraws its menu.
    pub fn menu(mut self, menu: TrayMenu) -> Self {
        self.menu = menu;
        self
    }

    /// What runs when an entry of [`Self::menu`] is chosen, with its id, on the thread of the
    /// interface. A disabled entry is never chosen.
    pub fn on_select(mut self, handler: impl Fn(&str) + 'static) -> Self {
        self.on_select = Some(Rc::new(handler));
        self
    }

    /// The app's entries, shared with whoever sets them.
    pub fn entries(&self) -> &TrayMenu {
        &self.menu
    }

    /// Runs [`Self::on_select`] with `id`.
    pub(crate) fn select(&self, id: &str) {
        if let Some(handler) = &self.on_select {
            handler(id);
        }
    }

    /// The whole menu as the icon shows it, from the top.
    #[cfg_attr(not(feature = "tray"), allow(dead_code, reason = "no icon to draw it on"))]
    pub(crate) fn rows(&self) -> Vec<Row> {
        rows(&self.open, &self.menu.entries(), &self.quit)
    }

    /// How the icon looks now: the app's picture, or the one the app set, on a bar that is
    /// `dark` or not, and its words.
    #[cfg_attr(not(feature = "tray"), allow(dead_code, reason = "no icon to draw"))]
    pub(crate) fn look(&self, app_icon: &ImageData, dark: bool) -> Look {
        look(&self.name, app_icon, self.menu.icon().as_ref(), self.menu.title(), dark)
    }
}

/// What the icon shows besides its menu.
#[derive(Clone, PartialEq)]
#[cfg_attr(not(feature = "tray"), allow(dead_code, reason = "no icon to draw"))]
pub(crate) struct Look {
    pub(crate) image: ImageData,
    pub(crate) template: bool,
    /// The words beside the icon, where the system draws them (macOS).
    pub(crate) title: Option<String>,
    /// The tooltip: the app's name, and the words where the system has no room beside the icon.
    pub(crate) tooltip: String,
}

impl std::fmt::Debug for Look {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Look")
            .field("size", &(self.image.width(), self.image.height()))
            .field("template", &self.template)
            .field("title", &self.title)
            .field("tooltip", &self.tooltip)
            .finish()
    }
}

#[cfg_attr(not(feature = "tray"), allow(dead_code, reason = "no icon to draw"))]
pub(crate) fn look(
    name: &str,
    app_icon: &ImageData,
    icon: Option<&TrayIcon>,
    title: Option<String>,
    dark: bool,
) -> Look {
    let (image, template) = match icon {
        Some(icon) => (icon.image(dark).clone(), icon.is_template()),
        None => (app_icon.clone(), false),
    };
    let tooltip = match &title {
        Some(words) => format!("{name} · {words}"),
        None => name.to_owned(),
    };
    Look { image, template, title, tooltip }
}

/// What the person asked for, from the icon or from opening the app a second time.
#[derive(Clone, Debug, PartialEq, Eq)]
#[cfg_attr(not(feature = "tray"), allow(dead_code, reason = "only the icon offers to quit"))]
pub(crate) enum TrayAction {
    Open,
    Quit,
    /// An entry of the app's menu, by its id.
    Select(String),
}

/// One line of the menu as the system draws it.
#[derive(Clone, Debug, PartialEq, Eq)]
#[cfg_attr(not(feature = "tray"), allow(dead_code, reason = "no icon to draw them on"))]
pub(crate) enum Row {
    Item { id: String, label: String, enabled: bool, shortcut: Option<String> },
    Check { id: String, label: String, checked: bool },
    Sub { label: String, rows: Vec<Row> },
    Separator,
}

/// The id of the item that opens the window, and of the one that quits.
pub(crate) const OPEN: &str = "ravenrs:open";
pub(crate) const QUIT: &str = "ravenrs:quit";
/// The id of lines that cannot be chosen.
const QUIET: &str = "ravenrs:quiet";

fn quiet(label: &str) -> Row {
    Row::Item { id: QUIET.to_owned(), label: label.to_owned(), enabled: false, shortcut: None }
}

/// The menu as the system draws it: the app's state first, then "open", the app's entries and
/// "quit", with separators between the groups; a status or a detail is a line that cannot be
/// chosen.
pub(crate) fn rows(open: &str, entries: &[TrayEntry], quit: &str) -> Vec<Row> {
    let open = Row::Item { id: OPEN.to_owned(), label: open.to_owned(), enabled: true, shortcut: None };
    let quit = Row::Item { id: QUIT.to_owned(), label: quit.to_owned(), enabled: true, shortcut: None };
    // The state reads first, as on the menus of the system's own apps.
    let leading = entries.iter().take_while(|e| matches!(e, TrayEntry::Status { .. })).count();
    let mut out = level(&entries[..leading]);
    if !out.is_empty() {
        out.push(Row::Separator);
    }
    out.push(open);
    let rest = level(&entries[leading..]);
    if !rest.is_empty() {
        out.push(Row::Separator);
        out.extend(rest);
    }
    out.push(Row::Separator);
    out.push(quit);
    out
}

fn level(entries: &[TrayEntry]) -> Vec<Row> {
    let mut out = Vec::new();
    for entry in entries {
        match entry {
            TrayEntry::Status { title, detail } => {
                out.push(quiet(title));
                if let Some(detail) = detail {
                    out.push(quiet(detail));
                }
            }
            TrayEntry::Item { id, label, detail, enabled, shortcut } => {
                out.push(Row::Item {
                    id: id.clone(),
                    label: label.clone(),
                    enabled: *enabled,
                    shortcut: shortcut.clone(),
                });
                if let Some(detail) = detail {
                    out.push(quiet(detail));
                }
            }
            TrayEntry::Check { id, label, checked } => {
                out.push(Row::Check { id: id.clone(), label: label.clone(), checked: *checked });
            }
            TrayEntry::Submenu { label, entries } => {
                out.push(Row::Sub { label: label.clone(), rows: level(entries) });
            }
            TrayEntry::Separator => {
                // Never two in a row, nor one at the start of a group.
                if !matches!(out.last(), None | Some(Row::Separator)) {
                    out.push(Row::Separator);
                }
            }
        }
    }
    if matches!(out.last(), Some(Row::Separator)) {
        out.pop();
    }
    out
}

/// Whether two menus have the same items, with the same ids, in the same places: then the
/// system's menu can take the new words, states and checks in place, and a menu open on screen
/// stays open. Otherwise it is made again.
#[cfg_attr(not(feature = "tray"), allow(dead_code, reason = "no icon to draw it on"))]
pub(crate) fn same_shape(a: &[Row], b: &[Row]) -> bool {
    a.len() == b.len()
        && a.iter().zip(b).all(|pair| match pair {
            (Row::Item { id: x, .. }, Row::Item { id: y, .. })
            | (Row::Check { id: x, .. }, Row::Check { id: y, .. }) => x == y,
            (Row::Sub { rows: x, .. }, Row::Sub { rows: y, .. }) => same_shape(x, y),
            (Row::Separator, Row::Separator) => true,
            _ => false,
        })
}

/// What a chosen id means.
#[cfg_attr(not(feature = "tray"), allow(dead_code, reason = "nothing is chosen"))]
pub(crate) fn action_of(id: &str) -> Option<TrayAction> {
    match id {
        OPEN => Some(TrayAction::Open),
        QUIT => Some(TrayAction::Quit),
        QUIET => None,
        other => Some(TrayAction::Select(other.to_owned())),
    }
}

/// Runs on whatever thread the system answers on.
pub(crate) type Notify = Arc<dyn Fn(TrayAction) + Send + Sync>;

/// Puts the icon on screen, until the result is dropped. `Err` says why there is none.
pub(crate) fn show(
    tray: &SystemTray,
    id: &str,
    icon: &ImageData,
    dark: bool,
    notify: Notify,
) -> Result<Shown, String> {
    let look = tray.look(icon, dark);
    system::show(tray, id, &look, notify).map(|shown| Shown { icon: shown, app_icon: icon.clone(), look })
}

/// An icon on screen.
pub(crate) struct Shown {
    icon: system::Icon,
    app_icon: ImageData,
    look: Look,
}

impl Shown {
    /// Draws the menu again, after the app changed its entries, its icon or its words, and the
    /// icon when it changed or the bar turned dark or light.
    pub(crate) fn refresh(&mut self, tray: &SystemTray, dark: bool) {
        let look = tray.look(&self.app_icon, dark);
        let looks = if look == self.look { None } else { Some(&look) };
        if let Err(e) = system::refresh(&self.icon, tray, looks) {
            tracing::warn!(error = %e, "could not redraw the icon beside the clock");
        }
        self.look = look;
    }
}

#[cfg(all(feature = "tray", any(target_os = "macos", target_os = "windows")))]
mod system {
    use std::str::FromStr as _;

    use tray_icon::menu::accelerator::Accelerator;
    use tray_icon::menu::{
        CheckMenuItem, IsMenuItem, Menu, MenuEvent, MenuItem, PredefinedMenuItem, Submenu,
    };
    use tray_icon::{TrayIcon, TrayIconBuilder};

    use super::{Look, Notify, Row, SystemTray, action_of};

    /// The icon, with the menu as it was made and what each line of it is, to change in place.
    pub(super) struct Icon {
        icon: TrayIcon,
        made: std::cell::RefCell<(Vec<Row>, Vec<Handle>)>,
    }

    /// A line of the system's menu, kept to change its words, state or check in place.
    enum Handle {
        Item(MenuItem),
        Check(CheckMenuItem),
        Sub(Submenu, Vec<Handle>),
        Separator(PredefinedMenuItem),
    }

    /// Puts the new words, states and checks on the lines already made.
    fn change_in_place(handles: &[Handle], rows: &[Row]) {
        for (handle, row) in handles.iter().zip(rows) {
            match (handle, row) {
                (Handle::Item(item), Row::Item { label, enabled, .. }) => {
                    item.set_text(label);
                    item.set_enabled(*enabled);
                }
                (Handle::Check(item), Row::Check { label, checked, .. }) => {
                    item.set_text(label);
                    item.set_checked(*checked);
                }
                (Handle::Sub(sub, inner), Row::Sub { label, rows }) => {
                    sub.set_text(label);
                    change_in_place(inner, rows);
                }
                _ => {}
            }
        }
    }

    fn picture(look: &Look) -> Result<tray_icon::Icon, String> {
        tray_icon::Icon::from_rgba(look.image.rgba8().into_owned(), look.image.width(), look.image.height())
            .map_err(|e| e.to_string())
    }

    pub(super) fn show(tray: &SystemTray, _id: &str, look: &Look, notify: Notify) -> Result<Icon, String> {
        // Only the first one stays, and they all say the same.
        MenuEvent::set_event_handler(Some(move |event: MenuEvent| {
            if let Some(action) = action_of(event.id.as_ref()) {
                notify(action);
            }
        }));
        let rows = tray.rows();
        let (menu, handles) = menu(&rows)?;
        let mut builder = TrayIconBuilder::new()
            .with_icon(picture(look)?)
            .with_icon_as_template(look.template)
            .with_tooltip(&look.tooltip)
            .with_menu(Box::new(menu))
            .with_menu_on_left_click(true);
        if let Some(title) = &look.title {
            builder = builder.with_title(title);
        }
        let icon = builder.build().map_err(|e| e.to_string())?;
        Ok(Icon { icon, made: std::cell::RefCell::new((rows, handles)) })
    }

    pub(super) fn refresh(icon: &Icon, tray: &SystemTray, look: Option<&Look>) -> Result<(), String> {
        let rows = tray.rows();
        let mut made = icon.made.borrow_mut();
        if made.0 != rows {
            // The same lines change in place, so a menu open on screen stays open; new lines
            // make it again.
            if super::same_shape(&made.0, &rows) {
                change_in_place(&made.1, &rows);
            } else {
                let (menu, handles) = menu(&rows)?;
                icon.icon.set_menu(Some(Box::new(menu)));
                made.1 = handles;
            }
            made.0 = rows;
        }
        if let Some(look) = look {
            icon.icon
                .set_icon_with_as_template(Some(picture(look)?), look.template)
                .map_err(|e| e.to_string())?;
            icon.icon.set_title(look.title.as_deref());
            icon.icon.set_tooltip(Some(&look.tooltip)).map_err(|e| e.to_string())?;
        }
        Ok(())
    }

    fn menu(rows: &[Row]) -> Result<(Menu, Vec<Handle>), String> {
        let menu = Menu::new();
        let handles = items(rows)?;
        for handle in &handles {
            menu.append(as_item(handle)).map_err(|e| e.to_string())?;
        }
        Ok((menu, handles))
    }

    fn as_item(handle: &Handle) -> &dyn IsMenuItem {
        match handle {
            Handle::Item(item) => item,
            Handle::Check(item) => item,
            Handle::Sub(sub, _) => sub,
            Handle::Separator(line) => line,
        }
    }

    fn items(rows: &[Row]) -> Result<Vec<Handle>, String> {
        let mut out = Vec::new();
        for row in rows {
            out.push(match row {
                Row::Item { id, label, enabled, shortcut } => {
                    let keys = shortcut.as_deref().and_then(|s| Accelerator::from_str(s).ok());
                    Handle::Item(MenuItem::with_id(id.as_str(), label, *enabled, keys))
                }
                Row::Check { id, label, checked } => {
                    Handle::Check(CheckMenuItem::with_id(id.as_str(), label, true, *checked, None))
                }
                Row::Sub { label, rows } => {
                    let sub = Submenu::new(label, true);
                    let inner = items(rows)?;
                    for handle in &inner {
                        sub.append(as_item(handle)).map_err(|e| e.to_string())?;
                    }
                    Handle::Sub(sub, inner)
                }
                Row::Separator => Handle::Separator(PredefinedMenuItem::separator()),
            });
        }
        Ok(out)
    }
}

#[cfg(all(feature = "tray", target_os = "linux"))]
#[path = "tray_linux.rs"]
mod system;

#[cfg(not(all(feature = "tray", any(target_os = "macos", target_os = "windows", target_os = "linux"))))]
mod system {
    use super::{Look, Notify, SystemTray};

    pub(super) type Icon = ();

    pub(super) fn show(_: &SystemTray, _: &str, _: &Look, _: Notify) -> Result<Icon, String> {
        Err("this build has no tray icon".to_owned())
    }

    pub(super) fn refresh(_: &Icon, _: &SystemTray, _: Option<&Look>) -> Result<(), String> {
        Ok(())
    }
}

/// Whether the system has this app in front, where it can tell. A click on the app's
/// icon in the Dock brings it to the front, and macOS says nothing else that winit hears.
#[cfg(all(feature = "tray", target_os = "macos"))]
pub(crate) fn app_is_active() -> Option<bool> {
    let thread = objc2::MainThreadMarker::new()?;
    Some(objc2_app_kit::NSApplication::sharedApplication(thread).isActive())
}

#[cfg(not(all(feature = "tray", target_os = "macos")))]
pub(crate) fn app_is_active() -> Option<bool> {
    None
}

/// How long one running copy of the app takes to answer another, at most.
const ANSWER_TIME: Duration = Duration::from_millis(500);

/// Tells a copy of the app already running to open its window. `true` if there is one.
pub(crate) fn ask_running_copy(id: &str) -> bool {
    let (address, token) = (instance_address(id), instance_token(id));
    let Ok(mut stream) = TcpStream::connect_timeout(&address, ANSWER_TIME) else {
        return false;
    };
    let _ = stream.set_read_timeout(Some(ANSWER_TIME));
    let _ = stream.set_write_timeout(Some(ANSWER_TIME));
    if stream.write_all(token.as_bytes()).is_err() {
        return false;
    }
    let mut answer = vec![0; token.len()];
    // Something else on this port does not know the token, and is none of our business.
    stream.read_exact(&mut answer).is_ok() && answer == token.as_bytes()
}

/// Listens for other copies of the app for as long as it runs: with a window closed
/// behind an icon, opening the app again must bring that window back, and not start
/// a second app over the same data.
pub(crate) fn listen_for_other_copies(id: &str, notify: Notify) -> Result<(), String> {
    let listener = TcpListener::bind(instance_address(id)).map_err(|e| e.to_string())?;
    let token = instance_token(id);
    std::thread::Builder::new()
        .name("ravenrs-instance".to_owned())
        .spawn(move || {
            for stream in listener.incoming().flatten() {
                if answer_copy(stream, &token) {
                    notify(TrayAction::Open);
                }
            }
        })
        .map(|_| ())
        .map_err(|e| e.to_string())
}

fn answer_copy(mut stream: TcpStream, token: &str) -> bool {
    let _ = stream.set_read_timeout(Some(ANSWER_TIME));
    let _ = stream.set_write_timeout(Some(ANSWER_TIME));
    let mut asked = vec![0; token.len()];
    stream.read_exact(&mut asked).is_ok()
        && asked == token.as_bytes()
        && stream.write_all(token.as_bytes()).is_ok()
}

/// Told apart by person too, so that two people on one computer each have their app.
fn instance_token(id: &str) -> String {
    let person = std::env::var("USER").or_else(|_| std::env::var("USERNAME")).unwrap_or_default();
    format!("ravenrs-instance:{id}:{person}\n")
}

/// A port of the dynamic range, the same for every copy of this app of this person.
fn instance_address(id: &str) -> SocketAddr {
    const FIRST_PORT: u32 = 49152;
    const PORTS: u32 = 16384;
    let hash = instance_token(id)
        .bytes()
        .fold(0x811c_9dc5_u32, |hash, byte| (hash ^ u32::from(byte)).wrapping_mul(0x0100_0193));
    let port = u16::try_from(FIRST_PORT + hash % PORTS).unwrap_or(u16::MAX);
    SocketAddr::from((Ipv4Addr::LOCALHOST, port))
}

#[cfg(test)]
mod tests {
    #![allow(clippy::expect_used, reason = "tests fail loudly")]

    use std::sync::mpsc::channel;

    use super::*;

    #[test]
    fn a_second_copy_finds_the_first_and_opens_its_window() {
        let id = format!("ravenrs-test-{}", std::process::id());
        assert!(!ask_running_copy(&id), "nobody is running yet");

        let (send, heard) = channel();
        let notify: Notify = Arc::new(move |action| send.send(action).expect("the test is listening"));
        listen_for_other_copies(&id, notify).expect("the port is free");

        assert!(ask_running_copy(&id));
        assert_eq!(heard.recv_timeout(Duration::from_secs(5)), Ok(TrayAction::Open));
    }

    #[test]
    fn something_else_on_the_port_is_not_a_copy_of_the_app() {
        let id = format!("ravenrs-test-other-{}", std::process::id());
        let listener = TcpListener::bind(instance_address(&id)).expect("the port is free");
        std::thread::spawn(move || {
            if let Ok((mut stream, _)) = listener.accept() {
                let _ = stream.write_all(b"HTTP/1.1 400 Bad Request\r\n\r\n");
            }
        });
        assert!(!ask_running_copy(&id));
    }

    fn item(id: &str, label: &str, enabled: bool) -> Row {
        Row::Item { id: id.into(), label: label.into(), enabled, shortcut: None }
    }

    #[test]
    fn with_no_entries_the_menu_is_open_and_quit_as_before() {
        assert_eq!(
            rows("Abrir", &[], "Sair"),
            [item(OPEN, "Abrir", true), Row::Separator, item(QUIT, "Sair", true)]
        );
    }

    #[test]
    fn the_menu_is_the_state_then_open_then_the_entries_then_quit() {
        let entries = [
            TrayEntry::status("Autoteste: 18 de 18", Some("há 2 min".into())),
            TrayEntry::item("run", "Rodar autoteste").shortcut("CmdOrCtrl+R"),
            TrayEntry::check("watch", "Rodar ao abrir", true),
            TrayEntry::Separator,
            TrayEntry::Separator,
            TrayEntry::submenu("Cenários", vec![TrayEntry::item("open:financas", "Raven Finanças")]),
            TrayEntry::item("ravenrs:update", "Reiniciar para atualizar").detail("Versão 0.1.8 pronta"),
            TrayEntry::item("off", "Delegar ao Codex").enabled(false),
            TrayEntry::Separator,
        ];
        let quiet = |label: &str| item(QUIET, label, false);
        assert_eq!(
            rows("Abrir", &entries, "Sair"),
            [
                quiet("Autoteste: 18 de 18"),
                quiet("há 2 min"),
                Row::Separator,
                item(OPEN, "Abrir", true),
                Row::Separator,
                Row::Item {
                    id: "run".into(),
                    label: "Rodar autoteste".into(),
                    enabled: true,
                    shortcut: Some("CmdOrCtrl+R".into())
                },
                Row::Check { id: "watch".into(), label: "Rodar ao abrir".into(), checked: true },
                Row::Separator,
                Row::Sub {
                    label: "Cenários".into(),
                    rows: vec![item("open:financas", "Raven Finanças", true)]
                },
                item("ravenrs:update", "Reiniciar para atualizar", true),
                quiet("Versão 0.1.8 pronta"),
                item("off", "Delegar ao Codex", false),
                Row::Separator,
                item(QUIT, "Sair", true),
            ]
        );
    }

    #[test]
    fn new_words_keep_the_shape_and_new_lines_do_not() {
        let menu = |label: &str, extra: bool| {
            let mut entries = vec![
                TrayEntry::status(label, None),
                TrayEntry::submenu("Disparar", vec![TrayEntry::item("rpw:disparar:a", "a")]),
                TrayEntry::check("rpw:avisar", "Avisar", true),
            ];
            if extra {
                entries.push(TrayEntry::item("open:rpw:build:6:a", "a #6"));
            }
            rows("Abrir", &entries, "Sair")
        };
        assert!(same_shape(
            &menu("Rodando: a #5 · há 4 min", false),
            &menu("Rodando: a #5 · há 5 min", false)
        ));
        assert!(!same_shape(&menu("x", false), &menu("x", true)), "a line more makes the menu again");
        let unchecked = rows("Abrir", &[TrayEntry::check("rpw:avisar", "Avisar", false)], "Sair");
        let checked = rows("Abrir", &[TrayEntry::check("rpw:avisar", "Avisar", true)], "Sair");
        assert!(same_shape(&unchecked, &checked), "a check that changes changes in place");
        let other = rows("Abrir", &[TrayEntry::item("rpw:avisar", "Avisar")], "Sair");
        assert!(!same_shape(&checked, &other), "another kind of line is another menu");
    }

    #[test]
    fn a_chosen_id_becomes_the_action_and_a_quiet_line_is_nothing() {
        assert_eq!(action_of(OPEN), Some(TrayAction::Open));
        assert_eq!(action_of(QUIT), Some(TrayAction::Quit));
        assert_eq!(action_of(QUIET), None);
        assert_eq!(action_of("run"), Some(TrayAction::Select("run".into())));
    }

    #[test]
    fn a_choice_reaches_the_app() {
        let heard = Rc::new(std::cell::RefCell::new(Vec::new()));
        let h = heard.clone();
        let tray = SystemTray::new("Notes").on_select(move |id| h.borrow_mut().push(id.to_owned()));
        tray.select("run");
        assert_eq!(*heard.borrow(), ["run"]);
    }

    #[test]
    fn the_look_is_the_app_icon_until_the_app_sets_one() {
        let app = ImageData::from_fn(2, 2, |_, _| ravenrs_core::Color::BLACK).expect("a picture");
        let light =
            ImageData::from_fn(2, 2, |_, _| ravenrs_core::Color::rgb(0.2, 0.3, 0.9)).expect("a picture");
        let dark =
            ImageData::from_fn(2, 2, |_, _| ravenrs_core::Color::rgb(0.6, 0.7, 1.0)).expect("a picture");
        let plain = look("Raven Pennyworth", &app, None, None, true);
        assert!(plain.image == app && !plain.template);
        assert_eq!(plain.tooltip, "Raven Pennyworth");
        let icon = TrayIcon::new(light.clone()).on_dark(dark.clone());
        let on_dark = look("Raven Pennyworth", &app, Some(&icon), Some("2".into()), true);
        assert!(on_dark.image == dark);
        assert_eq!(on_dark.title.as_deref(), Some("2"));
        assert_eq!(on_dark.tooltip, "Raven Pennyworth · 2", "where there is no room beside it");
        assert!(look("x", &app, Some(&icon), None, false).image == light);
        assert!(look("x", &app, Some(&TrayIcon::template(light)), None, false).template);
    }

    #[test]
    fn an_icon_always_visible_is_asked_for_and_the_default_stays() {
        assert!(!SystemTray::new("Notes").is_always_visible(), "as before");
        assert!(SystemTray::new("Raven Pennyworth").always_visible().is_always_visible());
    }

    #[test]
    fn the_address_stays_the_same_and_in_the_dynamic_range() {
        let address = instance_address("notes");
        assert_eq!(address, instance_address("notes"));
        assert!(address.ip().is_loopback() && address.port() >= 49152);
    }
}
