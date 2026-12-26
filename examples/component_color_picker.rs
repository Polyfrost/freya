#![cfg_attr(
    all(not(debug_assertions), target_os = "windows"),
    windows_subsystem = "windows"
)]
use freya::prelude::*;

fn main() {
    launch(LaunchConfig::new().with_window(WindowConfig::new(app)))
}

fn app() -> impl IntoElement {
    let selection = use_state(|| Hsva::from(Color::from_rgb(205, 86, 86)));
    let mut open = use_state(|| false);

    let toggle_picker = move |_: Event<PressEventData>| open.toggle();
    let close_picker = move |_: Event<PointerEventData>| open.set(false);

    let color = selection().to_color();

    rect().padding(24.).child(
        Attached::new(
            Button::new().compact().on_press(toggle_picker).child(
                rect()
                    .width(Size::px(20.))
                    .height(Size::px(20.))
                    .corner_radius(10.)
                    .background(color)
                    .a11y_alt(format!("Choose a color: {}", color.to_hex_string())),
            ),
        )
        .right()
        .maybe_child(open().then(|| {
            rect().on_pointer_press_outside(close_picker).child(
                Card::new().child(
                    rect()
                        .width(Size::px(220.))
                        .spacing(8.)
                        .child(SaturationValuePicker::new(selection))
                        .child(HueSlider::new(selection)),
                ),
            )
        })),
    )
}
