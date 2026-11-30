//! The system's own notifications, for what must reach someone outside the window.

use std::sync::Arc;

/// Shows notifications in the system's own place: the Notification Center on macOS,
/// a toast on Windows and the notification server on Linux, which plain GNOME has
/// even without a tray.
///
/// Use it for what must reach the person while they are looking elsewhere: a reminder,
/// a long export that finished. Inside the window, a toast of `ravenrs-widgets` is better.
///
/// [`send`](Self::send) shows a title and a line. [`show`](Self::show) takes a [`SystemNotice`]
/// with buttons, an id that replaces the last notice with the same one, and a payload; what the
/// person chose reaches [`on_action`](Self::on_action) on macOS and Linux. Windows shows the title
/// and the line only, for now (#1171).
///
/// Needs the `notifications` feature. Without it, the type still exists, so the app
/// compiles the same, and [`send`](Self::send) returns an error.
///
/// ```no_run
/// use ravenrs_platform_native::{SystemNotice, SystemNotifier};
///
/// let notifier = SystemNotifier::new("Notes").bundle_id("com.example.notes");
/// std::thread::spawn(move || notifier.send("Saved", "Your notes are safe."));
///
/// let tasks = SystemNotifier::new("Raven Pennyworth")
///     .on_action(|choice| println!("{:?} on {:?}", choice.action, choice.payload));
/// let failed = SystemNotice::new("ravenrs/pr #5 falhou", "no estágio xtask")
///     .id("ravenrs/pr")
///     .action("ver", "Ver")
///     .action("repetir", "Repetir")
///     .payload("build/ravenrs%2Fpr/5");
/// std::thread::spawn(move || tasks.show(&failed));
/// ```
#[derive(Clone)]
#[cfg_attr(not(feature = "notifications"), allow(dead_code, reason = "nothing to show them with"))]
pub struct SystemNotifier {
    name: String,
    bundle_id: Option<String>,
    window: Option<String>,
    on_action: Option<OnAction>,
}

type OnAction = Arc<dyn Fn(NoticeChoice) + Send + Sync>;

impl std::fmt::Debug for SystemNotifier {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SystemNotifier")
            .field("name", &self.name)
            .field("bundle_id", &self.bundle_id)
            .field("window", &self.window)
            .field("on_action", &self.on_action.is_some())
            .finish()
    }
}

/// One notification with more than a title and a line: buttons, an id and what it is about.
///
/// The `id` names what the notice is about, such as a job: a new notice with the same id takes
/// the place of the last one where the system can (Linux) instead of piling up. macOS and Windows
/// keep each one for now (#1171). The `payload` comes back with the choice, so the app knows what to open.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SystemNotice {
    title: String,
    body: String,
    id: Option<String>,
    actions: Vec<(String, String)>,
    payload: Option<String>,
}

/// The most buttons a notice shows: what every system draws.
pub const MOST_ACTIONS: usize = 3;

impl SystemNotice {
    /// A notice with a title and a line under it.
    pub fn new(title: impl Into<String>, body: impl Into<String>) -> Self {
        Self { title: title.into(), body: body.into(), ..Self::default() }
    }

    /// What it is about: a later notice with the same id replaces it where the system can.
    #[must_use]
    pub fn id(mut self, id: impl Into<String>) -> Self {
        self.id = Some(id.into());
        self
    }

    /// A button, by the id the app hears and the words it shows. Past [`MOST_ACTIONS`] buttons,
    /// the rest are left out.
    #[must_use]
    pub fn action(mut self, id: impl Into<String>, label: impl Into<String>) -> Self {
        if self.actions.len() < MOST_ACTIONS {
            self.actions.push((id.into(), label.into()));
        }
        self
    }

    /// What comes back with the choice, such as the address of what to open.
    #[must_use]
    pub fn payload(mut self, payload: impl Into<String>) -> Self {
        self.payload = Some(payload.into());
        self
    }

    /// The title.
    pub fn title(&self) -> &str {
        &self.title
    }

    /// The line under the title.
    pub fn body(&self) -> &str {
        &self.body
    }

    /// The buttons, as (id, words).
    pub fn actions(&self) -> &[(String, String)] {
        &self.actions
    }

    /// A number for the systems that replace notices by number, the same for the same id.
    #[cfg_attr(
        not(all(feature = "notifications", unix, not(target_os = "macos"))),
        allow(dead_code, reason = "only Linux replaces a notice by its number")
    )]
    fn number(&self) -> Option<u32> {
        // FNV-1a: the same id gives the same number in every run of the app.
        self.id.as_ref().map(|id| {
            id.bytes()
                .fold(0x811c_9dc5_u32, |hash, byte| (hash ^ u32::from(byte)).wrapping_mul(0x0100_0193))
                .max(1)
        })
    }

    /// What the person did, from the words the system answered with.
    #[cfg_attr(not(feature = "notifications"), allow(dead_code, reason = "nothing to answer"))]
    fn choice(&self, answer: &str) -> Option<NoticeChoice> {
        if answer == "__closed" {
            return None;
        }
        let action = self.actions.iter().find(|(id, _)| id == answer).map(|(id, _)| id.clone());
        Some(NoticeChoice { id: self.id.clone(), action, payload: self.payload.clone() })
    }
}

