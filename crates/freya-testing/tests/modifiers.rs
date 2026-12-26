use freya_testing::prelude::*;

#[test]
fn window_modifiers_follow_keyboard_input() {
    let mut test = launch_test(|| {
        let window = Platform::get().current_window();
        if window.modifiers.read().contains(Modifiers::SHIFT) {
            "Shift held"
        } else {
            "Shift released"
        }
    });

    assert_eq!(test.query(&find::text("Shift released")).count(), 1);

    test.send_event(PlatformEvent::Keyboard {
        name: KeyboardEventName::KeyDown,
        key: Key::Named(NamedKey::Shift),
        code: Code::ShiftLeft,
        modifiers: Modifiers::SHIFT,
    });
    test.sync_and_update();
    assert_eq!(test.query(&find::text("Shift held")).count(), 1);

    test.send_event(PlatformEvent::Keyboard {
        name: KeyboardEventName::KeyUp,
        key: Key::Named(NamedKey::Shift),
        code: Code::ShiftLeft,
        modifiers: Modifiers::empty(),
    });
    test.sync_and_update();
    assert_eq!(test.query(&find::text("Shift released")).count(), 1);
}
