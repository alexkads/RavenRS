//! What winit hears from the keyboard and the mouse, in the toolkit's own events.

use ravenrs_core::{Key, Modifiers, PointerButton};
use winit::event::{MouseButton, WindowEvent};
use winit::keyboard::{Key as WinitKey, NamedKey};

/// What the person does to the interface, which does not reach it while a driver is in control.
/// Losing the focus is among it: the person may click the terminal to step the test.
pub(crate) fn is_person_input(event: &WindowEvent) -> bool {
    matches!(
        event,
        WindowEvent::CursorMoved { .. }
            | WindowEvent::CursorLeft { .. }
            | WindowEvent::MouseInput { .. }
            | WindowEvent::MouseWheel { .. }
            | WindowEvent::PinchGesture { .. }
            | WindowEvent::ModifiersChanged(_)
            | WindowEvent::KeyboardInput { .. }
            | WindowEvent::Focused(_)
            | WindowEvent::HoveredFile(_)
            | WindowEvent::HoveredFileCancelled
            | WindowEvent::DroppedFile(_)
            | WindowEvent::Touch(_)
    )
}

/// Ctrl+Shift+D, or Cmd+Shift+D on a Mac, opens the diagnostics panel.
pub(crate) fn is_diagnostics_shortcut(key: &WinitKey, modifiers: Modifiers) -> bool {
    (modifiers.ctrl || modifiers.meta)
        && modifiers.shift
        && matches!(key, WinitKey::Character(c) if c.eq_ignore_ascii_case("d"))
}

pub(crate) fn map_key(key: &WinitKey) -> Key {
    match key {
        WinitKey::Named(NamedKey::Enter) => Key::Enter,
        WinitKey::Named(NamedKey::Space) => Key::Space,
        WinitKey::Named(NamedKey::Tab) => Key::Tab,
        WinitKey::Named(NamedKey::Escape) => Key::Escape,
        WinitKey::Named(NamedKey::Backspace) => Key::Backspace,
        WinitKey::Named(NamedKey::Delete) => Key::Delete,
        WinitKey::Named(NamedKey::Home) => Key::Home,
        WinitKey::Named(NamedKey::End) => Key::End,
        WinitKey::Named(NamedKey::PageUp) => Key::PageUp,
        WinitKey::Named(NamedKey::PageDown) => Key::PageDown,
        WinitKey::Named(NamedKey::ArrowLeft) => Key::ArrowLeft,
        WinitKey::Named(NamedKey::ArrowRight) => Key::ArrowRight,
        WinitKey::Named(NamedKey::ArrowUp) => Key::ArrowUp,
        WinitKey::Named(NamedKey::ArrowDown) => Key::ArrowDown,
        WinitKey::Named(NamedKey::F1) => Key::Function(1),
        WinitKey::Named(NamedKey::F2) => Key::Function(2),
        WinitKey::Named(NamedKey::F3) => Key::Function(3),
        WinitKey::Named(NamedKey::F4) => Key::Function(4),
        WinitKey::Named(NamedKey::F5) => Key::Function(5),
        WinitKey::Named(NamedKey::F6) => Key::Function(6),
        WinitKey::Named(NamedKey::F7) => Key::Function(7),
        WinitKey::Named(NamedKey::F8) => Key::Function(8),
        WinitKey::Named(NamedKey::F9) => Key::Function(9),
        WinitKey::Named(NamedKey::F10) => Key::Function(10),
        WinitKey::Named(NamedKey::F11) => Key::Function(11),
        WinitKey::Named(NamedKey::F12) => Key::Function(12),
        WinitKey::Character(c) if c.as_str() == " " => Key::Space,
        WinitKey::Character(c) => Key::Character(c.to_string()),
        other => Key::Other(format!("{other:?}")),
    }
}

pub(crate) fn map_button(button: MouseButton) -> PointerButton {
    match button {
        MouseButton::Left => PointerButton::Primary,
        MouseButton::Right => PointerButton::Secondary,
        MouseButton::Middle => PointerButton::Auxiliary,
        MouseButton::Back => PointerButton::Other(3),
        MouseButton::Forward => PointerButton::Other(4),
        MouseButton::Other(n) => PointerButton::Other(n),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_diagnostics_shortcut_needs_both_modifiers() {
        let key = WinitKey::Character("D".into());
        let held = |ctrl, shift, meta| Modifiers { ctrl, shift, meta, ..Modifiers::default() };
        assert!(is_diagnostics_shortcut(&key, held(true, true, false)));
        assert!(is_diagnostics_shortcut(&key, held(false, true, true)));
        assert!(!is_diagnostics_shortcut(&key, held(true, false, false)));
        assert!(!is_diagnostics_shortcut(&key, held(false, true, false)));
        assert!(!is_diagnostics_shortcut(&WinitKey::Character("e".into()), held(true, true, false)));
    }

    #[test]
    fn named_keys_map_to_raven_keys() {
        let cases = [
            (NamedKey::Enter, Key::Enter),
            (NamedKey::Space, Key::Space),
            (NamedKey::Tab, Key::Tab),
            (NamedKey::Escape, Key::Escape),
            (NamedKey::Backspace, Key::Backspace),
            (NamedKey::Delete, Key::Delete),
            (NamedKey::Home, Key::Home),
            (NamedKey::End, Key::End),
            (NamedKey::PageUp, Key::PageUp),
            (NamedKey::PageDown, Key::PageDown),
            (NamedKey::ArrowLeft, Key::ArrowLeft),
            (NamedKey::ArrowRight, Key::ArrowRight),
            (NamedKey::ArrowUp, Key::ArrowUp),
            (NamedKey::ArrowDown, Key::ArrowDown),
        ];
        for (named, expected) in cases {
            assert_eq!(map_key(&WinitKey::Named(named)), expected, "{named:?}");
        }
    }

    #[test]
    fn characters_and_unknown_keys() {
        assert_eq!(map_key(&WinitKey::Character(" ".into())), Key::Space, "a typed space is the Space key");
        assert_eq!(map_key(&WinitKey::Character("ç".into())), Key::Character("ç".into()));
        assert_eq!(map_key(&WinitKey::Named(NamedKey::F5)), Key::Function(5));
        assert!(matches!(map_key(&WinitKey::Named(NamedKey::F13)), Key::Other(name) if name.contains("F13")));
    }

    #[test]
    fn mouse_buttons_map_to_pointer_buttons() {
        assert_eq!(map_button(MouseButton::Left), PointerButton::Primary);
        assert_eq!(map_button(MouseButton::Right), PointerButton::Secondary);
        assert_eq!(map_button(MouseButton::Middle), PointerButton::Auxiliary);
        assert_eq!(map_button(MouseButton::Back), PointerButton::Other(3));
        assert_eq!(map_button(MouseButton::Forward), PointerButton::Other(4));
        assert_eq!(map_button(MouseButton::Other(9)), PointerButton::Other(9));
    }
}
