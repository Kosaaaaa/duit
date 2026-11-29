use ratatui::Terminal;
use ratatui::backend::TestBackend;
use ratatui::style::{Color, Modifier};

mod browser;
mod progress;

fn render(terminal: &Terminal<TestBackend>) -> String {
    let buffer = terminal.backend().buffer();
    let (width, height) = (buffer.area.width, buffer.area.height);
    let mut screen = terminal
        .backend()
        .to_string()
        .replace(env!("CARGO_PKG_VERSION"), "[VERSION]");
    for row in 0..height {
        for column in 0..width {
            let modifier = buffer[(column, row)].modifier;
            screen.push(
                match (
                    modifier.contains(Modifier::REVERSED),
                    modifier.contains(Modifier::BOLD),
                ) {
                    (true, true) => '#',
                    (true, false) => 'R',
                    (false, true) => 'B',
                    (false, false) => '.',
                },
            );
        }
        screen.push('\n');
    }
    if buffer
        .content
        .iter()
        .any(|cell| cell.fg != Color::Reset || cell.bg != Color::Reset)
    {
        for background in [false, true] {
            for row in 0..height {
                for column in 0..width {
                    let cell = &buffer[(column, row)];
                    screen.push(color_code(if background { cell.bg } else { cell.fg }));
                }
                screen.push('\n');
            }
        }
    }
    screen
}

fn color_code(color: Color) -> char {
    match color {
        Color::Reset => '.',
        Color::Black => 'k',
        Color::Red => 'r',
        Color::Green => 'g',
        Color::Yellow => 'y',
        Color::Blue => 'b',
        Color::Magenta => 'm',
        Color::Cyan => 'c',
        Color::Gray => 'w',
        Color::DarkGray
        | Color::LightRed
        | Color::LightGreen
        | Color::LightYellow
        | Color::LightBlue
        | Color::LightMagenta
        | Color::LightCyan
        | Color::White
        | Color::Rgb(..) => '?',
        Color::Indexed(index) => match index {
            24 => 'N',
            75 => 'B',
            77 => 'V',
            117 => 'C',
            141 => 'P',
            144 => 'D',
            149 => 'I',
            173 => 'X',
            187 => 'U',
            203 => 'R',
            209 => 'Z',
            214 => 'O',
            215 => 'A',
            221 => 'H',
            222 => 'Y',
            235 => 'K',
            239 => 'S',
            244 => 'F',
            245 => 'G',
            249 => 'E',
            250 => 'Q',
            252 => 'L',
            255 => 'W',
            _ => '?',
        },
    }
}