/// What the person chose on a [`SystemNotice`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NoticeChoice {
    /// The notice's [`id`](SystemNotice::id).
    pub id: Option<String>,
    /// The button chosen, by its id; `None` for a click on the notice itself.
    pub action: Option<String>,
    /// The notice's [`payload`](SystemNotice::payload).
    pub payload: Option<String>,
}

impl SystemNotifier {
    /// Notifications from the app called `name`.
    pub fn new(name: impl Into<String>) -> Self {
        Self { name: name.into(), bundle_id: None, window: None, on_action: None }
    }

    /// The identifier in the app's `Info.plist`. On macOS it says whose the
    /// notifications are; without one the system stops to ask for an app.
    pub fn bundle_id(mut self, id: impl Into<String>) -> Self {
        self.bundle_id = Some(id.into());
        self
    }

    /// A click on the notification brings back the window of the running app with this
    /// [`AppIdentity`](crate::AppIdentity) id, if it closes to the tray: on Linux, and on macOS
    /// for a notice of [`show`](Self::show) or one sent with [`on_action`](Self::on_action) set.
    pub fn opens_window(mut self, id: impl Into<String>) -> Self {
        self.window = Some(id.into());
        self
    }

    /// What runs when the person clicks a notice of [`show`](Self::show) or one of its buttons,
    /// on a thread of its own, on macOS and Linux. Windows does not tell of it yet (#1171). A
    /// notice closed without a choice says nothing.
    pub fn on_action(mut self, handler: impl Fn(NoticeChoice) + Send + Sync + 'static) -> Self {
        self.on_action = Some(Arc::new(handler));
        self
    }

    /// Shows one. It waits for the system to answer, so call it away from the UI
    /// thread. `Ok` means the system took it: the person may still have them turned off.
    pub fn send(&self, title: &str, body: &str) -> Result<(), String> {
        self.show(&SystemNotice::new(title, body))
    }

    /// Shows `notice`, with its buttons. Away from the UI thread, as [`send`](Self::send).
    pub fn show(&self, notice: &SystemNotice) -> Result<(), String> {
        system::show(self, notice)
    }

    /// Runs what was asked for a choice: the window comes back, and the app hears it.
    #[cfg_attr(not(feature = "notifications"), allow(dead_code, reason = "nothing is chosen"))]
    fn answered(&self, notice: &SystemNotice, answer: &str) {
        let Some(choice) = notice.choice(answer) else { return };
        if let Some(id) = &self.window {
            crate::tray::ask_running_copy(id);
        }
        if let Some(handler) = &self.on_action {
            handler(choice);
        }
    }

    /// Whether anyone waits for what the person chooses.
    #[cfg_attr(not(feature = "notifications"), allow(dead_code, reason = "nothing is chosen"))]
    fn listens(&self) -> bool {
        self.window.is_some() || self.on_action.is_some()
    }
}

/// Waits for the choice on a thread of its own: it lasts as long as the notification does.
#[cfg(all(feature = "notifications", not(target_os = "windows")))]
fn wait_on_thread(job: impl FnOnce() + Send + 'static) -> Result<(), String> {
    std::thread::Builder::new()
        .name("ravenrs-notice".to_owned())
        .spawn(job)
        .map(|_| ())
        .map_err(|e| e.to_string())
}

/// Linux: the notification server, which shows the buttons and tells of the choice.
#[cfg(all(feature = "notifications", unix, not(target_os = "macos")))]
mod system {
    use super::{SystemNotice, SystemNotifier, wait_on_thread};

    pub(super) fn show(notifier: &SystemNotifier, notice: &SystemNotice) -> Result<(), String> {
        let mut notification = notify_rust::Notification::new();
        notification.appname(&notifier.name).summary(notice.title()).body(notice.body());
        if let Some(number) = notice.number() {
            notification.id(number);
        }
        if notifier.listens() {
            // The click on the notice itself.
            notification.action("default", &notifier.name);
        }
        for (id, label) in notice.actions() {
            notification.action(id, label);
        }
        let handle = notification.show().map_err(|e| e.to_string())?;
        if notifier.listens() {
            let (notifier, notice) = (notifier.clone(), notice.clone());
            wait_on_thread(move || handle.wait_for_action(|answer| notifier.answered(&notice, answer)))?;
        }
        Ok(())
    }
}

/// macOS: the Notification Center, through `mac-notification-sys`, the one `notify-rust` uses,
/// which also says what was chosen. One button shows as itself; more go in a menu on the main
/// button. Each notice stays: macOS has no replacing by id here (#1171).
#[cfg(all(feature = "notifications", target_os = "macos"))]
mod system {
    use mac_notification_sys::{MainButton, Notification, NotificationResponse};

