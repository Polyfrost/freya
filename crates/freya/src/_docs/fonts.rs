//! # Fonts
//!
//! Freya makes the fonts installed in your system available to your app, but you can also embed
//! fonts in your application, or load them while the application is running.
//!
//! ## System fonts
//!
//! Native apps try the default UI families in the order listed.
//! Access these lists with [`Platform::system_ui_fonts`](freya_core::platform::Platform::system_ui_fonts)
//! and [`Platform::monospace_fonts`](freya_core::platform::Platform::monospace_fonts).
//!
//! | Platform | Default UI families | UI monospace families |
//! | --- | --- | --- |
//! | Windows | `Segoe UI`, `Segoe UI Emoji`, `Noto Sans`, `Arial` | `Cascadia Mono`, `Consolas`, `Noto Sans Mono`, `Courier New` |
//! | macOS | `.AppleSystemUIFont`, `Noto Sans`, `Arial` | `Menlo`, `Noto Sans Mono`, `Courier New` |
//! | Linux | `Ubuntu`, `Adwaita Sans`, `Noto Sans`, `Arial` | `Ubuntu Mono`, `Adwaita Mono`, `DejaVu Sans Mono`, `Noto Sans Mono`, `Courier New` |
//! | Android | `Roboto`, `Noto Sans`, `Arial` | `monospace`, `Noto Sans Mono`, `Courier New` |
//! | Other platforms | `Noto Sans`, `Arial` | `Noto Sans Mono`, `Courier New` |
//!
//! Use [`system_ui_font`](freya_core::elements::extensions::TextStyleExt::system_ui_font) to
//! prefer the platform-specific families even if the app has a custom default. The app's fallback
//! fonts still apply when a family or glyph is missing.
//!
//! ```rust,no_run
//! # use freya::prelude::*;
//! fn app() -> impl IntoElement {
//!     label().system_ui_font().text("System UI text")
//! }
//! ```
//!
//! Use [`ui_monospace_font`](freya_core::elements::extensions::TextStyleExt::ui_monospace_font) to
//! try the UI monospace families in order. Code editors and Markdown code blocks default to the
//! first monospace family.
//!
//! ```rust,no_run
//! # use freya::prelude::*;
//! fn app() -> impl IntoElement {
//!     label().ui_monospace_font().text("0123456789")
//! }
//! ```
//!
//! ## Choosing a font
//!
//! Set the font family on an element with [`font_family`](freya_core::elements::extensions::TextStyleExt::font_family).
//! The family name must match the name of the installed font or the one you used to register it in your Freya app.
//!
//! ```rust,no_run
//! # use freya::prelude::*;
//! fn app() -> impl IntoElement {
//!     label()
//!         .font_size(24.)
//!         .font_family("Noto Sans")
//!         .text("Text using Noto Sans")
//! }
//! ```
//!
//! A font family applies to the element and its descendants unless a descendant chooses another
//! family. This makes it possible to set an application-wide family on the root element.
//!
//! ## Semantic font sizes
//!
//! The default scale uses a 16px base. Relative sizes follow the base size and fixed sizes do not.
//!
//! Buttons, inputs, menu items, selects, chips, sidebar items, button segments and floating tabs
//! use `TextRole::Control`.
//! Apply `TextRole::Content` to a container to set the body size for its descendants.
//!
//! ```rust,no_run
//! # use freya::prelude::*;
//! fn app() -> impl IntoElement {
//!     use_init_theme(|| {
//!         let mut theme = light_theme();
//!         TypographyScale {
//!             base_size: 18.,
//!             title: TypographySize::Fixed(28.),
//!             ..TypographyScale::default()
//!         }
//!         .apply_to(&mut theme.variables);
//!         theme
//!     });
//!
//!     rect()
//!         .body()
//!         .child(label().title().text("Settings"))
//!         .child("This text inherits the body size")
//!         .child(Button::new().child("Save"))
//!         .child(rect().caption().child("Supporting text"))
//! }
//! ```
//!
//! Use `Preference::Reference(TextRole::Control.key())` in a component theme's `font_size` field.
//! A per-instance override such as `Button::new().font_size(18.)` uses a fixed size.
//!
//! [`TextRoleExt`](crate::prelude::TextRoleExt) provides `title`, `subtitle`, `body`, `caption`, and
//! `overline` on text elements and containers that support inherited text styling.
//! Use `theme_font_size(role)` to pass a [`TextRole`](crate::prelude::TextRole) directly.
//! Set `font_size` after the role helper or on a child element to override the role's size.
//!
//! With `AndroidPlugin`, both themed and explicit font sizes follow Android's Font size setting.
//!
//! ## Embedding a font
//!
//! Register a font before launching the application with [`LaunchConfig::with_font`](freya_winit::config::LaunchConfig::with_font).
//! The first argument is the name that will later be passed to `font_family`. The font bytes get embedded in the executable with `include_bytes!`:
//!
//! ```rust,ignore
//! use freya::prelude::*;
//!
//! fn main() {
//!     launch(
//!         LaunchConfig::new()
//!             .with_font(
//!                 "My Font",
//!                 Bytes::from_static(include_bytes!("../assets/my-font.ttf")),
//!             )
//!             .with_default_font("My Font")
//!             .with_window(WindowConfig::new(app)),
//!     )
//! }
//! ```
//!
//! `with_default_font` makes the registered family the preferred font for elements that do not
//! specify a family. It does not replace the system fallback fonts, so text can still use fallback
//! fonts when the selected family does not contain a required glyph.
//!
//! You can register multiple font files under the same family name when the files represent
//! different styles or weights.
//!
//! ## Loading a font dynamically
//!
//! [`Platform::load_font`](freya_core::platform::Platform::load_font) registers a font after the
//! application has started. The font is made available in all windows. Loading bytes from a file
//! is useful when the font is optional or selected by the user:
//!
//! ```rust,no_run
//! # use freya::prelude::*;
//! fn load_user_font() {
//!     let font_data = match std::fs::read("./fonts/my-font.ttf") {
//!         Ok(font_data) => font_data,
//!         Err(error) => {
//!             eprintln!("Could not read font: {error}");
//!             return;
//!         }
//!     };
//!
//!     Platform::get().load_font("My Font", font_data);
//! }
//!
//! fn app() -> impl IntoElement {
//!     Button::new()
//!         .on_press(|_| load_user_font())
//!         .child("Load font")
//! }
//! ```
//!
//! After loading the font, use the registered name on an element:
//!
//! ```rust,no_run
//! # use freya::prelude::*;
//! fn app() -> impl IntoElement {
//!     label()
//!         .font_family("My Font")
//!         .text("This uses the dynamically loaded font")
//! }
//! ```
//!
//! ## Web applications
//!
//! Web applications register fonts with [`WebConfig::with_font`](freya_web::WebConfig::with_font)
//! and can set their default families with [`WebConfig::with_default_fonts`](freya_web::WebConfig::with_default_fonts):
//!
//! ```rust,ignore
//! use freya::web::{launch, WebConfig};
//!
//! launch(
//!     WebConfig::new(app)
//!         .with_font("My Font", MY_FONT)
//!         .with_default_fonts(vec!["My Font".into()]),
//! );
//! ```
//!
//! The font family name used in `font_family` must be the same name passed to `with_font`.
