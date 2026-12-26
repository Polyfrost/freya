use std::{
    cell::Cell,
    fmt::Write,
    rc::Rc,
};

use freya::prelude::*;
use freya_engine::prelude::SkImage;
use freya_terminal::{
    colors::map_ansi_color,
    prelude::*,
};
use freya_testing::TestingRunner;
use rio_vt::config::colors::AnsiColor;

const FOREGROUND: Color = Color::from_rgb(240, 240, 240);
const BACKGROUND: Color = Color::from_rgb(10, 10, 10);

struct PaletteBackend;

impl TerminalBackend for PaletteBackend {
    fn start(&mut self, output: TerminalOutput) -> Result<(), TerminalError> {
        let mut text = String::new();
        for index in (40..48).chain(100..108) {
            write!(text, "\x1b[{index}m ").unwrap();
        }
        text.push_str("\x1b[0m\r\n");
        for index in 0..16 {
            write!(text, "\x1b[48;5;{index}m ").unwrap();
        }
        text.push_str(
            "\x1b[48;5;100m \x1b[48;5;255m \x1b[48;2;1;2;3m \x1b[0m\r\nM\x1b[31mM\x1b[0m\r",
        );
        output.write(text.as_bytes())
    }

    fn write(&mut self, _data: &[u8]) -> Result<(), TerminalError> {
        Ok(())
    }

    fn resize(&mut self, _rows: u16, _cols: u16) {}
}

#[test]
fn changing_palette_recolors_existing_output_and_cursor() {
    fn app() -> impl IntoElement {
        let palette = use_consume::<State<Option<Palette>>>();
        let measurements = use_consume::<Rc<Cell<(f32, f32)>>>();
        let handle = use_consume::<TerminalHandle>();
        let on_measured = move |size| measurements.set(size);
        let terminal = Terminal::new(handle)
            .font_size(28.)
            .foreground(FOREGROUND)
            .background(BACKGROUND)
            .on_measured(on_measured);

        rect().expanded().child(match *palette.read() {
            Some(palette) => terminal.palette(palette),
            None => terminal,
        })
    }

    let (mut test, (mut palette_state, measurements)) = TestingRunner::new(
        app,
        (600., 200.).into(),
        |runner| {
            let palette = runner.provide_root_context(|| State::create(None::<Palette>));
            let measurements = runner.provide_root_context(|| Rc::new(Cell::new((0_f32, 0_f32))));
            runner.provide_root_context(|| {
                TerminalHandle::new(TerminalId(1), PaletteBackend, None).unwrap()
            });
            (palette, measurements)
        },
        1.,
    );
    let palette = Palette {
        ansi: std::array::from_fn(|index| Color::from_rgb(index as u8, 100, 200)),
        cursor: Color::BLUE,
        cursor_text: Color::YELLOW,
    };
    let built_in_ansi = |index| map_ansi_color(AnsiColor::Indexed(index), FOREGROUND, BACKGROUND);

    for active_palette in [None, Some(palette)] {
        palette_state.set(active_palette);
        test.sync_and_update();
        let image = SkImage::from_encoded(test.render())
            .and_then(|image| image.make_raster_image(None, None))
            .unwrap();
        let pixels = image.peek_pixels().unwrap();
        let (char_width, line_height) = measurements.get();
        let cell_color = |column: usize, row: usize| {
            Color::from(pixels.get_color((
                ((column as f32 + 0.5) * char_width) as i32,
                ((row as f32 + 0.5) * line_height) as i32,
            )))
        };
        let contains_color = |column: usize, color: Color| {
            let left = (column as f32 * char_width).ceil() as i32;
            let right = ((column + 1) as f32 * char_width).floor() as i32;
            let top = (2. * line_height).ceil() as i32;
            let bottom = (3. * line_height).floor() as i32;
            (top..bottom).any(|row| {
                (left..right).any(|column| pixels.get_color((column, row)) == color.into())
            })
        };

        for index in 0..16 {
            let expected = active_palette
                .map_or_else(|| built_in_ansi(index as u8), |palette| palette.ansi[index]);
            assert_eq!(cell_color(index, 0), expected, "named color {index}");
            assert_eq!(cell_color(index, 1), expected, "indexed color {index}");
        }
        assert_eq!(cell_color(16, 1), Color::from_rgb(135, 135, 0));
        assert_eq!(cell_color(17, 1), Color::from_rgb(238, 238, 238));
        assert_eq!(cell_color(18, 1), Color::from_rgb(1, 2, 3));
        assert!(contains_color(
            0,
            active_palette.map_or(FOREGROUND, |palette| palette.cursor)
        ));
        assert!(contains_color(
            0,
            active_palette.map_or(BACKGROUND, |palette| palette.cursor_text)
        ));
        assert!(contains_color(
            1,
            active_palette.map_or_else(|| built_in_ansi(1), |palette| palette.ansi[1])
        ));
    }
}
