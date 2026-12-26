use freya::prelude::Button;
use freya_core::prelude::*;
use freya_testing::prelude::*;

#[test]
pub fn button_test() {
    fn button_app() -> impl IntoElement {
        let mut state = use_state(|| false);

        Button::new()
            .on_press(move |_| {
                state.toggle();
            })
            .child(format!("{}", state.read()))
    }

    let mut test = launch_test(button_app);

    assert!(test.query(&find::text("false")).find().is_some());

    test.click_at((15.0, 15.0));

    assert!(test.query(&find::text("true")).find().is_some());
}

#[test]
fn button_can_skip_keyboard_navigation_without_disabling_focus() {
    let mut test = launch_test(|| {
        rect()
            .child(
                Button::new()
                    .enabled(false)
                    .a11y_focusable(true)
                    .child("Disabled"),
            )
            .child(
                Button::new()
                    .a11y_focusable(Focusable::SkipNavigation)
                    .child("Skipped"),
            )
            .child(Button::new().child("Default"))
    });
    let buttons = test.query(&find::role(AccessibilityRole::Button)).all();
    let [disabled, skipped, default] = buttons.as_slice() else {
        panic!("expected three buttons");
    };
    let disabled = disabled.element().accessibility().a11y_id.unwrap();
    let skipped = skipped.element().accessibility().a11y_id.unwrap();
    let default = default.element().accessibility().a11y_id.unwrap();

    test.press_key(Key::Named(NamedKey::Tab));
    assert_eq!(test.sync_and_update().focus, default);

    test.run_in(|| skipped.request_focus());
    assert_eq!(test.sync_and_update().focus, skipped);

    test.run_in(|| disabled.request_focus());
    assert_eq!(test.sync_and_update().focus, skipped);
}

#[test]
pub fn button_keyboard_press_test() {
    fn button_app() -> impl IntoElement {
        let mut state = use_state(|| false);

        Button::new()
            .on_press(move |_| {
                state.toggle();
            })
            .child(format!("{}", state.read()))
    }

    let mut test = launch_test(button_app);

    assert!(test.query(&find::text("false")).find().is_some());

    // Focus the button by clicking it
    test.press_key(Key::Named(NamedKey::Tab));
    test.sync_and_update();
    test.sync_and_update();
    test.sync_and_update();
    test.sync_and_update();

    assert!(test.query(&find::text("false")).find().is_some());

    // Press Enter key while button is focused
    test.press_key(Key::Named(NamedKey::Enter));

    assert!(test.query(&find::text("true")).find().is_some());
}
