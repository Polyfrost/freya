use freya_core::prelude::*;
use torin::prelude::{
    Area,
    Position,
    Size2D,
    Vector2D,
};

/// Position where the attached element will be placed relative to the inner element.
#[derive(PartialEq, Clone, Copy, Debug, Default)]
pub enum AttachedPosition {
    Top,
    #[default]
    Bottom,
    BottomLeft,
    BottomRight,
    Left,
    Right,
}

/// A container that attaches elements to the top, bottom, left, or right of an inner element.
///
/// # Example
///
/// ```rust
/// # use freya::prelude::*;
/// fn app() -> impl IntoElement {
///     let mut open = use_state(|| false);
///
///     Attached::new(
///         Button::new()
///             .on_press(move |_| open.toggle())
///             .child("Toggle"),
///     )
///     .bottom()
///     .maybe_child(open().then(|| label().text("Attached below!")))
/// }
/// ```
#[derive(PartialEq)]
pub struct Attached {
    inner: Element,
    children: Vec<Element>,
    position: AttachedPosition,
    key: DiffKey,
}

impl KeyExt for Attached {
    fn key_mut(&mut self) -> &mut DiffKey {
        &mut self.key
    }
}

impl ChildrenExt for Attached {
    fn children_mut(&mut self) -> &mut Vec<Element> {
        &mut self.children
    }
}

impl Attached {
    pub fn new(inner: impl IntoElement) -> Self {
        Self {
            inner: inner.into_element(),
            children: vec![],
            position: AttachedPosition::Bottom,
            key: DiffKey::None,
        }
    }

    pub fn position(mut self, position: AttachedPosition) -> Self {
        self.position = position;
        self
    }

    pub fn top(self) -> Self {
        self.position(AttachedPosition::Top)
    }

    pub fn bottom(self) -> Self {
        self.position(AttachedPosition::Bottom)
    }

    pub fn bottom_left(self) -> Self {
        self.position(AttachedPosition::BottomLeft)
    }

    pub fn bottom_right(self) -> Self {
        self.position(AttachedPosition::BottomRight)
    }

    pub fn left(self) -> Self {
        self.position(AttachedPosition::Left)
    }

    pub fn right(self) -> Self {
        self.position(AttachedPosition::Right)
    }
}

impl Component for Attached {
    fn render(&self) -> impl IntoElement {
        let mut inner_area = use_state(|| None::<Area>);
        let mut attached_size = use_state(|| None::<Size2D>);

        let on_inner_sized = move |event: Event<SizedEventData>| {
            inner_area.set_if_modified(Some(event.area));
        };
        let on_attached_sized = move |event: Event<SizedEventData>| {
            attached_size.set_if_modified(Some(event.area.size));
        };

        let inner = inner_area();
        let attached = attached_size();
        let is_measured = inner.is_some() && attached.is_some();
        let inner_size = inner.unwrap_or_default().size;
        let size = attached.unwrap_or_default();
        let center = (inner_size - size).to_vector() / 2.;

        let mut offset = match self.position {
            AttachedPosition::Top => Vector2D::new(center.x, -size.height),
            AttachedPosition::Bottom => Vector2D::new(center.x, inner_size.height),
            AttachedPosition::BottomLeft => Vector2D::new(0., inner_size.height),
            AttachedPosition::BottomRight => {
                Vector2D::new(inner_size.width - size.width, inner_size.height)
            }
            AttachedPosition::Left => Vector2D::new(-size.width, center.y),
            AttachedPosition::Right => Vector2D::new(inner_size.width, center.y),
        };

        if let (Some(inner), Some(size)) = (inner, attached) {
            let window = *Platform::get().current_window().root_size.read();
            let room_left = inner.min_x();
            let room_right = window.width - inner.max_x();
            let room_above = inner.min_y();
            let room_below = window.height - inner.max_y();

            match self.position {
                AttachedPosition::Top if room_above < size.height && room_below >= size.height => {
                    offset.y = inner_size.height;
                }
                AttachedPosition::Bottom
                | AttachedPosition::BottomLeft
                | AttachedPosition::BottomRight
                    if room_below < size.height && room_above >= size.height =>
                {
                    offset.y = -size.height;
                }
                AttachedPosition::Left if room_left < size.width && room_right >= size.width => {
                    offset.x = inner_size.width;
                }
                AttachedPosition::Right if room_right < size.width && room_left >= size.width => {
                    offset.x = -size.width;
                }
                _ => {}
            }

            let origin = inner.origin + offset;
            offset.x = origin.x.clamp(0., (window.width - size.width).max(0.)) - inner.min_x();
            offset.y = origin.y.clamp(0., (window.height - size.height).max(0.)) - inner.min_y();
        }

        rect()
            .on_sized(on_inner_sized)
            .child(self.inner.clone())
            .maybe_child((!self.children.is_empty()).then(|| {
                rect()
                    .on_sized(on_attached_sized)
                    .position(Position::new_absolute().left(offset.x).top(offset.y))
                    .layer(Layer::Overlay)
                    .opacity(if is_measured { 1. } else { 0. })
                    .children(self.children.clone())
            }))
    }

    fn render_key(&self) -> DiffKey {
        self.key.clone().or(self.default_key())
    }
}
