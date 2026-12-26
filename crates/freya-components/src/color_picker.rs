use freya_core::prelude::*;
use torin::prelude::{
    Area,
    Point2D,
    Position,
    Size,
};

/// An HSV color selection that retains its hue even when the displayed color is gray or black.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Hsva {
    /// Hue in degrees from 0 to 360, with red at both endpoints.
    pub hue: f32,
    /// Saturation from 0 to 1.
    pub saturation: f32,
    /// Value from 0 to 1.
    pub value: f32,
    /// Alpha from 0 to 255.
    pub alpha: u8,
}

impl From<Color> for Hsva {
    fn from(color: Color) -> Self {
        let hsv = color.to_hsv();
        Self {
            hue: hsv.h,
            saturation: hsv.s,
            value: hsv.v,
            alpha: color.a(),
        }
    }
}

impl Hsva {
    pub fn to_color(self) -> Color {
        Color::from_hsv(self.hue % 360., self.saturation, self.value).with_a(self.alpha)
    }

    fn hue_color(self) -> Color {
        Color::from_hsv(self.hue % 360., 1., 1.)
    }
}

/// A two-dimensional gradient for editing the saturation and value of a color.
///
/// Share the same selection with [`HueSlider`] to edit the hue separately.
///
/// # Example
///
/// ```rust
/// # use freya::prelude::*;
/// fn app() -> impl IntoElement {
///     let selection = use_state(|| Hsva::from(Color::RED));
///
///     rect()
///         .width(Size::px(220.))
///         .spacing(8.)
///         .child(SaturationValuePicker::new(selection))
///         .child(HueSlider::new(selection))
/// }
/// ```
#[derive(Clone, PartialEq)]
pub struct SaturationValuePicker {
    selection: Writable<Hsva>,
    key: DiffKey,
}

impl SaturationValuePicker {
    pub fn new(selection: impl IntoWritable<Hsva>) -> Self {
        Self {
            selection: selection.into_writable(),
            key: DiffKey::None,
        }
    }
}

impl KeyExt for SaturationValuePicker {
    fn key_mut(&mut self) -> &mut DiffKey {
        &mut self.key
    }
}

impl Component for SaturationValuePicker {
    fn render(&self) -> impl IntoElement {
        let (control, area) = use_color_drag(self.selection.clone(), |selection, area, point| {
            selection.saturation = ((point.x - area.min_x()) / area.width()).clamp(0., 1.);
            selection.value = 1. - ((point.y - area.min_y()) / area.height()).clamp(0., 1.);
        });
        let selection = *self.selection.read();

        control
            .height(Size::px(140.))
            .child(
                rect()
                    .expanded()
                    .corner_radius(4.)
                    .overflow(Overflow::Clip)
                    .background(
                        LinearGradient::new()
                            .angle(-90.)
                            .stop((Color::WHITE, 0.))
                            .stop((selection.hue_color(), 100.)),
                    )
                    .child(
                        rect()
                            .position(Position::new_absolute())
                            .expanded()
                            .background(
                                LinearGradient::new()
                                    .stop((Color::TRANSPARENT, 0.))
                                    .stop((Color::BLACK, 100.)),
                            ),
                    ),
            )
            .child(
                color_indicator(selection.to_color())
                    .position(
                        Position::new_absolute()
                            .left(selection.saturation * area.width() - 7.)
                            .top((1. - selection.value) * area.height() - 7.),
                    )
                    .width(Size::px(14.))
                    .height(Size::px(14.))
                    .corner_radius(7.),
            )
    }

    fn render_key(&self) -> DiffKey {
        self.key.clone().or(self.default_key())
    }
}

/// A horizontal gradient for editing the hue of a color without changing its other channels.
#[derive(Clone, PartialEq)]
pub struct HueSlider {
    selection: Writable<Hsva>,
    key: DiffKey,
}

impl HueSlider {
    pub fn new(selection: impl IntoWritable<Hsva>) -> Self {
        Self {
            selection: selection.into_writable(),
            key: DiffKey::None,
        }
    }
}

impl KeyExt for HueSlider {
    fn key_mut(&mut self) -> &mut DiffKey {
        &mut self.key
    }
}

impl Component for HueSlider {
    fn render(&self) -> impl IntoElement {
        let (control, area) = use_color_drag(self.selection.clone(), |selection, area, point| {
            let fraction = ((point.x - area.min_x()) / area.width()).clamp(0., 1.);
            selection.hue = fraction * 360.;
        });
        let selection = *self.selection.read();

        control
            .height(Size::px(18.))
            .corner_radius(4.)
            .background(
                LinearGradient::new()
                    .angle(-90.)
                    .stop(((255, 0, 0), 0.))
                    .stop(((255, 255, 0), 16.))
                    .stop(((0, 255, 0), 33.))
                    .stop(((0, 255, 255), 50.))
                    .stop(((0, 0, 255), 66.))
                    .stop(((255, 0, 255), 83.))
                    .stop(((255, 0, 0), 100.)),
            )
            .child(
                color_indicator(selection.hue_color())
                    .position(
                        Position::new_absolute()
                            .left(selection.hue / 360. * area.width() - 3.)
                            .top(-1.),
                    )
                    .width(Size::px(6.))
                    .height(Size::px(20.))
                    .corner_radius(3.),
            )
    }

    fn render_key(&self) -> DiffKey {
        self.key.clone().or(self.default_key())
    }
}

fn color_indicator(color: Color) -> Rect {
    rect()
        .layer(3)
        .background(color)
        .border(
            Border::new()
                .fill(Color::WHITE)
                .width(2.)
                .alignment(BorderAlignment::Inner),
        )
        .shadow(Shadow::new().blur(4.).color((0, 0, 0, 0.4)))
}

fn use_color_drag(
    mut selection: Writable<Hsva>,
    on_drag: impl Fn(&mut Hsva, Area, Point2D) + Clone + 'static,
) -> (Rect, Area) {
    let mut area = use_state(Area::default);
    let mut dragging = use_state(|| false);

    let update = move |point| {
        let area = *area.peek();
        if !area.is_empty() {
            let mut next = *selection.peek();
            on_drag(&mut next, area, point);
            selection.set_if_modified(next);
        }
    };
    let on_pointer_down = {
        let mut update = update.clone();
        move |event: Event<PointerEventData>| {
            if event.data().is_primary() {
                dragging.set(true);
                update(event.global_location().to_f32());
                event.stop_propagation();
                event.prevent_default();
            }
        }
    };
    let on_pointer_move = {
        let mut update = update;
        move |event: Event<PointerEventData>| {
            if *dragging.peek() {
                update(event.global_location().to_f32());
            }
        }
    };
    let on_pointer_up = move |_: Event<PointerEventData>| dragging.set_if_modified(false);
    let on_sized = move |event: Event<SizedEventData>| area.set_if_modified(event.area);

    (
        rect()
            .width(Size::fill())
            .on_sized(on_sized)
            .on_pointer_down(on_pointer_down)
            .on_global_pointer_move(on_pointer_move)
            .on_global_pointer_up(on_pointer_up),
        area(),
    )
}