    use super::{SystemNotice, SystemNotifier, wait_on_thread};

    pub(super) fn show(notifier: &SystemNotifier, notice: &SystemNotice) -> Result<(), String> {
        if let Some(id) = &notifier.bundle_id {
            // Refused outside the installed app, and then it goes out in Finder's name.
            let _ = mac_notification_sys::set_application(id);
        }
        if !notifier.listens() {
            return send(notice, false).map(|_| ());
        }
        let (notifier, notice) = (notifier.clone(), notice.clone());
        wait_on_thread(move || {
            let answer = match send(&notice, true) {
                Ok(NotificationResponse::ActionButton(label)) => {
                    notice.actions().iter().find(|(_, words)| *words == label).map(|(id, _)| id.clone())
                }
                Ok(NotificationResponse::Click) => Some("default".to_owned()),
                Ok(_) => None,
                Err(e) => {
                    tracing::warn!(error = %e, "the notification did not go out");
                    None
                }
            };
            if let Some(answer) = answer {
                notifier.answered(&notice, &answer);
            }
        })
    }

    /// Sends it; with `wait`, until the person clicks it, chooses a button or closes it.
    fn send(notice: &SystemNotice, wait: bool) -> Result<NotificationResponse, String> {
        let labels: Vec<&str> = notice.actions().iter().map(|(_, words)| words.as_str()).collect();
        let mut notification = Notification::new();
        notification.title(notice.title()).message(notice.body()).wait_for_click(wait);
        match labels.as_slice() {
            [] => {}
            [one] => {
                notification.main_button(MainButton::SingleAction(one));
            }
            [first, ..] => {
                notification.main_button(MainButton::DropdownActions(first, &labels));
            }
        }
        notification.send().map_err(|e| e.to_string())
    }
}

/// Windows: a toast with the title and the line. The `notify-rust` the workspace can use (4.17,
/// as the library builds with Rust 1.88) shows no buttons and tells of no click there (#1171).
#[cfg(all(feature = "notifications", target_os = "windows"))]
mod system {
    use super::{SystemNotice, SystemNotifier};

    pub(super) fn show(notifier: &SystemNotifier, notice: &SystemNotice) -> Result<(), String> {
        let mut notification = notify_rust::Notification::new();
        notification.appname(&notifier.name).summary(notice.title()).body(notice.body());
        notification.show().map_err(|e| e.to_string())
    }
}

#[cfg(not(feature = "notifications"))]
mod system {
    use super::{SystemNotice, SystemNotifier};

    pub(super) fn show(_: &SystemNotifier, _: &SystemNotice) -> Result<(), String> {
        Err("this build has no system notifications".to_owned())
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;

    use super::*;

    fn failed() -> SystemNotice {
        SystemNotice::new("ravenrs/pr #5 falhou", "no estágio xtask")
            .id("ravenrs/pr")
            .action("ver", "Ver")
            .action("repetir", "Repetir")
            .payload("build/ravenrs%2Fpr/5")
    }

    #[test]
    fn a_button_comes_back_with_the_id_and_the_payload() {
        assert_eq!(
            failed().choice("repetir"),
            Some(NoticeChoice {
                id: Some("ravenrs/pr".into()),
                action: Some("repetir".into()),
                payload: Some("build/ravenrs%2Fpr/5".into()),
            })
        );
    }

    #[test]
    fn a_click_on_the_notice_is_no_button_and_closing_it_is_nothing() {
        assert_eq!(failed().choice("default").and_then(|c| c.action), None);
        assert!(failed().choice("default").is_some(), "the click itself counts");
        assert_eq!(failed().choice("__closed"), None);
    }

    #[test]
    fn the_same_id_gives_the_same_number_and_another_a_different_one() {
        let first = failed().number();
        assert!(first.is_some() && first == failed().number());
        assert_ne!(first, SystemNotice::new("a", "b").id("backup/noturno").number());
        assert_eq!(SystemNotice::new("a", "b").number(), None, "with no id the system picks");
    }

    #[test]
    fn past_three_buttons_the_rest_are_left_out() {
        let many =
            SystemNotice::new("a", "b").action("1", "1").action("2", "2").action("3", "3").action("4", "4");
        assert_eq!(many.actions().len(), MOST_ACTIONS);
    }

    #[test]
    fn the_app_hears_the_choice() {
        let heard = Arc::new(Mutex::new(Vec::new()));
        let h = heard.clone();
        let notifier = SystemNotifier::new("Raven Pennyworth").on_action(move |choice| {
            h.lock().unwrap_or_else(std::sync::PoisonError::into_inner).push(choice.action);
        });
        assert!(notifier.listens());
        notifier.answered(&failed(), "ver");
        notifier.answered(&failed(), "__closed");
        assert_eq!(
            *heard.lock().unwrap_or_else(std::sync::PoisonError::into_inner),
            [Some("ver".to_owned())]
        );
        assert!(!SystemNotifier::new("Notes").listens(), "as before: nobody waits");
    }
}
