use std::borrow::Cow;
use std::iter;
use std::mem::MaybeUninit;

use ratatui::buffer::Buffer;
use ratatui::layout::Rect;
use ratatui::style::Color::Reset;
use ratatui::style::{Color, Modifier, Style as StyleAttr};
use ratatui::widgets::{Block, BorderType, Borders, Clear, Widget};
use unicode_width::UnicodeWidthChar;

use crate::util::fmt5dec;

fn is_bad_char(byte: u8) -> bool {
    matches!(byte, 0..=0x1F | 0x7F)
}

pub(crate) fn to_utf8(input: &[u8]) -> Cow<'_, str> {
    if !input.iter().copied().any(is_bad_char)
        && let Ok(valid) = str::from_utf8(input)
    {
        return Cow::Borrowed(valid);
    }
    let mut output = String::with_capacity(input.len());
    for chunk in input.utf8_chunks() {
        for character in chunk.valid().chars() {
            if let Ok(byte) = u8::try_from(character)
                && is_bad_char(byte)
            {
                push_hex_escape(&mut output, byte);
            } else {
                output.push(character);
            }
        }
        for &byte in chunk.invalid() {
            push_hex_escape(&mut output, byte);
        }
    }
    Cow::Owned(output)
}

fn push_hex_escape(output: &mut String, byte: u8) {
    const HEX_DIGITS: [char; 16] = [
        '0', '1', '2', '3', '4', '5', '6', '7', '8', '9', 'A', 'B', 'C', 'D', 'E', 'F',
    ];
    output.push_str("\\x");
    output.push(HEX_DIGITS[usize::from(byte >> 4)]);
    output.push(HEX_DIGITS[usize::from(byte & 0xf)]);
}

fn char_width(character: char) -> usize {
    character.width().unwrap_or(0)
}

pub(crate) fn shorten(input: &str, max_width: usize) -> Cow<'_, str> {
    if max_width < 4 {
        return Cow::Borrowed("...");
    }
    let mut total_width = 0;
    let mut prefix_width = 0;
    let mut prefix_end = 0;
    let mut prefix_done = false;
    for character in input.chars() {
        let width = char_width(character);
        total_width += width;
        if !prefix_done && prefix_width + width < (max_width - 1) / 2 {
            prefix_width += width;
            prefix_end += character.len_utf8();
        } else {
            prefix_done = true;
        }
    }
    if total_width <= max_width {
        return Cow::Borrowed(input);
    }

    let mut output = String::with_capacity(max_width);
    output.push_str(&input[..prefix_end]);
    output.push_str("...");
    let mut start_width = prefix_width;
    let mut start_end = prefix_end;
    for character in input[prefix_end..].chars() {
        start_width += char_width(character);
        start_end += character.len_utf8();
        if total_width - start_width <= max_width - prefix_width - 3 {
            output.push_str(&input[start_end..]);
            break;
        }
    }
    Cow::Owned(output)
}

const KB: u64 = 1000;
const MB: u64 = 1000 * KB;
const GB: u64 = 1000 * MB;
const TB: u64 = 1000 * GB;
const PB: u64 = 1000 * TB;

const KIB: u64 = 1 << 10;
const MIB: u64 = 1 << 20;
const GIB: u64 = 1 << 30;
const TIB: u64 = 1 << 40;
const PIB: u64 = 1 << 50;

