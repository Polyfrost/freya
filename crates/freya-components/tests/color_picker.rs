use freya::prelude::*;
use freya_testing::prelude::*;

fn picker(initial: Color) -> impl IntoElement {
    let selection = use_state(|| Hsva::from(initial));
    let color = selection().to_color();

    rect()
        .width(Size::px(220.))
        .child(format!("Color: {}", color.to_hex_string()))
        .child(SaturationValuePicker::new(selection))
        .child(HueSlider::new(selection))
}

fn area_with_size(test: &TestingRunner, width: Option<f32>, height: f32) -> Area {
    test.query(&find::predicate("color picker control", |node, element| {
        let area = node.layout().area;
        Rect::try_downcast(element).is_some()
            && (area.height() - height).abs() < 1.
            && width.is_none_or(|width| (area.width() - width).abs() < 1.)
    }))
    .first()
    .unwrap()
    .layout()
    .area
}

fn assert_color(test: &TestingRunner, expected: Color) {
    let expected = format!("Color: {}", expected.to_hex_string());
    test.query(&find::text(&expected)).get();
}

#[test]
fn color_picker_sv_selects_correct_color_and_preserves_alpha() {
    let mut test = launch_test(|| picker(Color::RED.with_a(128)));
    test.sync_and_update();

    let field = area_with_size(&test, None, 140.).to_f64();
    test.click_at((
        field.min_x() + field.width() * 0.75,
        field.min_y() + field.height() * 0.25,
    ));
    assert_color(&test, Color::from_hsv(0., 0.75, 0.75).with_a(128));
}

#[test]
fn color_picker_can_reach_pure_red() {
    let mut test = launch_test(|| picker(Color::RED));
    test.sync_and_update();

    let field = area_with_size(&test, None, 140.).to_f64();
    test.press_at(field.center());
    test.move_cursor_to((field.max_x() + 5., field.min_y() - 5.));
    test.release_at((field.max_x() + 5., field.min_y() - 5.));
    assert_color(&test, Color::RED);
}

#[test]
fn color_picker_hue_drag_keeps_indicator_at_right_edge() {
    let mut test = launch_test(|| picker(Color::RED));
    test.sync_and_update();

    let hue = area_with_size(&test, None, 18.).to_f64();
    test.press_at(hue.center());
    assert_color(&test, Color::from_hsv(180., 1., 1.));

    let past_right_edge = (hue.max_x() + 10., hue.center().y);
    test.move_cursor_to(past_right_edge);
    test.release_at(past_right_edge);

    let indicator = area_with_size(&test, Some(6.), 20.);
    assert!(
        (f64::from(indicator.center().x) - hue.max_x()).abs() < 1.,
        "hue indicator center {} should be at the right edge {}",
        indicator.center().x,
        hue.max_x(),
    );
    assert_color(&test, Color::RED);
}

#[test]
fn hue_selected_on_gray_is_used_when_saturation_increases() {
    let gray = Color::from_rgb(128, 128, 128).with_a(128);
    let mut test = launch_test(move || picker(gray));
    test.sync_and_update();

    let hue = area_with_size(&test, None, 18.).to_f64();
    test.click_at(hue.center());
    assert_color(&test, gray);

    let field = area_with_size(&test, None, 140.).to_f64();
    test.click_at(field.center());
    assert_color(&test, Color::from_hsv(180., 0.5, 0.5).with_a(128));
}

#[test]
fn attached_color_picker_flips_when_the_trigger_moves() {
    fn app() -> impl IntoElement {
        let selection = use_state(|| Hsva::from(Color::RED));
        let mut aligned_right = use_state(|| false);
        let move_trigger = move |event: Event<KeyboardEventData>| {
            if event.key == Key::Named(NamedKey::ArrowRight) {
                aligned_right.toggle();
            }
        };

        rect()
            .expanded()
            .on_global_key_down(move_trigger)
            .main_align(if aligned_right() {
                Alignment::End
            } else {
                Alignment::Start
            })
            .horizontal()
            .child(
                Attached::new(rect().width(Size::px(40.)).height(Size::px(24.)))
                    .right()
                    .child(
                        rect()
                            .width(Size::px(220.))
                            .child(SaturationValuePicker::new(selection))
                            .child(HueSlider::new(selection)),
                    ),
            )
    }

    let window = Size2D::new(400., 500.);
    let mut test = TestingRunner::new(app, window, |_| {}, 1.).0;
    test.sync_and_update();

    let left = area_with_size(&test, None, 140.);
    assert!(left.min_x() >= 40.);

    test.press_key(Key::Named(NamedKey::ArrowRight));
    test.sync_and_update();

    let right = area_with_size(&test, None, 140.);
    assert!(right.min_x() > left.min_x());
    assert!(right.max_x() <= window.width - 40.);
    assert!(right.min_y() >= 0.);
}
