#[cfg(test)]
use std::num::NonZeroU16;
use vt100::{Color, Parser};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TerminalColor {
    Default,
    Indexed(u8),
    Rgb(u8, u8, u8),
}

impl From<Color> for TerminalColor {
    fn from(value: Color) -> Self {
        match value {
            Color::Default => Self::Default,
            Color::Idx(index) => Self::Indexed(index),
            Color::Rgb(red, green, blue) => Self::Rgb(red, green, blue),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TerminalCell {
    pub text: String,
    pub foreground: TerminalColor,
    pub background: TerminalColor,
    pub bold: bool,
    pub dim: bool,
    pub italic: bool,
    pub underline: bool,
    pub inverse: bool,
}

impl Default for TerminalCell {
    fn default() -> Self {
        Self {
            text: " ".into(),
            foreground: TerminalColor::Default,
            background: TerminalColor::Default,
            bold: false,
            dim: false,
            italic: false,
            underline: false,
            inverse: false,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TerminalSnapshot {
    pub columns: u16,
    pub rows: u16,
    pub cursor_row: u16,
    pub cursor_column: u16,
    pub scrollback_rows: usize,
    pub scrollback_offset: usize,
    pub cells: Vec<Vec<TerminalCell>>,
}

impl TerminalSnapshot {
    pub fn plain_text(&self) -> String {
        self.cells
            .iter()
            .map(|row| {
                row.iter()
                    .map(|cell| cell.text.as_str())
                    .collect::<String>()
            })
            .collect::<Vec<_>>()
            .join("\n")
    }
}

pub fn terminal_snapshot(parser: &Parser, scrollback_offset: usize) -> TerminalSnapshot {
    let screen = parser.screen();
    let (rows, columns) = screen.size();
    let row_count = rows.get();
    let column_count = columns.get();
    let mut cells = Vec::with_capacity(usize::from(row_count));
    for row in 0..row_count {
        let mut line = Vec::with_capacity(usize::from(column_count));
        for column in 0..column_count {
            let cell = screen.cell(row, column);
            line.push(
                cell.map_or_else(TerminalCell::default, |cell| TerminalCell {
                    text: if cell.has_contents() {
                        cell.contents().to_owned()
                    } else {
                        " ".into()
                    },
                    foreground: cell.fgcolor().into(),
                    background: cell.bgcolor().into(),
                    bold: cell.bold(),
                    dim: cell.dim(),
                    italic: cell.italic(),
                    underline: cell.underline(),
                    inverse: cell.inverse(),
                }),
            );
        }
        cells.push(line);
    }
    let (cursor_row, cursor_column) = screen.cursor_position();
    TerminalSnapshot {
        columns: column_count,
        rows: row_count,
        cursor_row,
        cursor_column,
        scrollback_rows: screen.scrollback_len(),
        scrollback_offset: scrollback_offset.min(screen.scrollback_len()),
        cells,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ansi_color_unicode_cursor_and_scrollback_are_parsed() {
        let mut parser = Parser::new(NonZeroU16::new(2).unwrap(), NonZeroU16::new(12).unwrap(), 2);
        parser.process("\x1b[31mred \u{03bb}\x1b[0m\r\nsecond\r\nthird".as_bytes());
        parser.screen_mut().set_scrollback(1);
        let snapshot = terminal_snapshot(&parser, 1);
        assert_eq!(snapshot.rows, 2);
        assert_eq!(snapshot.cells[0][0].foreground, TerminalColor::Indexed(1));
        assert_eq!(snapshot.cells[0][4].text, "\u{03bb}");
        assert!(snapshot.scrollback_rows <= 2);
        assert!(snapshot.plain_text().contains("second"));
    }

    #[test]
    fn ansi_true_color_and_text_attributes_are_exposed() {
        let mut parser = Parser::new(NonZeroU16::new(2).unwrap(), NonZeroU16::new(20).unwrap(), 0);
        parser.process(b"\x1b[1;3;4;38;2;12;34;56mstyled");
        let snapshot = terminal_snapshot(&parser, 0);
        let first = &snapshot.cells[0][0];
        assert_eq!(first.foreground, TerminalColor::Rgb(12, 34, 56));
        assert!(first.bold && first.italic && first.underline);
    }
}