const fn next_unit_threshold(unit: u64) -> u64 {
    1000 * unit - unit / 20
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct FmtSize {
    pub number: String,
    pub unit: &'static str,
    /// The style of `number`, which grows brighter with the unit: [`Style::NumSmall`] up to
    /// kilobytes, [`Style::Num`] for megabytes, and [`Style::NumLarge`] from gigabytes up.
    pub style: Style,
}

impl FmtSize {
    pub(crate) fn new(value: u64, si: bool) -> Self {
        let (unit, multiplier, divisor, style) = if si {
            if value < 1000 {
                ("  B", 10, 1, Style::NumSmall)
            } else if value < next_unit_threshold(KB) {
                (" kB", 1, 100, Style::NumSmall)
            } else if value < next_unit_threshold(MB) {
                (" MB", 1, 100_000, Style::Num)
            } else if value < next_unit_threshold(GB) {
                (" GB", 1, 100_000_000, Style::NumLarge)
            } else if value < next_unit_threshold(TB) {
                (" TB", 1, 100_000_000_000, Style::NumLarge)
            } else if value < next_unit_threshold(PB) {
                (" PB", 1, 100_000_000_000_000, Style::NumLarge)
            } else {
                (" EB", 1, 100_000_000_000_000_000, Style::NumLarge)
            }
        } else {
            if value < 1000 {
                ("   B", 10, 1, Style::NumSmall)
            } else if value < next_unit_threshold(KIB) {
                (" KiB", 10, KIB, Style::NumSmall)
            } else if value < next_unit_threshold(MIB) {
                (" MiB", 10, MIB, Style::Num)
            } else if value < next_unit_threshold(GIB) {
                (" GiB", 10, GIB, Style::NumLarge)
            } else if value < next_unit_threshold(TIB) {
                (" TiB", 10, TIB, Style::NumLarge)
            } else if value < next_unit_threshold(PIB) {
                (" PiB", 10, PIB, Style::NumLarge)
            } else {
                (" EiB", 1, (1 << 60) / 10, Style::NumLarge)
            }
        };
        Self {
            number: fmt5dec((value * multiplier).saturating_add(divisor / 2) / divisor),
            unit,
            style,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ColorScheme {
    Off,
    Dark,
    DarkBackground,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Style {
    Default,
    Bold,
    BoldHd,
    BoxTitle,
    Frame,
    Hd,
    /// The mode of the browser in the header: `[readonly]`, `[imported]`, or `[from file]`.
    ModeHd,
    Sel,
    Num,
    NumHd,
    NumSel,
    NumSmall,
    NumSmallHd,
    NumSmallSel,
    NumLarge,
    NumLargeHd,
    NumLargeSel,
    Dim,
    DimHd,
    DimSel,
    Key,
    KeyHd,
    Dir,
    DirSel,
    Flag,
    FlagSel,
    FlagExcluded,
    FlagExcludedSel,
    FlagLink,
    FlagLinkSel,
    /// A cell of the usage bar.
    Graph(Heat),
    GraphSel(Heat),
    /// The part of the scrollbar of the listing that the rows on screen do not cover.
    ScrollbarTrack,
    /// The part of the scrollbar of the listing that the rows on screen cover.
    ScrollbarThumb,
}

/// The color of a cell of the usage bar, which grows from green at its left end through yellow to
/// red at its right end, so that only the largest entries of a directory reach red.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Heat {
    Green,
    Lime,
    Yellow,
    Orange,
    Red,
}

impl Heat {
    /// The heat of the cell at `position` in a bar of `length` cells, of which each heat colors
    /// an equal share.
    pub(crate) fn of(position: u16, length: u16) -> Self {
        match u32::from(position) * 5 / u32::from(length.max(1)) {
            0 => Self::Green,
            1 => Self::Lime,
            2 => Self::Yellow,
            3 => Self::Orange,
            _ => Self::Red,
        }
    }

    const fn color(self) -> Color {
        match self {
            Self::Green => GRAPH_GREEN,
            Self::Lime => GRAPH_LIME,
            Self::Yellow => GRAPH_YELLOW,
            Self::Orange => GRAPH_ORANGE,
            Self::Red => GRAPH_RED,
        }
    }
}

/// The colors and attributes of a [`Style`] in one [`ColorScheme`]. The `off` column is that of
/// `StyleAttr` in `ui.zig` and uses no color. The `dark` and `dark_background` columns use the
/// 256-color palette (`Color::Indexed`), which needs no detection of the terminal. [`Color::Reset`]
/// is the default color of the terminal, which `dark` draws on.
///
/// The result replaces the colors and every attribute of a cell, as ncurses `attr_set` does,
/// rather than adding to them.
const fn attr(fg: Color, bg: Color, modifier: Modifier) -> StyleAttr {
    StyleAttr::new()
        .fg(fg)
        .bg(bg)
        .remove_modifier(Modifier::all())
        .add_modifier(modifier)
}

struct StyleDef {
    off: StyleAttr,
    dark: StyleAttr,
    dark_background: StyleAttr,
}

impl StyleDef {
    /// A style that draws `fg` on the background of the terminal with `dark`, and on the background
    /// of its own with `dark_background`.
    const fn on_screen(off: StyleAttr, fg: Color, modifier: Modifier) -> Self {
        Self {
            off,
            dark: attr(fg, Reset, modifier),
            dark_background: attr(fg, SCREEN, modifier),
        }
    }

    /// A style that draws `fg` on the background `bg` in both dark schemes.
    const fn on(off: StyleAttr, fg: Color, bg: Color, modifier: Modifier) -> Self {
        Self {
            off,
            dark: attr(fg, bg, modifier),
            dark_background: attr(fg, bg, modifier),
        }
    }
}

/// The background of `dark_background`.
const SCREEN: Color = Color::Indexed(235);
/// The text of `dark_background`.
const TEXT: Color = Color::Indexed(252);
/// The background of the header and the footer.
const BAR: Color = Color::Indexed(24);
/// The text of the header and the footer.
const BAR_TEXT: Color = Color::Indexed(255);
/// A label of the footer, dimmer than [`BAR_TEXT`] and than the numbers on the bars, and still
/// readable on [`BAR`].
const BAR_DIM: Color = Color::Indexed(250);
/// The background of the mode tag in the header, on which it draws [`SCREEN`].
const MODE: Color = Color::Indexed(215);
/// The background of the selected row, muted so that each column keeps its own color on it.
const SELECTED: Color = Color::Indexed(239);
const TITLE: Color = Color::Indexed(117);
const FRAME: Color = Color::Indexed(244);
const NUMBER: Color = Color::Indexed(222);
/// A size below a megabyte, dimmer than [`NUMBER`] and brighter than [`DIM`].
const NUMBER_SMALL: Color = Color::Indexed(144);
/// [`NUMBER_SMALL`] on the selected row and on the bars, lighter so that it reads on their
/// backgrounds and stays brighter than [`DIM_SELECTED`].
const NUMBER_SMALL_LIGHT: Color = Color::Indexed(187);
/// A size of a gigabyte or more.
const NUMBER_LARGE: Color = Color::Indexed(215);
/// Text that is less important than its row: an item count, a time, the `e` and `@` flags, and
/// the name of an excluded entry.
const DIM: Color = Color::Indexed(245);
/// [`DIM`] on the selected row, lighter so that it reads on its background.
const DIM_SELECTED: Color = Color::Indexed(249);
const KEY: Color = Color::Indexed(214);
const DIRECTORY: Color = Color::Indexed(75);
const FLAG: Color = Color::Indexed(203);
const FLAG_EXCLUDED: Color = Color::Indexed(173);
const FLAG_LINK: Color = Color::Indexed(141);
// The colors of `Heat`, bright enough for the background of `dark_background` and that of the
// selected row.
const GRAPH_GREEN: Color = Color::Indexed(77);
const GRAPH_LIME: Color = Color::Indexed(149);
const GRAPH_YELLOW: Color = Color::Indexed(221);
const GRAPH_ORANGE: Color = Color::Indexed(209);
const GRAPH_RED: Color = Color::Indexed(203);

impl Style {
    const fn definition(self) -> StyleDef {
        const NONE: Modifier = Modifier::empty();
        const BOLD: Modifier = Modifier::BOLD;
        const REVERSE: Modifier = Modifier::REVERSED;
        const BOLD_REVERSE: Modifier = Modifier::BOLD.union(Modifier::REVERSED);
        const PLAIN: StyleAttr = attr(Reset, Reset, NONE);
        const PLAIN_BOLD: StyleAttr = attr(Reset, Reset, BOLD);
        const PLAIN_REVERSE: StyleAttr = attr(Reset, Reset, REVERSE);
        const PLAIN_BOLD_REVERSE: StyleAttr = attr(Reset, Reset, BOLD_REVERSE);
        match self {
            Self::Default => StyleDef {
                off: PLAIN,
                dark: PLAIN,
                dark_background: attr(TEXT, SCREEN, NONE),
            },
            Self::Bold => StyleDef {
                off: PLAIN_BOLD,
                dark: PLAIN_BOLD,
                dark_background: attr(TEXT, SCREEN, BOLD),
            },
            Self::BoldHd => StyleDef::on(PLAIN_BOLD_REVERSE, BAR_TEXT, BAR, BOLD),
            Self::BoxTitle => StyleDef::on_screen(PLAIN_BOLD, TITLE, BOLD),
            Self::Frame => StyleDef::on_screen(PLAIN, FRAME, NONE),
            Self::Hd => StyleDef::on(PLAIN_REVERSE, BAR_TEXT, BAR, NONE),
            Self::ModeHd => StyleDef::on(PLAIN_REVERSE, SCREEN, MODE, BOLD),
            Self::Sel => StyleDef {
                off: PLAIN_REVERSE,
                dark: attr(Reset, SELECTED, NONE),
                dark_background: attr(TEXT, SELECTED, NONE),
            },
            Self::Num => StyleDef::on_screen(PLAIN, NUMBER, BOLD),
            Self::NumHd => StyleDef::on(PLAIN_REVERSE, NUMBER, BAR, BOLD),
            Self::NumSel => StyleDef::on(PLAIN_REVERSE, NUMBER, SELECTED, BOLD),
            Self::NumSmall => StyleDef::on_screen(PLAIN, NUMBER_SMALL, NONE),
            Self::NumSmallHd => StyleDef::on(PLAIN_REVERSE, NUMBER_SMALL_LIGHT, BAR, NONE),
            Self::NumSmallSel => StyleDef::on(PLAIN_REVERSE, NUMBER_SMALL_LIGHT, SELECTED, NONE),
            Self::NumLarge => StyleDef::on_screen(PLAIN, NUMBER_LARGE, BOLD),
            Self::NumLargeHd => StyleDef::on(PLAIN_REVERSE, NUMBER_LARGE, BAR, BOLD),
            Self::NumLargeSel => StyleDef::on(PLAIN_REVERSE, NUMBER_LARGE, SELECTED, BOLD),
            Self::Dim => StyleDef::on_screen(PLAIN, DIM, NONE),
            Self::DimHd => StyleDef::on(PLAIN_REVERSE, BAR_DIM, BAR, NONE),
            Self::DimSel => StyleDef::on(PLAIN_REVERSE, DIM_SELECTED, SELECTED, NONE),
            Self::Key => StyleDef::on_screen(PLAIN_BOLD, KEY, BOLD),
            Self::KeyHd => StyleDef::on(PLAIN_BOLD_REVERSE, KEY, BAR, BOLD),
            Self::Dir => StyleDef::on_screen(PLAIN, DIRECTORY, BOLD),
            Self::DirSel => StyleDef::on(PLAIN_REVERSE, DIRECTORY, SELECTED, BOLD),
            Self::Flag => StyleDef::on_screen(PLAIN, FLAG, NONE),
            Self::FlagSel => StyleDef::on(PLAIN_REVERSE, FLAG, SELECTED, NONE),
            Self::FlagExcluded => StyleDef::on_screen(PLAIN, FLAG_EXCLUDED, NONE),
            Self::FlagExcludedSel => StyleDef::on(PLAIN_REVERSE, FLAG_EXCLUDED, SELECTED, NONE),
            Self::FlagLink => StyleDef::on_screen(PLAIN, FLAG_LINK, NONE),
            Self::FlagLinkSel => StyleDef::on(PLAIN_REVERSE, FLAG_LINK, SELECTED, NONE),
            Self::Graph(heat) => StyleDef::on_screen(PLAIN, heat.color(), NONE),
            Self::GraphSel(heat) => StyleDef::on(PLAIN_REVERSE, heat.color(), SELECTED, NONE),
            Self::ScrollbarTrack => StyleDef::on_screen(PLAIN, FRAME, NONE),
            Self::ScrollbarThumb => StyleDef::on_screen(PLAIN, TEXT, NONE),
        }
    }
}

impl ColorScheme {
    pub(crate) const fn style(self, style: Style) -> StyleAttr {
        let definition = style.definition();
        match self {
            Self::Off => definition.off,
            Self::Dark => definition.dark,
            Self::DarkBackground => definition.dark_background,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Bg {
    Default,
    Hd,
    Sel,
}

impl Bg {
    pub(crate) const fn fg(self, style: Style) -> Style {
        match (self, style) {
            (Self::Hd, Style::Default) => Style::Hd,
            (Self::Hd, Style::Dim) => Style::DimHd,
            (Self::Hd, Style::Key) => Style::KeyHd,
            (Self::Hd, Style::Num) => Style::NumHd,
            (Self::Hd, Style::NumLarge) => Style::NumLargeHd,
            (Self::Hd, Style::NumSmall) => Style::NumSmallHd,
            (Self::Sel, Style::Default) => Style::Sel,
            (Self::Sel, Style::Num) => Style::NumSel,
            (Self::Sel, Style::NumSmall) => Style::NumSmallSel,
            (Self::Sel, Style::NumLarge) => Style::NumLargeSel,
            (Self::Sel, Style::Dim) => Style::DimSel,
            (Self::Sel, Style::Dir) => Style::DirSel,
            (Self::Sel, Style::Flag) => Style::FlagSel,
            (Self::Sel, Style::FlagExcluded) => Style::FlagExcludedSel,
            (Self::Sel, Style::FlagLink) => Style::FlagLinkSel,
            (Self::Sel, Style::Graph(heat)) => Style::GraphSel(heat),
            (Self::Default, style)
            | (
                Self::Hd,
                style @ (Style::Bold
                | Style::BoldHd
                | Style::BoxTitle
                | Style::Frame
                | Style::Hd
                | Style::Sel
                | Style::NumHd
                | Style::NumSel
                | Style::NumSmallHd
                | Style::NumSmallSel
                | Style::NumLargeHd
                | Style::NumLargeSel
                | Style::DimHd
                | Style::DimSel
                | Style::KeyHd
                | Style::ModeHd
                | Style::Dir
                | Style::DirSel
                | Style::Flag
                | Style::FlagSel
                | Style::FlagExcluded
                | Style::FlagExcludedSel
                | Style::FlagLink
                | Style::FlagLinkSel
                | Style::Graph(_)
                | Style::GraphSel(_)
                | Style::ScrollbarTrack
                | Style::ScrollbarThumb),
            )
            | (
                Self::Sel,
                style @ (Style::Bold
                | Style::BoldHd
                | Style::BoxTitle
                | Style::Frame
                | Style::Hd
                | Style::Sel
                | Style::NumHd
                | Style::NumSel
                | Style::NumSmallHd
                | Style::NumSmallSel
                | Style::NumLargeHd
                | Style::NumLargeSel
                | Style::DimHd
                | Style::DimSel
                | Style::Key
                | Style::KeyHd
                | Style::ModeHd
                | Style::DirSel
                | Style::FlagSel
                | Style::FlagExcludedSel
                | Style::FlagLinkSel
                | Style::GraphSel(_)
                | Style::ScrollbarTrack
                | Style::ScrollbarThumb),
            ) => style,
        }
    }
}

pub(crate) fn draw_text(buffer: &mut Buffer, x: u16, y: u16, text: &str, style: StyleAttr) -> u16 {
    if y >= buffer.area.bottom() {
        return x;
    }
    buffer.set_stringn(x, y, text, usize::MAX, style).0
}

pub(crate) fn draw_line(
    buffer: &mut Buffer,
    x: u16,
    y: u16,
    character: char,
    length: u16,
    style: StyleAttr,
) {
    let line: String = iter::repeat_n(character, length.into()).collect();
    draw_text(buffer, x, y, &line, style);
}

pub(crate) struct Window {
    x: u16,
    y: u16,
    scheme: ColorScheme,
}

impl Window {
    pub(crate) fn new(
        buffer: &mut Buffer,
        scheme: ColorScheme,
        height: u16,
        width: u16,
        title: &str,
    ) -> Self {
        let window = Self {
            x: (buffer.area.width / 2).saturating_sub(width / 2),
            y: (buffer.area.height / 2).saturating_sub(height / 2),
            scheme,
        };
        if width < 6 || height < 3 {
            return window;
        }
        let area = Rect::new(window.x, window.y, width, height);
        // A window larger than the screen keeps its size and position, so the edge of the screen
        // cuts off its right and bottom sides. `Block` would draw them on the edge instead.
        let mut borders = Borders::ALL;
        if area.right() > buffer.area.right() {
            borders.remove(Borders::RIGHT);
        }
        if area.bottom() > buffer.area.bottom() {
            borders.remove(Borders::BOTTOM);
        }
        let border_type = match scheme {
            ColorScheme::Off => BorderType::Plain,
            ColorScheme::Dark | ColorScheme::DarkBackground => BorderType::Rounded,
        };
        Clear.render(area, buffer);
        Block::new()
            .borders(borders)
            .border_type(border_type)
            .border_style(scheme.style(Style::Frame))
            .style(scheme.style(Style::Default))
            .render(area, buffer);
        // ncdu draws the title at the fourth column, where a title of `Block` would start at the
        // second.
        window.text(buffer, 0, 3, &format!(" {title} "), Style::BoxTitle);
        window
    }

    pub(crate) fn text(
        &self,
        buffer: &mut Buffer,
        row: u16,
        column: u16,
        text: &str,
        style: Style,
    ) -> u16 {
        let x = self.x.saturating_add(column);
        let y = self.y.saturating_add(row);
        draw_text(buffer, x, y, text, self.scheme.style(style)).saturating_sub(self.x)
    }

    pub(crate) fn size(
        &self,
        buffer: &mut Buffer,
        row: u16,
        column: u16,
        value: u64,
        si: bool,
    ) -> u16 {
        let (x, y) = (self.x.saturating_add(column), self.y.saturating_add(row));
        draw_size(buffer, x, y, value, si, self.scheme, Bg::Default).saturating_sub(self.x)
    }

    pub(crate) fn number(
        &self,
        buffer: &mut Buffer,
        row: u16,
        column: u16,
        value: u64,
        separator: &str,
    ) -> u16 {
        let (x, y) = (self.x.saturating_add(column), self.y.saturating_add(row));
        let number = format_number(value, separator);
        draw_text(buffer, x, y, &number, self.scheme.style(Style::Num)).saturating_sub(self.x)
    }

    pub(crate) fn tab(
        &self,
        buffer: &mut Buffer,
        column: u16,
        selected: bool,
        key: &str,
        label: &str,
    ) {
        let bg = if selected { Bg::Hd } else { Bg::Default };
        let x = self.text(buffer, 0, column, key, bg.fg(Style::Key));
        self.text(buffer, 0, x, &format!(":{label}"), bg.fg(Style::Default));
    }
}

pub(crate) fn draw_size(
    buffer: &mut Buffer,
    x: u16,
    y: u16,
    value: u64,
    si: bool,
    scheme: ColorScheme,
    bg: Bg,
) -> u16 {
    let size = FmtSize::new(value, si);
    let x = draw_text(buffer, x, y, &size.number, scheme.style(bg.fg(size.style)));
    draw_text(buffer, x, y, size.unit, scheme.style(bg.fg(Style::Default)))
}

pub(crate) fn format_number(value: u64, separator: &str) -> String {
    let digits = value.to_string();
    let mut output = String::with_capacity(digits.len() * (1 + separator.len()));
    for (index, digit) in digits.chars().enumerate() {
        if index != 0 && (digits.len() - index).is_multiple_of(3) {
            output.push_str(separator);
        }
        output.push(digit);
    }
    output
}

/// Format the file type and the permission bits of `mode` in 10 columns, as `ls -l` does. The
/// file types have the values of POSIX, which Linux and macOS share.
pub(crate) fn format_mode(mode: u16) -> String {
    let file_type = match mode & 0o170_000 {
        0o040_000 => 'd',
        0o100_000 => '-',
        0o120_000 => 'l',
        0o010_000 => 'p',
        0o140_000 => 's',
        0o020_000 => 'c',
        0o060_000 => 'b',
        _ => '?',
    };
    let bit = |mask: u16, set: char| if mode & mask > 0 { set } else { '-' };
    let execute = |special: u16, special_set: char, execute: u16| {
        if mode & special > 0 {
            special_set
        } else {
            bit(execute, 'x')
        }
    };
    let sticky = if file_type == 'd' { 't' } else { 'T' };
    [
        file_type,
        bit(0o400, 'r'),
        bit(0o200, 'w'),
        execute(0o4000, 's', 0o100),
        bit(0o040, 'r'),
        bit(0o020, 'w'),
        execute(0o2000, 's', 0o010),
        bit(0o004, 'r'),
        bit(0o002, 'w'),
        execute(0o1000, sticky, 0o001),
    ]
    .into_iter()
    .collect()
}

/// Format `timestamp`, in seconds since the Unix epoch, in the local time zone in 25 columns, as
/// `2024-01-01 12:00:00 +0100`. Returns `None` for a time that the C library cannot convert.
#[expect(unsafe_code, reason = "localtime_r and strftime are foreign functions")]
pub(crate) fn format_timestamp(timestamp: u64) -> Option<String> {
    let time = libc::time_t::try_from(timestamp).unwrap_or(libc::time_t::MAX);
    let mut local = MaybeUninit::<libc::tm>::uninit();
    // SAFETY: `localtime_r` reads `time` and writes to `local`, which is valid for writes. It
    // returns null when it fails, and has filled `local` otherwise.
    let local = unsafe {
        if libc::localtime_r(&raw const time, local.as_mut_ptr()).is_null() {
            return None;
        }
        local.assume_init()
    };
    let mut output = [0u8; 32];
    // SAFETY: `strftime` writes at most `output.len()` bytes to `output`, which is valid for
    // writes. The format is a NUL-terminated string, and `local` is initialized.
    let length = unsafe {
        libc::strftime(
            output.as_mut_ptr().cast(),
            output.len(),
            c"%Y-%m-%d %H:%M:%S %z".as_ptr(),
            &raw const local,
        )
    };
    (length > 0).then(|| String::from_utf8_lossy(&output[..length]).into_owned())
}

#[cfg(test)]
mod tests {
    use super::{
        FmtSize, GB, GIB, KB, KIB, MB, MIB, PB, PIB, TB, TIB, format_mode, format_number,
        next_unit_threshold, shorten, to_utf8,
    };

    #[track_caller]
    fn shorten_test(input: &str, max_width: usize, output: &str) {
        assert_eq!(shorten(input, max_width), output);
    }

    #[test]
    fn shorten_strings() {
        shorten_test("abcde", 3, "...");
        shorten_test("abcde", 5, "abcde");
        shorten_test("abcde", 4, "...e");
        shorten_test("abcdefgh", 6, "a...gh");
        shorten_test("abcdefgh", 7, "ab...gh");
        shorten_test("ＡＢＣＤＥＦＧＨ", 16, "ＡＢＣＤＥＦＧＨ");
        shorten_test("ＡＢＣＤＥＦＧＨ", 7, "Ａ...Ｈ");
        shorten_test("ＡＢＣＤＥＦＧＨ", 8, "Ａ...Ｈ");
        shorten_test("ＡＢＣＤＥＦＧＨ", 9, "Ａ...ＧＨ");
        shorten_test("ＡaＢＣＤＥＦＧＨ", 8, "Ａ...Ｈ");
        shorten_test("ＡＢＣＤＥＦＧaＨ", 8, "Ａ...aＨ");
        shorten_test("ＡＢＣＤＥＦＧＨ", 15, "ＡＢＣ...ＦＧＨ");
        shorten_test(
            "\u{2764}\u{fe0e}a\u{2764}\u{fe0e}a\u{2764}\u{fe0e}a",
            5,
            "\u{2764}\u{fe0e}...\u{fe0e}a",
        );
        shorten_test(
            "a\u{328}\u{301}a\u{328}\u{301}a\u{328}\u{301}a\u{328}\u{301}a\u{328}\u{301}a\u{328}\u{301}",
            5,
            "a\u{328}\u{301}...\u{328}\u{301}a\u{328}\u{301}",
        );
    }

    #[test]
    fn to_utf8_escapes() {
        assert_eq!(to_utf8(b"plain \xc4\x85"), "plain \u{105}");
        assert_eq!(to_utf8(b"tab\there\x7f"), "tab\\x09here\\x7F");
        assert_eq!(to_utf8(b"\xe2\x82A\xff"), "\\xE2\\x82A\\xFF");
        assert_eq!(to_utf8(b"\xed\xa0\x80"), "\\xED\\xA0\\x80");
    }

    #[track_caller]
    fn fmt_size_test(value: u64, si: bool, expected: &str) {
        let size = FmtSize::new(value, si);
        assert_eq!(format!("{}{}", size.number, size.unit), expected);
    }

    #[test]
    fn next_unit_thresholds() {
        assert_eq!(
            [KB, MB, GB, TB, PB].map(next_unit_threshold),
            [
                999_950,
                999_950_000,
                999_950_000_000,
                999_950_000_000_000,
                999_950_000_000_000_000
            ]
        );
        assert_eq!(
            [KIB, MIB, GIB, TIB, PIB].map(next_unit_threshold),
            [
                1_023_949,
                1_048_523_572,
                1_073_688_136_909,
                1_099_456_652_194_612,
                1_125_843_611_847_281_869
            ]
        );
    }

    #[test]
    fn fmt_size() {
        fmt_size_test(0, true, "  0.0  B");
        fmt_size_test(999, true, "999.0  B");
        fmt_size_test(1000, true, "  1.0 kB");
        fmt_size_test(1049, true, "  1.0 kB");
        fmt_size_test(1050, true, "  1.1 kB");
        fmt_size_test(999_899, true, "999.9 kB");
        fmt_size_test(999_949, true, "999.9 kB");
        fmt_size_test(999_950, true, "  1.0 MB");
        fmt_size_test(1_000_000, true, "  1.0 MB");
        fmt_size_test(999_850_009, true, "999.9 MB");
        fmt_size_test(999_899_999, true, "999.9 MB");
        fmt_size_test(999_900_000, true, "999.9 MB");
        fmt_size_test(999_949_999, true, "999.9 MB");
        fmt_size_test(999_950_000, true, "  1.0 GB");
        fmt_size_test(999_999_999, true, "  1.0 GB");
        fmt_size_test(u64::MAX, true, " 18.4 EB");

        fmt_size_test(0, false, "  0.0   B");
        fmt_size_test(999, false, "999.0   B");
        fmt_size_test(1000, false, "  1.0 KiB");
        fmt_size_test(1024, false, "  1.0 KiB");
        fmt_size_test(102_400, false, "100.0 KiB");
        fmt_size_test(1_023_898, false, "999.9 KiB");
        fmt_size_test(1_023_949, false, "  1.0 MiB");
        fmt_size_test(1_048_523_571, false, "999.9 MiB");
        fmt_size_test(1_048_523_572, false, "  1.0 GiB");
        fmt_size_test(1_073_688_136_908, false, "999.9 GiB");
        fmt_size_test(1_073_688_136_909, false, "  1.0 TiB");
        fmt_size_test(1_099_456_652_194_611, false, "999.9 TiB");
        fmt_size_test(1_099_456_652_194_612, false, "  1.0 PiB");
        fmt_size_test(1_125_843_611_847_281_868, false, "999.9 PiB");
        fmt_size_test(1_125_843_611_847_281_869, false, "  1.0 EiB");
        fmt_size_test(u64::MAX, false, " 16.0 EiB");
    }

    #[test]
    fn format_numbers() {
        assert_eq!(format_number(0, ","), "0");
        assert_eq!(format_number(999, ","), "999");
        assert_eq!(format_number(1000, ","), "1,000");
        assert_eq!(format_number(123_456, "."), "123.456");
        assert_eq!(format_number(1_234_567, "\u{a0}"), "1\u{a0}234\u{a0}567");
        assert_eq!(format_number(u64::MAX, ","), "18,446,744,073,709,551,615");
    }

    #[test]
    fn format_modes() {
        assert_eq!(format_mode(0o100_644), "-rw-r--r--");
        assert_eq!(format_mode(0o040_755), "drwxr-xr-x");
        assert_eq!(format_mode(0o041_777), "drwxrwxrwt");
        assert_eq!(format_mode(0o101_644), "-rw-r--r-T");
        assert_eq!(format_mode(0o106_755), "-rwsr-sr-x");
        assert_eq!(format_mode(0o106_644), "-rwsr-sr--");
        assert_eq!(format_mode(0o120_777), "lrwxrwxrwx");
        assert_eq!(format_mode(0o140_755), "srwxr-xr-x");
        assert_eq!(format_mode(0o010_600), "prw-------");
        assert_eq!(format_mode(0o020_600), "crw-------");
        assert_eq!(format_mode(0o060_600), "brw-------");
        assert_eq!(format_mode(0o000_600), "?rw-------");
    }
}
