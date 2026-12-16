/****************************************************************************
**
** Copyright (C) 2026 Vince Ricosti
** Contact: https://https://lotalogic.com/#contact
**
** This file is part of Clone Studio.
**
** $CS_BEGIN_LICENSE:AGPL$
** Commercial License Usage
** Licensees holding a valid commercial Clone Studio license may use this
** file in accordance with the commercial license agreement provided with
** the Software or, alternatively, in accordance with the terms contained
** in a written agreement between you and the copyright holder. For
** licensing terms and conditions see the file COMMERCIAL.md.
**
** GNU Affero General Public License Usage
** Alternatively, this file may be used under the terms of the GNU Affero
** General Public License version 3 as published by the Free Software
** Foundation and appearing in the file LICENSE included in the packaging
** of this file. Please review the following information to ensure the
** GNU Affero General Public License version 3 requirements will be met:
** https://www.gnu.org/licenses/agpl-3.0.html.
**
** SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-CloneStudio-Commercial
** $CS_END_LICENSE$
**
****************************************************************************/

//! A terminal's text screen, rebuilt from the bytes a program writes to it.
//!
//! A vendor CLI draws its sign-in menu only when attached to a terminal, and
//! draws it with cursor movements, erasures and colours. [`Screen`] is the
//! small terminal that makes text of those bytes again: a bounded grid of
//! characters, a cursor, and the subset of ECMA-48 / xterm sequences such
//! menus use. Pure: no I/O, no clock; the bytes come from [`super::pty`].
//!
//! Interpreted: printable UTF-8 (a wide character takes two columns), CR,
//! LF, BS, TAB, cursor movement (CUU, CUD, CUF, CUB, CNL, CPL, CHA, VPA,
//! CUP, HVP), erasure (ED, EL, ECH), insertion and deletion (ICH, DCH, IL,
//! DL), scrolling (at the bottom, SU, SD, RI, the DECSTBM region), cursor
//! save and restore, the alternate screen (a clear), the character
//! attributes (SGR: the sixteen named colours, the 256-colour and 24-bit
//! forms with semicolons or colons, bold, dim, italic, underline, reverse
//! video, which can mark the selected choice; kept per cell and given by
//! [`Screen::styles`]), OSC 8 hyperlinks (the `http(s)` target is kept per
//! cell), cursor visibility and the cursor-key mode. Everything else
//! (titles, mouse and paste modes, blink, strike-through, the underline's
//! own colour, unknown sequences, DCS and other strings) is consumed
//! without effect.
//!
//! The parser is written here rather than taken from a crate: the subset is
//! small, and it has to be bounded its own way (an OSC string longer than
//! [`MAX_OSC_BYTES`] is dropped whole, never cut: a cut link would be a
//! wrong link).
//!
//! A program may ask the terminal a question and wait for the answer
//! (cursor position, device attributes: several terminal libraries block
//! on them at startup). The answers are queued in [`Screen::take_replies`]
//! for the owner to write back.
//!
//! What is on the screen is the program's output, possibly an account name
//! or a one-time code: the `Debug` of these types never prints it.

use unicode_width::UnicodeWidthChar;

/// The size used when the caller has no reason for another.
pub const DEFAULT_COLS: u16 = 120;
pub const DEFAULT_ROWS: u16 = 40;
/// The largest grid: a size beyond it is clamped.
pub const MAX_COLS: u16 = 400;
pub const MAX_ROWS: u16 = 200;
/// The longest OSC string kept (a hyperlink's target); a longer one is
/// dropped.
pub const MAX_OSC_BYTES: usize = 8192;
/// The longest URL read on the screen.
const MAX_URL_CHARS: usize = 4096;
/// Hyperlink targets kept at once (those no cell shows any more are
/// forgotten first).
const MAX_LINKS: usize = 64;
/// CSI parameters kept; further ones are ignored.
const MAX_PARAMS: usize = 32;
/// Rows kept once they scrolled off the top of the screen: what the user
/// can scroll back to. Memory only, gone with the screen.
pub const MAX_HISTORY: usize = 500;
/// Answers waiting to be written back; a program that floods questions
/// gets no more than this until they are taken.
const MAX_REPLY_BYTES: usize = 512;

/// The second column of a wide character.
const WIDE_TAIL: char = '\0';

/// Characters that point at the selected line of a menu.
const MARKERS: &[char] = &[
    '>', '\u{276F}', '\u{203A}', '\u{25B6}', '\u{25B8}', '\u{279C}', '\u{2192}', '\u{00BB}',
    '\u{25CF}', '\u{25C9}',
];

/// A colour of a cell, as the program asked for it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Color {
    /// The terminal's own foreground or background.
    #[default]
    Default,
    /// One of the sixteen named colours: 0 to 7, and their bright
    /// variants 8 to 15. What they look like is the terminal's choice.
    Ansi(u8),
    /// A colour given as red, green and blue (the 24-bit form, and the
    /// 256-colour form's cube and greys, which have fixed values).
    Rgb(u8, u8, u8),
}

/// How a cell is drawn.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Style {
    pub fg: Color,
    pub bg: Color,
    pub bold: bool,
    pub dim: bool,
    pub italic: bool,
    pub underline: bool,
    /// Reverse video: the foreground and the background are exchanged.
    pub inverse: bool,
}

const PLAIN: Style = Style {
    fg: Color::Default,
    bg: Color::Default,
    bold: false,
    dim: false,
    italic: false,
    underline: false,
    inverse: false,
};

impl Style {
    /// A blank cell of this style is not empty: its background shows.
    fn paints(self) -> bool {
        self.inverse || self.bg != Color::Default
    }
}

/// `len` characters of a row drawn in one style.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StyleRun {
    pub len: u16,
    pub style: Style,
}

/// Colour `n` of the 256-colour table: the sixteen named ones, the
/// 6x6x6 cube and the 24 greys (xterm's values). `None` past 255.
fn indexed(n: u16) -> Option<Color> {
    const LEVELS: [u8; 6] = [0, 95, 135, 175, 215, 255];
    match n {
        // Below 16.
        0..=15 => Some(Color::Ansi(n as u8)),
        16..=231 => {
            let i = usize::from(n - 16);
            Some(Color::Rgb(LEVELS[i / 36], LEVELS[i / 6 % 6], LEVELS[i % 6]))
        }
        232..=255 => {
            // 8 to 238.
            let v = (8 + 10 * (n - 232)) as u8;
            Some(Color::Rgb(v, v, v))
        }
        _ => None,
    }
}

/// A colour from its red, green and blue parameters (a value over 255 is
/// taken as 255).
fn rgb(parts: &[u16]) -> Option<Color> {
    let [r, g, b] = parts else {
        return None;
    };
    let part = |v: &u16| (*v).min(255) as u8;
    Some(Color::Rgb(part(r), part(g), part(b)))
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct Cell {
    ch: char,
    style: Style,
    /// 0: no hyperlink; otherwise an index into `Screen::links`, plus one.
    link: u16,
}

const BLANK: Cell = Cell {
    ch: ' ',
    style: PLAIN,
    link: 0,
};

/// Where the cursor is, from 0.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Cursor {
    pub row: u16,
    pub col: u16,
}

/// A numbered choice read on the screen (`N. label` or `N) label`).
#[derive(Clone, PartialEq, Eq)]
pub struct MenuOption {
    pub number: u32,
    pub label: String,
    /// A marker before the number or reverse video says it is the one the
    /// cursor of the menu is on.
    pub selected: bool,
    /// The screen row it is on, from 0.
    pub row: u16,
}

impl std::fmt::Debug for MenuOption {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        // The label is the program's text: not printed.
        f.debug_struct("MenuOption")
            .field("number", &self.number)
            .field("selected", &self.selected)
            .field("row", &self.row)
            .finish_non_exhaustive()
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum State {
    Ground,
    Escape,
    /// After `ESC` and an intermediate byte (a character set choice):
    /// the next final byte ends it.
    EscapeIntermediate,
    Csi,
    Osc,
    /// `ESC` seen inside an OSC string: `\` ends the string.
    OscEscape,
    /// DCS, SOS, PM, APC: ignored up to the string terminator.
    Str,
    StrEscape,
}

#[derive(Clone, Copy)]
struct Saved {
    row: usize,
    col: usize,
    style: Style,
}

/// The screen. See the module doc.
pub struct Screen {
    cols: usize,
    rows: usize,
    grid: Vec<Vec<Cell>>,
    /// Per row: the text went on to the next row by itself (the last column
    /// was passed), so both rows are one line of the program.
    wrapped: Vec<bool>,
    /// The rows that left the top of the screen, oldest first, at most
    /// [`MAX_HISTORY`]; none while the alternate screen is shown (a full
    /// screen interface scrolls nothing a reader would look for).
    history: std::collections::VecDeque<Vec<Cell>>,
    alternate: bool,
    row: usize,
    col: usize,
    /// The last column was written: the next character goes to the next
    /// row (the cursor does not move there before, as on a VT100).
    pending_wrap: bool,
    top: usize,
    bottom: usize,
    saved: Option<Saved>,
    /// The attributes the next character is written with.
    style: Style,
    link: u16,
    links: Vec<String>,
    cursor_visible: bool,
    app_cursor_keys: bool,
    bracketed_paste: bool,

    state: State,
    /// CSI parameters: the value, and whether it is a sub-parameter (after
    /// a colon).
    params: Vec<(u16, bool)>,
    param: Option<u16>,
    param_sub: bool,
    private: u8,
    intermediate: bool,
    osc: Vec<u8>,
    osc_overflow: bool,
    utf8_need: u8,
    utf8_acc: u32,

    replies: Vec<u8>,
    changes: u64,
    /// The grid was written to during this `feed`; `shadow` is then what it
    /// was before, so that a redraw of the same text is not a change.
    dirty: bool,
    shadow: Vec<Vec<Cell>>,
}

impl std::fmt::Debug for Screen {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        // Never the content.
        f.debug_struct("Screen")
            .field("cols", &self.cols)
            .field("rows", &self.rows)
            .field("changes", &self.changes)
            .finish_non_exhaustive()
    }
}

impl Default for Screen {
    fn default() -> Self {
        Self::new(DEFAULT_COLS, DEFAULT_ROWS)
    }
}

/// A row's cells up to the last one that shows something (a character, or
/// a blank with a background), the second column of wide characters left
/// out.
fn shown(row: &[Cell]) -> Vec<Cell> {
    let end = row
        .iter()
        .rposition(|c| !c.ch.is_whitespace() || c.style.paints())
        .map_or(0, |i| i + 1);
    row[..end]
        .iter()
        .filter(|c| c.ch != WIDE_TAIL)
        .copied()
        .collect()
}

/// The runs of a row of shown cells: those of the same style are one, and
/// the plain end of the row has none.
fn runs_of(row: &[Cell]) -> Vec<StyleRun> {
    let mut runs: Vec<StyleRun> = Vec::new();
    for cell in row {
        match runs.last_mut() {
            Some(run) if run.style == cell.style => run.len += 1,
            // A row holds at most MAX_COLS cells.
            _ => runs.push(StyleRun {
                len: 1,
                style: cell.style,
            }),
        }
    }
    while runs.last().is_some_and(|run| run.style == PLAIN) {
        runs.pop();
    }
    runs
}

/// The size a screen asked for as `cols` by `rows` really gets: each
/// between 1 and [`MAX_COLS`] / [`MAX_ROWS`].
pub fn clamp_size(cols: u16, rows: u16) -> (u16, u16) {
    (cols.clamp(1, MAX_COLS), rows.clamp(1, MAX_ROWS))
}

impl Screen {
    /// Changes the size (clamped by [`clamp_size`]): what fits stays
    /// (the rows down to the cursor's when there are fewer rows), the
    /// rest is blank, the scroll region is the whole
    /// screen again. The program draws again once told. False when the
    /// size is the same.
    pub fn resize(&mut self, cols: u16, rows: u16) -> bool {
        let (cols, rows) = clamp_size(cols, rows);
        let (cols, rows) = (usize::from(cols), usize::from(rows));
        if cols == self.cols && rows == self.rows {
            return false;
        }
        // Fewer rows than the cursor's: the top rows leave, as in a
        // terminal whose window is made shorter, so that the row being
        // written (a prompt under a long text) stays on the screen.
        let above = (self.row + 1).saturating_sub(rows);
        if above > 0 {
            self.keep(0, above);
            self.grid.drain(..above);
            self.wrapped.drain(..above);
            self.row -= above;
        }
        // `shadow` is taken from the grid again at the next write.
        self.grid.resize(rows, Vec::new());
        for row in &mut self.grid {
            row.resize(cols, BLANK);
        }
        self.wrapped.resize(rows, false);
        self.cols = cols;
        self.rows = rows;
        self.row = self.row.min(rows - 1);
        self.col = self.col.min(cols - 1);
        self.pending_wrap = false;
        self.top = 0;
        self.bottom = rows - 1;
        self.saved = None;
        self.changes += 1;
        true
    }

    /// An empty screen of `cols` by `rows`, clamped by [`clamp_size`].
    pub fn new(cols: u16, rows: u16) -> Self {
        let (cols, rows) = clamp_size(cols, rows);
        let (cols, rows) = (usize::from(cols), usize::from(rows));
        Self {
            cols,
            rows,
            grid: vec![vec![BLANK; cols]; rows],
            wrapped: vec![false; rows],
            history: std::collections::VecDeque::new(),
            alternate: false,
            row: 0,
            col: 0,
            pending_wrap: false,
            top: 0,
            bottom: rows - 1,
            saved: None,
            style: PLAIN,
            link: 0,
            links: Vec::new(),
            cursor_visible: true,
            app_cursor_keys: false,
            bracketed_paste: false,
            state: State::Ground,
            params: Vec::new(),
            param: None,
            param_sub: false,
            private: 0,
            intermediate: false,
            osc: Vec::new(),
            osc_overflow: false,
            utf8_need: 0,
            utf8_acc: 0,
            replies: Vec::new(),
            changes: 0,
            dirty: false,
            shadow: Vec::new(),
        }
    }

    /// Columns and rows.
    pub fn size(&self) -> (u16, u16) {
        // Both were clamped to u16 values in `new`.
        (self.cols as u16, self.rows as u16)
    }

    /// Takes what the program wrote. A sequence cut at the end of `bytes`
    /// goes on with the next call.
    pub fn feed(&mut self, bytes: &[u8]) {
        let before = (self.row, self.col, self.cursor_visible);
        for &b in bytes {
            self.byte(b);
        }
        let redrawn = std::mem::take(&mut self.dirty) && self.grid != self.shadow;
        if redrawn || before != (self.row, self.col, self.cursor_visible) {
            self.changes += 1;
        }
    }

    /// The rows as text: trailing spaces removed (those drawn with a
    /// background stay: they show), and the blank rows at the bottom.
    pub fn lines(&self) -> Vec<String> {
        self.shown_rows()
            .iter()
            .map(|row| row.iter().map(|c| c.ch).collect())
            .collect()
    }

    /// How each row of [`Self::lines`] is drawn: one list of runs per row,
    /// in order, their lengths counted in characters of that row. Runs of
    /// the same style are one, and the plain end of a row has no run (a
    /// row without any attribute has none at all).
    pub fn styles(&self) -> Vec<Vec<StyleRun>> {
        self.shown_rows().iter().map(|row| runs_of(row)).collect()
    }

    /// The rows that scrolled off the top of the screen, oldest first, at
    /// most [`MAX_HISTORY`]: their text and how each is drawn, as
    /// [`Self::lines`] and [`Self::styles`] give the screen's.
    pub fn history(&self) -> (Vec<String>, Vec<Vec<StyleRun>>) {
        let lines = self
            .history
            .iter()
            .map(|row| row.iter().map(|c| c.ch).collect())
            .collect();
        let styles = self.history.iter().map(|row| runs_of(row)).collect();
        (lines, styles)
    }

    /// Rows `from..from + n` are about to leave the top of the screen:
    /// kept as history, the oldest dropped past the bound.
    fn keep(&mut self, from: usize, n: usize) {
        if self.alternate {
            return;
        }
        for r in from..(from + n).min(self.grid.len()) {
            if self.history.len() == MAX_HISTORY {
                self.history.pop_front();
            }
            self.history.push_back(shown(&self.grid[r]));
        }
    }

    /// The cells [`Self::lines`] and [`Self::styles`] are made of: each
    /// row up to its last cell that shows something (a character, or a
    /// blank with a background), the second column of wide characters left
    /// out; the empty rows at the bottom removed.
    fn shown_rows(&self) -> Vec<Vec<Cell>> {
        let mut rows: Vec<Vec<Cell>> = self.grid.iter().map(|row| shown(row)).collect();
        while rows.last().is_some_and(Vec::is_empty) {
            rows.pop();
        }
        rows
    }

    pub fn cursor(&self) -> Cursor {
        // Both are below the clamped size.
        Cursor {
            row: self.row as u16,
            col: self.col as u16,
        }
    }

    /// Whether the program shows the cursor (it hides it while a menu is
    /// up, and shows it where text is expected).
    pub fn cursor_visible(&self) -> bool {
        self.cursor_visible
    }

    /// The program asked for the arrow keys in their application form
    /// (`ESC O A` rather than `ESC [ A`).
    pub fn app_cursor_keys(&self) -> bool {
        self.app_cursor_keys
    }

    /// The program asked for pasted text to be bracketed.
    pub fn bracketed_paste(&self) -> bool {
        self.bracketed_paste
    }

    /// Counts the calls to [`Self::feed`] that left a different character
    /// somewhere or moved the cursor: equal counts mean an identical
    /// screen, and a program that redraws the same text does not count.
    pub fn changes(&self) -> u64 {
        self.changes
    }

    /// The answers to the program's questions since the last call (cursor
    /// position, device attributes), to be written to its input.
    pub fn take_replies(&mut self) -> Vec<u8> {
        std::mem::take(&mut self.replies)
    }

    /// The numbered choices on the screen, top to bottom. A line counts
    /// when, after its indentation, a frame character or a marker, it reads
    /// `N. label` or `N) label` (up to three digits). Which lines form one
    /// menu, and what a choice means, is the caller's to say.
    pub fn options(&self) -> Vec<MenuOption> {
        (0..self.rows).filter_map(|r| self.option_at(r)).collect()
    }

    /// The `http(s)` URLs on the screen, in reading order and without
    /// repeats: those written as text (one that reaches the last column
    /// goes on with the next row), then the targets of the OSC 8
    /// hyperlinks some cell still shows.
    pub fn urls(&self) -> Vec<String> {
        let rows: Vec<Vec<char>> = (0..self.rows)
            .map(|r| self.row_chars(r).into_iter().map(|(c, _)| c).collect())
            .collect();
        let mut out: Vec<String> = Vec::new();
        let (mut r, mut i) = (0, 0);
        while r < rows.len() {
            if i >= rows[r].len() {
                r += 1;
                i = 0;
                continue;
            }
            let Some(scheme) = scheme_at(&rows[r], i) else {
                i += 1;
                continue;
            };
            let mut url: String = rows[r][i..i + scheme].iter().collect();
            i += scheme;
            loop {
                let chars = &rows[r];
                while i < chars.len() && is_url_char(chars[i]) && url.len() < MAX_URL_CHARS {
                    url.push(chars[i]);
                    i += 1;
                }
                // It goes on with the next row only when it ran to the last
                // column (URL characters take one column each, so the end
                // of the row's characters is the last column): wrapped by
                // the terminal, or cut there by the program.
                let goes_on = i == chars.len()
                    && rows
                        .get(r + 1)
                        .and_then(|next| next.first())
                        .is_some_and(|c| is_url_char(*c));
                if !goes_on {
                    break;
                }
                r += 1;
                i = 0;
            }
            let url = trim_url(&url);
            if url.len() > scheme && !out.iter().any(|u| u == url) {
                out.push(url.to_string());
            }
        }
        for cell in self.grid.iter().flatten() {
            if let Some(target) = self.link_target(cell.link)
                && !out.iter().any(|u| u == target)
            {
                out.push(target.to_string());
            }
        }
        out
    }

    fn link_target(&self, id: u16) -> Option<&str> {
        id.checked_sub(1)
            .and_then(|i| self.links.get(usize::from(i)))
            .map(String::as_str)
    }

    /// The characters of row `r` with their reverse-video flag, the second
    /// column of wide characters left out.
    fn row_chars(&self, r: usize) -> Vec<(char, bool)> {
        self.grid[r]
            .iter()
            .filter(|c| c.ch != WIDE_TAIL)
            .map(|c| (c.ch, c.style.inverse))
            .collect()
    }

    fn option_at(&self, r: usize) -> Option<MenuOption> {
        let chars = self.row_chars(r);
        let end = chars
            .iter()
            .rposition(|(c, _)| !c.is_whitespace() && !is_frame(*c))?
            + 1;
        let chars = &chars[..end];
        let mut i = 0;
        while i < chars.len() && (chars[i].0.is_whitespace() || is_frame(chars[i].0)) {
            i += 1;
        }
        let mut marked = false;
        if i < chars.len() && MARKERS.contains(&chars[i].0) {
            marked = true;
            i += 1;
            while i < chars.len() && chars[i].0.is_whitespace() {
                i += 1;
            }
        }
        let digits_at = i;
        let mut number: u32 = 0;
        while i < chars.len() && i - digits_at < 3 {
            let Some(d) = chars[i].0.to_digit(10) else {
                break;
            };
            number = number * 10 + d;
            i += 1;
        }
        if i == digits_at || i + 1 >= chars.len() {
            return None;
        }
        if !matches!(chars[i].0, '.' | ')') || !chars[i + 1].0.is_whitespace() {
            return None;
        }
        let label: String = chars[i + 1..].iter().map(|(c, _)| *c).collect();
        let label = label.trim();
        if label.is_empty() {
            return None;
        }
        Some(MenuOption {
            number,
            label: label.to_string(),
            selected: marked || chars[digits_at].1,
            // Below the clamped number of rows.
            row: r as u16,
        })
    }

    // ---- the parser ----

    fn byte(&mut self, b: u8) {
        match self.state {
            State::Ground => self.ground(b),
            State::Escape => self.escape(b),
            State::EscapeIntermediate => match b {
                0x1B => self.state = State::Escape,
                0x18 | 0x1A => self.state = State::Ground,
                0x20..=0x2F => {}
                _ => self.state = State::Ground,
            },
            State::Csi => self.csi(b),
            State::Osc => match b {
                0x07 => self.osc_end(),
                0x1B => self.state = State::OscEscape,
                0x18 | 0x1A => self.state = State::Ground,
                _ => {
                    if self.osc.len() < MAX_OSC_BYTES {
                        self.osc.push(b);
                    } else {
                        self.osc_overflow = true;
                    }
                }
            },
            State::OscEscape => {
                if b == b'\\' {
                    self.osc_end();
                } else {
                    // Not a terminator: the string is abandoned and the
                    // byte read as what follows an ESC.
                    self.state = State::Escape;
                    self.escape(b);
                }
            }
            State::Str => match b {
                0x1B => self.state = State::StrEscape,
                0x18 | 0x1A => self.state = State::Ground,
                _ => {}
            },
            State::StrEscape => {
                if b == b'\\' {
                    self.state = State::Ground;
                } else {
                    self.state = State::Escape;
                    self.escape(b);
                }
            }
        }
    }

    fn ground(&mut self, b: u8) {
        if self.utf8_need > 0 {
            if b & 0xC0 == 0x80 {
                self.utf8_acc = (self.utf8_acc << 6) | u32::from(b & 0x3F);
                self.utf8_need -= 1;
                if self.utf8_need == 0 {
                    let ch = char::from_u32(self.utf8_acc).unwrap_or(char::REPLACEMENT_CHARACTER);
                    self.print(ch);
                }
                return;
            }
            // A character cut short: shown as such, and this byte is read
            // on its own.
            self.utf8_need = 0;
            self.print(char::REPLACEMENT_CHARACTER);
        }
        match b {
            0x00..=0x1F | 0x7F => self.control(b),
            0x20..=0x7E => self.print(char::from(b)),
            0xC2..=0xDF => {
                self.utf8_need = 1;
                self.utf8_acc = u32::from(b & 0x1F);
            }
            0xE0..=0xEF => {
                self.utf8_need = 2;
                self.utf8_acc = u32::from(b & 0x0F);
            }
            0xF0..=0xF4 => {
                self.utf8_need = 3;
                self.utf8_acc = u32::from(b & 0x07);
            }
            _ => self.print(char::REPLACEMENT_CHARACTER),
        }
    }

    /// A C0 control, in the text or inside a sequence.
    fn control(&mut self, b: u8) {
        match b {
            0x08 => {
                self.col = self.col.saturating_sub(1);
                self.pending_wrap = false;
            }
            0x09 => {
                self.col = ((self.col / 8 + 1) * 8).min(self.cols - 1);
                self.pending_wrap = false;
            }
            0x0A..=0x0C => self.index(),
            0x0D => {
                self.col = 0;
                self.pending_wrap = false;
            }
            0x1B => {
                self.state = State::Escape;
            }
            _ => {}
        }
    }

    fn escape(&mut self, b: u8) {
        self.state = State::Ground;
        match b {
            b'[' => {
                self.params.clear();
                self.param = None;
                self.param_sub = false;
                self.private = 0;
                self.intermediate = false;
                self.state = State::Csi;
            }
            b']' => {
                self.osc.clear();
                self.osc_overflow = false;
                self.state = State::Osc;
            }
            b'P' | b'X' | b'^' | b'_' => self.state = State::Str,
            0x20..=0x2F => self.state = State::EscapeIntermediate,
            0x1B => self.state = State::Escape,
            b'7' => self.save_cursor(),
            b'8' => self.restore_cursor(),
            b'D' => self.index(),
            b'E' => {
                self.col = 0;
                self.index();
            }
            b'M' => self.reverse_index(),
            b'c' => self.reset(),
            0x00..=0x1A | 0x1C..=0x1F => {
                self.control(b);
                // A control inside an escape sequence does not end it.
                if !matches!(b, 0x18 | 0x1A) {
                    self.state = State::Escape;
                }
            }
            _ => {}
        }
    }

    fn csi(&mut self, b: u8) {
        match b {
            b'0'..=b'9' => {
                let d = u16::from(b - b'0');
                self.param = Some(self.param.unwrap_or(0).saturating_mul(10).saturating_add(d));
            }
            b';' | b':' => {
                self.push_param();
                self.param_sub = b == b':';
            }
            0x3C..=0x3F => self.private = b,
            0x20..=0x2F => self.intermediate = true,
            0x40..=0x7E => {
                self.push_param();
                self.state = State::Ground;
                if !self.intermediate {
                    self.csi_dispatch(b);
                }
            }
            0x1B => self.state = State::Escape,
            0x18 | 0x1A => self.state = State::Ground,
            0x00..=0x1F => self.control(b),
            _ => {}
        }
    }

    fn push_param(&mut self) {
        if self.params.len() < MAX_PARAMS {
            self.params.push((self.param.unwrap_or(0), self.param_sub));
        }
        self.param = None;
        self.param_sub = false;
    }

    /// Parameter `i`, `default` when absent or zero.
    fn arg(&self, i: usize, default: usize) -> usize {
        match self.params.get(i) {
            Some((0, _)) | None => default,
            Some((v, _)) => usize::from(*v),
        }
    }

    fn csi_dispatch(&mut self, last: u8) {
        if self.private != 0 {
            if self.private == b'?' && matches!(last, b'h' | b'l') {
                let on = last == b'h';
                let modes: Vec<u16> = self.params.iter().map(|(v, _)| *v).collect();
                for mode in modes {
                    self.private_mode(mode, on);
                }
            }
            return;
        }
        let n = self.arg(0, 1);
        match last {
            b'A' => self.move_to(self.row.saturating_sub(n), self.col),
            b'B' | b'e' => self.move_to(self.row.saturating_add(n), self.col),
            b'C' | b'a' => self.move_to(self.row, self.col.saturating_add(n)),
            b'D' => self.move_to(self.row, self.col.saturating_sub(n)),
            b'E' => self.move_to(self.row.saturating_add(n), 0),
            b'F' => self.move_to(self.row.saturating_sub(n), 0),
            b'G' | b'`' => self.move_to(self.row, n - 1),
            b'd' => self.move_to(n - 1, self.col),
            b'H' | b'f' => self.move_to(n - 1, self.arg(1, 1) - 1),
            b'J' => self.erase_display(self.arg(0, 0)),
            b'K' => self.erase_line(self.arg(0, 0)),
            b'L' => self.insert_lines(n),
            b'M' => self.delete_lines(n),
            b'@' => {
                let n = n.min(self.cols - self.col);
                let (r, c) = (self.row, self.col);
                self.touch();
                self.grid[r][c..].rotate_right(n);
                self.grid[r][c..c + n].fill(BLANK);
            }
            b'P' => {
                let n = n.min(self.cols - self.col);
                let (r, c, cols) = (self.row, self.col, self.cols);
                self.touch();
                self.grid[r][c..].rotate_left(n);
                self.grid[r][cols - n..].fill(BLANK);
            }
            b'X' => {
                let end = self.col.saturating_add(n).min(self.cols);
                for c in self.col..end {
                    self.set(self.row, c, BLANK);
                }
            }
            b'S' => self.scroll_up(self.top, self.bottom, n),
            b'T' => self.scroll_down(self.top, self.bottom, n),
            b'm' => self.sgr(),
            b'r' => {
                let top = self.arg(0, 1) - 1;
                let bottom = self.arg(1, self.rows).min(self.rows) - 1;
                if top < bottom {
                    self.top = top;
                    self.bottom = bottom;
                } else {
                    self.top = 0;
                    self.bottom = self.rows - 1;
                }
                self.move_to(0, 0);
            }
            b's' => self.save_cursor(),
            b'u' => self.restore_cursor(),
            b'n' => match self.arg(0, 0) {
                5 => self.reply(b"\x1b[0n"),
                6 => {
                    let answer = format!("\x1b[{};{}R", self.row + 1, self.col + 1);
                    self.reply(answer.as_bytes());
                }
                _ => {}
            },
            // Primary device attributes: a VT100 with the advanced video
            // option, the plainest answer terminals give. Libraries send
            // this question last and wait for its answer to know the
            // earlier ones will get none.
            b'c' if self.arg(0, 0) == 0 => self.reply(b"\x1b[?1;2c"),
            _ => {}
        }
    }

    fn private_mode(&mut self, mode: u16, on: bool) {
        match mode {
            1 => self.app_cursor_keys = on,
            25 => self.cursor_visible = on,
            2004 => self.bracketed_paste = on,
            // The alternate screen is not kept apart: entering or leaving
            // it clears, which is what a reader of the text needs.
            47 | 1047 | 1049 => {
                if on && mode == 1049 {
                    self.save_cursor();
                }
                self.alternate = on;
                self.erase_display(2);
                self.top = 0;
                self.bottom = self.rows - 1;
                if on {
                    self.move_to(0, 0);
                } else if mode == 1049 {
                    self.restore_cursor();
                }
            }
            _ => {}
        }
    }

    fn sgr(&mut self) {
        if self.params.is_empty() {
            self.style = PLAIN;
            return;
        }
        let mut i = 0;
        while i < self.params.len() {
            let (v, sub) = self.params[i];
            i += 1;
            if sub {
                continue;
            }
            // What follows this parameter after colons belongs to it.
            let subs: Vec<u16> = self.params[i..]
                .iter()
                .take_while(|(_, sub)| *sub)
                .map(|(v, _)| *v)
                .collect();
            let style = &mut self.style;
            match v {
                0 => *style = PLAIN,
                1 => style.bold = true,
                2 => style.dim = true,
                3 => style.italic = true,
                // `4:0` is "no underline"; the other kinds are an underline.
                4 => style.underline = subs.first() != Some(&0),
                7 => style.inverse = true,
                21 => style.underline = true,
                22 => {
                    style.bold = false;
                    style.dim = false;
                }
                23 => style.italic = false,
                24 => style.underline = false,
                27 => style.inverse = false,
                // The ranges make every value below 16.
                30..=37 => style.fg = Color::Ansi((v - 30) as u8),
                39 => style.fg = Color::Default,
                40..=47 => style.bg = Color::Ansi((v - 40) as u8),
                49 => style.bg = Color::Default,
                90..=97 => style.fg = Color::Ansi((v - 90 + 8) as u8),
                100..=107 => style.bg = Color::Ansi((v - 100 + 8) as u8),
                // An extended colour: `5;n` or `2;r;g;b` in the following
                // parameters (they are not attributes), or after colons
                // (`5:n`, `2:r:g:b`, `2:<colour space>:r:g:b`). 58 is the
                // underline's colour: read, not kept.
                38 | 48 | 58 => {
                    let colour = if subs.is_empty() {
                        let at = |k: usize| self.params.get(i + k).map(|(v, _)| *v);
                        match self.params.get(i) {
                            Some((5, false)) => {
                                let c = at(1).and_then(indexed);
                                i += 2;
                                c
                            }
                            Some((2, false)) => {
                                let c = match (at(1), at(2), at(3)) {
                                    (Some(r), Some(g), Some(b)) => rgb(&[r, g, b]),
                                    _ => None,
                                };
                                i += 4;
                                c
                            }
                            _ => None,
                        }
                    } else {
                        match subs.as_slice() {
                            [5, n] => indexed(*n),
                            [2, parts @ ..] if parts.len() == 3 => rgb(parts),
                            [2, _, parts @ ..] if parts.len() == 3 => rgb(parts),
                            _ => None,
                        }
                    };
                    match (v, colour) {
                        (38, Some(c)) => self.style.fg = c,
                        (48, Some(c)) => self.style.bg = c,
                        _ => {}
                    }
                }
                _ => {}
            }
        }
    }

    fn osc_end(&mut self) {
        self.state = State::Ground;
        if self.osc_overflow {
            return;
        }
        let osc = std::mem::take(&mut self.osc);
        // OSC 8 ; params ; URI. An empty URI ends the link.
        let Some(rest) = osc.strip_prefix(b"8;") else {
            return;
        };
        let uri = match rest.iter().position(|b| *b == b';') {
            Some(i) => &rest[i + 1..],
            None => return,
        };
        self.link = match std::str::from_utf8(uri) {
            Ok(u) if is_http(u) && u.chars().all(is_url_char) => self.intern(u),
            _ => 0,
        };
    }

    /// The id of `target` in the table, added if there is room.
    fn intern(&mut self, target: &str) -> u16 {
        if let Some(i) = self.links.iter().position(|l| l == target) {
            // Below MAX_LINKS.
            return i as u16 + 1;
        }
        if self.links.len() >= MAX_LINKS {
            self.forget_unused_links();
        }
        if self.links.len() >= MAX_LINKS {
            return 0;
        }
        self.links.push(target.to_string());
        self.links.len() as u16
    }

    /// Drops the targets no cell shows and renumbers the others.
    fn forget_unused_links(&mut self) {
        let mut used = vec![false; self.links.len()];
        for cell in self.grid.iter().flatten() {
            if let Some(i) = cell.link.checked_sub(1) {
                used[usize::from(i)] = true;
            }
        }
        let mut renumbered = vec![0u16; self.links.len()];
        let mut kept = Vec::new();
        for (i, target) in std::mem::take(&mut self.links).into_iter().enumerate() {
            if used[i] {
                kept.push(target);
                renumbered[i] = kept.len() as u16;
            }
        }
        self.links = kept;
        for cell in self.grid.iter_mut().flatten() {
            if let Some(i) = cell.link.checked_sub(1) {
                cell.link = renumbered[usize::from(i)];
            }
        }
        self.link = 0;
    }

    fn reply(&mut self, bytes: &[u8]) {
        if self.replies.len() + bytes.len() <= MAX_REPLY_BYTES {
            self.replies.extend_from_slice(bytes);
        }
    }

    // ---- the grid ----

    /// Before the first write of a `feed`: keeps what the grid was.
    fn touch(&mut self) {
        if !self.dirty {
            self.shadow.clone_from(&self.grid);
            self.dirty = true;
        }
    }

    fn set(&mut self, r: usize, c: usize, cell: Cell) {
        if self.grid[r][c] != cell {
            self.touch();
            self.grid[r][c] = cell;
        }
    }

    fn move_to(&mut self, row: usize, col: usize) {
        self.row = row.min(self.rows - 1);
        self.col = col.min(self.cols - 1);
        self.pending_wrap = false;
    }

    /// Before a cell is overwritten: the other half of a wide character it
    /// belongs to is blanked, so no half character stays.
    fn split_wide(&mut self, r: usize, c: usize) {
        if self.grid[r][c].ch == WIDE_TAIL && c > 0 {
            self.set(r, c - 1, BLANK);
        } else if c + 1 < self.cols && self.grid[r][c + 1].ch == WIDE_TAIL {
            self.set(r, c + 1, BLANK);
        }
    }

    fn print(&mut self, ch: char) {
        // Combining marks and other zero-width characters are left out: a
        // cell holds one character.
        let width = match ch.width() {
            Some(w @ 1..=2) => w.min(self.cols),
            _ => return,
        };
        if self.pending_wrap || self.col + width > self.cols {
            self.wrapped[self.row] = true;
            self.col = 0;
            self.index();
        }
        let (r, c) = (self.row, self.col);
        self.split_wide(r, c);
        let cell = Cell {
            ch,
            style: self.style,
            link: self.link,
        };
        self.set(r, c, cell);
        if width == 2 {
            self.split_wide(r, c + 1);
            self.set(
                r,
                c + 1,
                Cell {
                    ch: WIDE_TAIL,
                    ..cell
                },
            );
        }
        if c + width >= self.cols {
            self.col = self.cols - 1;
            self.pending_wrap = true;
        } else {
            self.col = c + width;
        }
    }

    /// Down one row, scrolling the region when at its bottom.
    fn index(&mut self) {
        self.pending_wrap = false;
        if self.row == self.bottom {
            // A line feed at the bottom of a region that starts at the
            // top row: that row leaves the screen for the history.
            if self.top == 0 {
                self.keep(0, 1);
            }
            self.scroll_up(self.top, self.bottom, 1);
        } else if self.row + 1 < self.rows {
            self.row += 1;
        }
    }

    fn reverse_index(&mut self) {
        self.pending_wrap = false;
        if self.row == self.top {
            self.scroll_down(self.top, self.bottom, 1);
        } else {
            self.row = self.row.saturating_sub(1);
        }
    }

    fn blank_row(&mut self, r: usize) {
        self.grid[r].fill(BLANK);
        self.wrapped[r] = false;
    }

    fn scroll_up(&mut self, top: usize, bottom: usize, n: usize) {
        let n = n.min(bottom + 1 - top);
        self.touch();
        self.grid[top..=bottom].rotate_left(n);
        self.wrapped[top..=bottom].rotate_left(n);
        for r in bottom + 1 - n..=bottom {
            self.blank_row(r);
        }
    }

    fn scroll_down(&mut self, top: usize, bottom: usize, n: usize) {
        let n = n.min(bottom + 1 - top);
        self.touch();
        self.grid[top..=bottom].rotate_right(n);
        self.wrapped[top..=bottom].rotate_right(n);
        for r in top..top + n {
            self.blank_row(r);
        }
    }

    fn insert_lines(&mut self, n: usize) {
        if (self.top..=self.bottom).contains(&self.row) {
            self.scroll_down(self.row, self.bottom, n);
            self.col = 0;
            self.pending_wrap = false;
        }
    }

    fn delete_lines(&mut self, n: usize) {
        if (self.top..=self.bottom).contains(&self.row) {
            self.scroll_up(self.row, self.bottom, n);
            self.col = 0;
            self.pending_wrap = false;
        }
    }

    /// Erased cells take the background in use, as on xterm (a program
    /// paints a bar by setting a background and erasing the line).
    fn erase_cells(&mut self, r: usize, from: usize, to: usize) {
        let blank = Cell {
            style: Style {
                bg: self.style.bg,
                ..PLAIN
            },
            ..BLANK
        };
        for c in from..to {
            self.set(r, c, blank);
        }
    }

    fn erase_line(&mut self, mode: usize) {
        let (r, c) = (self.row, self.col);
        match mode {
            0 => {
                self.erase_cells(r, c, self.cols);
                self.wrapped[r] = false;
            }
            1 => self.erase_cells(r, 0, c + 1),
            2 => {
                self.erase_cells(r, 0, self.cols);
                self.wrapped[r] = false;
            }
            _ => {}
        }
        self.pending_wrap = false;
    }

    fn erase_display(&mut self, mode: usize) {
        let (row, cols, rows) = (self.row, self.cols, self.rows);
        match mode {
            0 => {
                self.erase_line(0);
                for r in row + 1..rows {
                    self.erase_cells(r, 0, cols);
                    self.wrapped[r] = false;
                }
            }
            1 => {
                self.erase_line(1);
                for r in 0..row {
                    self.erase_cells(r, 0, cols);
                    self.wrapped[r] = false;
                }
            }
            2 | 3 => {
                // 3 erases what scrolled off too.
                if mode == 3 {
                    self.history.clear();
                }
                for r in 0..rows {
                    self.erase_cells(r, 0, cols);
                    self.wrapped[r] = false;
                }
            }
            _ => {}
        }
        self.pending_wrap = false;
    }

    fn save_cursor(&mut self) {
        self.saved = Some(Saved {
            row: self.row,
            col: self.col,
            style: self.style,
        });
    }

    fn restore_cursor(&mut self) {
        match self.saved {
            Some(s) => {
                self.move_to(s.row, s.col);
                self.style = s.style;
            }
            None => self.move_to(0, 0),
        }
    }

    /// RIS: everything back to the start, the change count kept.
    fn reset(&mut self) {
        // Below the clamped sizes.
        self.touch();
        let mut fresh = Screen::new(self.cols as u16, self.rows as u16);
        fresh.changes = self.changes;
        fresh.replies = std::mem::take(&mut self.replies);
        fresh.shadow = std::mem::take(&mut self.shadow);
        fresh.dirty = true;
        *self = fresh;
    }
}

/// A character of a frame drawn around a menu.
fn is_frame(c: char) -> bool {
    c == '|' || ('\u{2500}'..='\u{257F}').contains(&c)
}

fn is_http(s: &str) -> bool {
    let lower = |n: usize| s.get(..n).map(str::to_ascii_lowercase);
    lower(7).as_deref() == Some("http://") || lower(8).as_deref() == Some("https://")
}

/// The length of `http://` or `https://` at `i`, when a URL starts there
/// (not inside a word).
fn scheme_at(chars: &[char], i: usize) -> Option<usize> {
    if i > 0 && chars[i - 1].is_alphanumeric() {
        return None;
    }
    ["https://", "http://"].iter().find_map(|scheme| {
        let n = scheme.len();
        let here = chars.get(i..i + n)?;
        here.iter()
            .zip(scheme.chars())
            .all(|(a, b)| a.eq_ignore_ascii_case(&b))
            .then_some(n)
    })
}

/// A character a URL may hold as written on a terminal: printable ASCII
/// without the delimiters that never appear unescaped.
fn is_url_char(c: char) -> bool {
    c.is_ascii_graphic() && !matches!(c, '"' | '<' | '>' | '\\' | '^' | '`' | '{' | '|' | '}')
}

/// Without the punctuation of the sentence around it: a final full stop or
/// comma, a closing bracket that nothing opened.
fn trim_url(url: &str) -> &str {
    let mut url = url;
    loop {
        let Some(last) = url.chars().last() else {
            return url;
        };
        let unopened = |open: char, close: char| {
            last == close && url.matches(close).count() > url.matches(open).count()
        };
        if matches!(last, '.' | ',' | ';' | ':' | '!' | '?' | '\'')
            || unopened('(', ')')
            || unopened('[', ']')
        {
            url = &url[..url.len() - last.len_utf8()];
        } else {
            return url;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn screen(cols: u16, rows: u16, bytes: &[u8]) -> Screen {
        let mut s = Screen::new(cols, rows);
        s.feed(bytes);
        s
    }

    /// A menu as a terminal library draws it: cursor hidden, absolute
    /// positions, colours, the selected line with a marker.
    fn menu(selected: usize) -> Vec<u8> {
        let labels = ["First method", "Second method", "Third method"];
        let mut out = String::from("\x1b[?25l\x1b[2J\x1b[H");
        out.push_str("\x1b[1mWelcome to Example CLI.\x1b[22m You are currently not signed in.");
        out.push_str("\x1b[3;1H\x1b[38;5;245mSelect login method:\x1b[0m");
        for (i, label) in labels.iter().enumerate() {
            out.push_str(&format!("\x1b[{};1H\x1b[2K", 4 + i));
            if i == selected {
                out.push_str(&format!(
                    "\x1b[38;2;10;200;90m\u{276F} {}. {label}\x1b[39m",
                    i + 1
                ));
            } else {
                out.push_str(&format!("  {}. {label}", i + 1));
            }
        }
        out.push_str("\x1b[8;3H\u{2191}/\u{2193} Navigate \u{00B7} enter Select");
        out.into_bytes()
    }

    #[test]
    fn a_menu_drawn_with_cursor_moves_and_colours_reads_as_text() {
        let s = screen(80, 24, &menu(0));
        assert_eq!(
            s.lines(),
            vec![
                "Welcome to Example CLI. You are currently not signed in.",
                "",
                "Select login method:",
                "\u{276F} 1. First method",
                "  2. Second method",
                "  3. Third method",
                "",
                "  \u{2191}/\u{2193} Navigate \u{00B7} enter Select",
            ]
        );
        assert!(!s.cursor_visible());
        let options = s.options();
        assert_eq!(options.len(), 3);
        assert_eq!(
            options
                .iter()
                .map(|o| (o.number, o.label.as_str(), o.selected, o.row))
                .collect::<Vec<_>>(),
            vec![
                (1, "First method", true, 3),
                (2, "Second method", false, 4),
                (3, "Third method", false, 5),
            ]
        );
    }

    #[test]
    fn a_redraw_moves_the_selection_and_an_identical_one_changes_nothing() {
        let mut s = screen(80, 24, &menu(0));
        let first = s.changes();
        s.feed(&menu(0)[b"\x1b[?25l\x1b[2J".len()..]);
        assert_eq!(s.changes(), first, "the same drawing is not a change");
        // Only the two lines that differ are redrawn, relative to the
        // cursor (it is on row 8 after the first drawing).
        s.feed(b"\x1b[4A\r\x1b[2K  1. First method\x1b[1B\r\x1b[2K\xE2\x9D\xAF 2. Second method");
        assert!(s.changes() > first);
        let selected: Vec<u32> = s
            .options()
            .iter()
            .filter(|o| o.selected)
            .map(|o| o.number)
            .collect();
        assert_eq!(selected, vec![2]);
        assert_eq!(s.lines()[3], "  1. First method");
    }

    #[test]
    fn options_take_both_punctuations_reverse_video_and_a_frame() {
        let s = screen(
            40,
            10,
            b"\xE2\x94\x82 1) Alpha    \xE2\x94\x82\r\n\
              \xE2\x94\x82 \x1b[7m2) Beta\x1b[27m     \xE2\x94\x82\r\n\
              | > 10. Gamma |\r\n\
              1.5 is not a choice\r\n\
              2024. Neither is a year\r\n\
              3.\r\n\
              text 4. inside a sentence\r\n",
        );
        let got: Vec<(u32, String, bool)> = s
            .options()
            .into_iter()
            .map(|o| (o.number, o.label, o.selected))
            .collect();
        assert_eq!(
            got,
            vec![
                (1, "Alpha".to_string(), false),
                (2, "Beta".to_string(), true),
                (10, "Gamma".to_string(), true),
            ]
        );
    }

    #[test]
    fn sequences_cut_anywhere_between_reads_give_the_same_screen() {
        let mut bytes = menu(1);
        bytes.extend_from_slice(
            "\x1b]0;a title\x07\x1b[10;1H\x1b]8;;https://example.org/a\x1b\\\u{94FE}\u{63A5}\x1b]8;;\x1b\\ caf\u{E9}"
                .as_bytes(),
        );
        let whole = screen(80, 24, &bytes);
        for cut in 1..bytes.len() {
            let mut s = Screen::new(80, 24);
            s.feed(&bytes[..cut]);
            s.feed(&bytes[cut..]);
            assert_eq!(s.lines(), whole.lines(), "cut at {cut}");
            assert_eq!(s.styles(), whole.styles(), "cut at {cut}");
            assert_eq!(s.urls(), whole.urls(), "cut at {cut}");
            assert_eq!(s.cursor(), whole.cursor(), "cut at {cut}");
        }
        let mut s = Screen::new(80, 24);
        for b in &bytes {
            s.feed(std::slice::from_ref(b));
        }
        assert_eq!(s.lines(), whole.lines());
        assert_eq!(whole.lines()[9], "\u{94FE}\u{63A5} caf\u{E9}");
    }

    fn run(len: u16, style: Style) -> StyleRun {
        StyleRun { len, style }
    }

    fn fg(c: Color) -> Style {
        Style { fg: c, ..PLAIN }
    }

    #[test]
    fn colours_and_attributes_are_kept_as_runs() {
        let s = screen(
            40,
            8,
            // Named colours, a reset in the middle of the row.
            b"\x1b[31mred\x1b[0m plain \x1b[1;92mbold\x1b[22;39m\r\n\
              \x1b[38;5;196mcube\x1b[38;5;244mgrey\x1b[38;5;11mnamed\x1b[m\r\n\
              \x1b[38;2;10;200;90mtrue\x1b[48;2;1;2;3mback\x1b[0m\r\n\
              \x1b[38:2::255:128:0mcolon\x1b[38:5:21mcube\x1b[48:2:9:8:7mback\x1b[m\r\n\
              \x1b[2mdim\x1b[22m\x1b[3mitalic\x1b[23m\x1b[4munder\x1b[24m\x1b[7minverse\x1b[27m.\r\n\
              \x1b[4:3mcurly\x1b[4:0mnone\x1b[58;5;1;21mdouble\x1b[0m\r\n\
              plain",
        );
        assert_eq!(s.lines()[0], "red plain bold");
        let styles = s.styles();
        assert_eq!(styles.len(), s.lines().len());
        assert_eq!(
            styles[0],
            [
                run(3, fg(Color::Ansi(1))),
                run(7, PLAIN),
                run(
                    4,
                    Style {
                        bold: true,
                        ..fg(Color::Ansi(10))
                    }
                ),
            ]
        );
        assert_eq!(
            styles[1],
            [
                run(4, fg(Color::Rgb(255, 0, 0))),
                run(4, fg(Color::Rgb(128, 128, 128))),
                run(5, fg(Color::Ansi(11))),
            ]
        );
        let green = Color::Rgb(10, 200, 90);
        assert_eq!(
            styles[2],
            [
                run(4, fg(green)),
                run(
                    4,
                    Style {
                        bg: Color::Rgb(1, 2, 3),
                        ..fg(green)
                    }
                ),
            ]
        );
        assert_eq!(
            styles[3],
            [
                run(5, fg(Color::Rgb(255, 128, 0))),
                run(4, fg(Color::Rgb(0, 0, 255))),
                run(
                    4,
                    Style {
                        bg: Color::Rgb(9, 8, 7),
                        ..fg(Color::Rgb(0, 0, 255))
                    }
                ),
            ]
        );
        assert_eq!(
            styles[4],
            [
                run(3, Style { dim: true, ..PLAIN }),
                run(
                    6,
                    Style {
                        italic: true,
                        ..PLAIN
                    }
                ),
                run(
                    5,
                    Style {
                        underline: true,
                        ..PLAIN
                    }
                ),
                run(
                    7,
                    Style {
                        inverse: true,
                        ..PLAIN
                    }
                ),
                // The plain end of a row has no run.
            ]
        );
        let under = Style {
            underline: true,
            ..PLAIN
        };
        // The underline's own colour (58) is read with its parameters and
        // not taken for attributes: `1` would be bold.
        assert_eq!(styles[5], [run(5, under), run(4, PLAIN), run(6, under)]);
        assert!(styles[6].is_empty());
    }

    #[test]
    fn a_title_set_by_the_program_is_dropped_and_a_resize_keeps_what_fits() {
        // OSC 0 and 2 (the window's title) leave nothing anywhere: what a
        // window around the screen is called is never the program's.
        let mut s = screen(
            20,
            4,
            b"\x1b]0;evil title\x07\x1b]2;another\x07ok\r\nsecond row",
        );
        assert_eq!(s.lines(), ["ok", "second row"]);
        assert!(s.urls().is_empty());
        assert!(s.resize(6, 2));
        assert_eq!(s.lines(), ["ok", "second"]);
        assert!(!s.resize(6, 2));
        s.feed(b"\x1b[2J\x1b[H\x1b[31mwider\x1b[0m");
        assert_eq!(s.lines(), ["wider"]);
        // Made shorter with the cursor low: the cursor's row stays, the
        // top rows leave.
        let mut s = screen(20, 6, b"one\r\ntwo\r\nthree\r\nfour\r\nPaste the code: ");
        assert!(s.resize(20, 3));
        assert_eq!(s.lines(), ["three", "four", "Paste the code:"]);
        assert_eq!(s.cursor().row, 2);
    }

    #[test]
    fn keyboard_protocol_requests_leave_the_screen_as_it_is() {
        // The Kitty protocol (query, push, pop), win32-input-mode, the
        // modifyOtherKeys resource, focus reporting: not ours, and no
        // byte of them is drawn or moves the cursor.
        let s = screen(
            20,
            3,
            b"ab\x1b[?u\x1b[>1u\x1b[<u\x1b[=5;1u\x1b[?9001h\x1b[?9001l\x1b[>4;2m\x1b[?1004hcd",
        );
        assert_eq!(s.lines(), ["abcd"]);
        let at = s.cursor();
        assert_eq!((at.row, at.col), (0, 4));
        assert!(!s.app_cursor_keys());
    }

    #[test]
    fn a_painted_blank_shows_and_colours_out_of_range_are_ignored() {
        // A bar: a background, then the rest of the line erased.
        let s = screen(
            10,
            3,
            b"\x1b[44mab\x1b[K\x1b[0m\r\n\x1b[7m  \x1b[27m  \r\nz",
        );
        assert_eq!(s.lines(), ["ab        ", "  ", "z"]);
        let blue = Style {
            bg: Color::Ansi(4),
            ..PLAIN
        };
        assert_eq!(s.styles()[0], [run(10, blue)]);
        assert_eq!(
            s.styles()[1],
            [run(
                2,
                Style {
                    inverse: true,
                    ..PLAIN
                }
            )]
        );
        // No such colour, parameters missing, values too large: the
        // colour is not changed, and nothing else is read as an attribute.
        let s = screen(
            20,
            2,
            b"\x1b[38;5;256ma\x1b[38;2;1mb\x1b[38:2:1:2mc\x1b[38md\x1b[0m\x1b[38;2;999;0;300me",
        );
        assert_eq!(s.lines(), ["abcde"]);
        assert_eq!(
            s.styles()[0],
            [run(4, PLAIN), run(1, fg(Color::Rgb(255, 0, 255)))]
        );
        // A change of colour alone is a change of the screen.
        let mut s = screen(10, 2, b"same");
        let before = s.changes();
        s.feed(b"\r\x1b[32msame");
        assert!(s.changes() > before);
        // The cursor's save keeps the attributes.
        let s = screen(10, 2, b"\x1b[35m\x1b7\x1b[0mA\x1b8B");
        assert_eq!(s.styles()[0], [run(1, fg(Color::Ansi(5)))]);
    }

    #[test]
    fn the_screen_scrolls_at_the_bottom() {
        let mut s = Screen::new(20, 3);
        s.feed(b"one\r\ntwo\r\nthree");
        assert_eq!(s.lines(), vec!["one", "two", "three"]);
        s.feed(b"\r\nfour");
        assert_eq!(s.lines(), vec!["two", "three", "four"]);
        assert_eq!(s.cursor(), Cursor { row: 2, col: 4 });
        // Reverse index at the top scrolls the other way.
        s.feed(b"\x1b[H\x1bMzero");
        assert_eq!(s.lines(), vec!["zero", "two", "three"]);
        // A scrolling region keeps what is outside it.
        s.feed(b"\x1b[2;3r\x1b[3;1H\r\nlast");
        assert_eq!(s.lines(), vec!["zero", "three", "last"]);
    }

    #[test]
    fn rows_that_scroll_off_the_top_are_kept_within_a_bound() {
        let mut s = Screen::new(20, 3);
        s.feed(b"\x1b[31mone\x1b[0m\r\ntwo\r\nthree\r\nfour\r\nfive");
        assert_eq!(s.lines(), vec!["three", "four", "five"]);
        let (lines, styles) = s.history();
        assert_eq!(lines, vec!["one", "two"]);
        assert_eq!(styles[0], vec![run(3, fg(Color::Ansi(1)))]);
        assert!(styles[1].is_empty());
        // A scrolling region that does not start at the top keeps nothing.
        s.feed(b"\x1b[2;3r\x1b[3;1H\r\nsix\x1b[r\x1b[3;4H");
        assert_eq!(s.lines(), vec!["three", "five", "six"]);
        assert_eq!(s.history().0, vec!["one", "two"]);
        // A shorter screen: the rows above the cursor's leave for the
        // history too, in order.
        s.resize(20, 2);
        assert_eq!(s.history().0, vec!["one", "two", "three"]);
        assert_eq!(s.lines(), vec!["five", "six"]);
        // The alternate screen keeps nothing either.
        s.feed(b"\x1b[?1049h\x1b[2;1Ha\r\nb\r\nc\x1b[?1049l");
        assert_eq!(s.history().0.len(), 3);
        // The oldest rows go past the bound.
        for i in 0..MAX_HISTORY + 20 {
            s.feed(format!("\r\nrow {i}").as_bytes());
        }
        let (lines, styles) = s.history();
        assert_eq!(lines.len(), MAX_HISTORY);
        assert_eq!(styles.len(), MAX_HISTORY);
        assert_eq!(lines.last().map(String::as_str), Some("row 517"));
        // Erasing the display with its history (ED 3) and a reset drop it.
        s.feed(b"\x1b[3J");
        assert!(s.history().0.is_empty());
        s.feed(b"\r\nx\r\ny\r\nz");
        assert!(!s.history().0.is_empty());
        s.feed(b"\x1bc");
        assert!(s.history().0.is_empty());
    }

    #[test]
    fn text_past_the_last_column_wraps_and_long_output_scrolls() {
        let mut s = Screen::new(5, 2);
        s.feed(b"abcdefgh");
        assert_eq!(s.lines(), vec!["abcde", "fgh"]);
        s.feed(b"ij");
        // The last column is written; the cursor waits there.
        assert_eq!(s.cursor(), Cursor { row: 1, col: 4 });
        s.feed(b"k");
        assert_eq!(s.lines(), vec!["fghij", "k"]);
    }

    #[test]
    fn wide_characters_take_two_columns() {
        let mut s = Screen::new(6, 3);
        s.feed("\u{65E5}\u{672C}x".as_bytes());
        assert_eq!(s.cursor(), Cursor { row: 0, col: 5 });
        // No room for a wide character in the last column: it goes down.
        s.feed("\u{8A9E}".as_bytes());
        assert_eq!(s.lines(), vec!["\u{65E5}\u{672C}x", "\u{8A9E}"]);
        // Writing over half of one leaves no half character.
        s.feed(b"\x1b[1;2Hy");
        assert_eq!(s.lines()[0], " y\u{672C}x");
        // A combining mark takes no column.
        s.feed("\x1b[3;1He\u{301}f".as_bytes());
        assert_eq!(s.lines()[2], "ef");
        // Invalid UTF-8 is shown, not fatal.
        s.feed(b"\x1b[3;1H\xE2\x28\xFFz");
        assert_eq!(s.lines()[2], "\u{FFFD}(\u{FFFD}z");
    }

    #[test]
    fn erasures_and_cursor_columns() {
        let mut s = Screen::new(10, 4);
        s.feed(b"0123456789\r\nabcdefghij\r\nABCDEFGHIJ");
        s.feed(b"\x1b[2;4H\x1b[K");
        assert_eq!(s.lines()[1], "abc");
        s.feed(b"\x1b[1;4H\x1b[1K");
        assert_eq!(s.lines()[0], "    456789");
        s.feed(b"\x1b[3;3H\x1b[2X\x1b[6GZ\x1b[2D\x08y");
        assert_eq!(s.lines()[2], "AB yEZGHIJ");
        s.feed(b"\x1b[2d\x1b[1J");
        assert_eq!(s.lines(), vec!["", "", "AB yEZGHIJ"]);
        s.feed(b"\x1b[3;1H\x1b[3P\x1b[2@");
        assert_eq!(s.lines()[2], "  yEZGHIJ");
        s.feed(b"\x1b[H\x1b[J");
        assert!(s.lines().is_empty());
        s.feed(b"a\tb\x1b7\x1b[4;4Hc\x1b8d");
        assert_eq!(s.lines(), vec!["a       bd", "", "", "   c"]);
    }

    #[test]
    fn the_alternate_screen_is_a_clear_and_gives_the_cursor_back() {
        let mut s = Screen::new(20, 4);
        s.feed(b"shell$ run\r\n");
        s.feed(b"\x1b[?1049h\x1b[2;2Hmenu");
        assert_eq!(s.lines(), vec!["", " menu"]);
        s.feed(b"\x1b[?1049l");
        assert!(s.lines().is_empty());
        assert_eq!(s.cursor(), Cursor { row: 1, col: 0 });
    }

    #[test]
    fn what_is_not_interpreted_is_consumed_without_a_trace() {
        let s = screen(
            40,
            5,
            b"\x1b[?2004h\x1b[?1000;1006h\x1b[>1u\x1b[?u\x1b[2 q\x1b(B\x1b=\
              \x1b]0;window title\x07\x1b]11;?\x1b\\\x1bP1$r0m\x1b\\\x1b_app\x1b\\\
              \x1b[38:2::10:7:30mA\x1b[4:3mB\x1b[58;2;7;7;7mC\x1b[999zD\x1b[1;2;3;4;5;6;7;8;9;10;11;12;13;14;15;16;17;18;19;20;21;22;23;24;25;26;27;28;29;30;31;32;33;34;35;36!pE",
        );
        assert_eq!(s.lines(), vec!["ABCDE"]);
        assert!(s.bracketed_paste());
        // None of the colour parameters (7 among them) turned reverse on.
        assert!(s.grid[0][..5].iter().all(|c| !c.style.inverse));
    }

    #[test]
    fn an_unfinished_or_oversized_string_does_not_swallow_the_screen() {
        let mut s = Screen::new(20, 3);
        s.feed(b"\x1b]8;;https://example.org/");
        s.feed(&vec![b'a'; MAX_OSC_BYTES + 10]);
        s.feed(b"\x07kept");
        assert_eq!(s.lines(), vec!["kept"]);
        assert!(s.urls().is_empty(), "a cut link is dropped, not kept short");
        // CAN abandons a sequence; ESC restarts one.
        s.feed(b"\x1b[2;1H\x1b]0;never ended\x18ok\x1b[31\x1b[1mfine");
        assert_eq!(s.lines()[1], "okfine");
    }

    #[test]
    fn questions_get_their_answers() {
        let mut s = Screen::new(20, 5);
        s.feed(b"\x1b[3;7H\x1b[6n\x1b[c\x1b[5n\x1b[?6n\x1b[>c");
        assert_eq!(s.take_replies(), b"\x1b[3;7R\x1b[?1;2c\x1b[0n");
        assert!(s.take_replies().is_empty());
        for _ in 0..1000 {
            s.feed(b"\x1b[6n");
        }
        assert!(s.take_replies().len() <= MAX_REPLY_BYTES);
    }

    #[test]
    fn urls_written_as_text() {
        let s = screen(
            80,
            6,
            b"Open https://example.org/login?code=abc&x=1 in a browser.\r\n\
              (see http://example.org/help_(topic)), or xhttp://no.example.org\r\n\
              https://example.org/login?code=abc&x=1\r\n\
              https:// alone is nothing",
        );
        assert_eq!(
            s.urls(),
            vec![
                "https://example.org/login?code=abc&x=1",
                "http://example.org/help_(topic)",
            ]
        );
    }

    #[test]
    fn a_url_wrapped_on_two_rows_is_one_url() {
        // Wrapped by the terminal: the text runs past the last column.
        let mut s = Screen::new(30, 6);
        s.feed(b"Visit:\r\nhttps://example.org/authorize?client=abc&state=0123456789\r\nPaste the code:");
        assert_eq!(
            s.lines()[1..3],
            [
                "https://example.org/authorize?",
                "client=abc&state=0123456789"
            ]
        );
        assert_eq!(
            s.urls(),
            vec!["https://example.org/authorize?client=abc&state=0123456789"]
        );
        // Wrapped by the program itself at the width of the terminal, over
        // three rows, with another URL after it.
        let mut s = Screen::new(20, 6);
        s.feed(b"https://example.org/\r\n");
        s.feed(b"\x1b[3;1Hhttps://example.org/\x1b[4;1Haaaaaaaaaaaaaaaaaaaa\x1b[5;1Hbbb http://example.org/x");
        assert_eq!(
            s.urls(),
            vec![
                "https://example.org/",
                "https://example.org/aaaaaaaaaaaaaaaaaaaabbb",
                "http://example.org/x",
            ]
        );
    }

    #[test]
    fn osc_8_hyperlinks_keep_their_target() {
        let mut s = Screen::new(40, 4);
        s.feed(b"\x1b]8;id=1;https://example.org/signin?token=1\x1b\\Click here\x1b]8;;\x1b\\ or \x1b]8;;file:///etc/hosts\x07there\x1b]8;;\x07");
        assert_eq!(s.lines(), vec!["Click here or there"]);
        assert_eq!(s.urls(), vec!["https://example.org/signin?token=1"]);
        // Once erased, the link is no longer on the screen.
        s.feed(b"\x1b[2J");
        assert!(s.urls().is_empty());
        // The table is bounded; links still shown survive the cleaning.
        s.feed(b"\x1b[H\x1b]8;;https://example.org/kept\x07k\x1b]8;;\x07");
        for i in 0..(MAX_LINKS * 3) {
            s.feed(format!("\x1b[2;1H\x1b]8;;https://example.org/{i}\x07x\x1b]8;;\x07").as_bytes());
        }
        assert!(s.links.len() <= MAX_LINKS);
        assert_eq!(
            s.urls(),
            vec![
                "https://example.org/kept".to_string(),
                format!("https://example.org/{}", MAX_LINKS * 3 - 1),
            ]
        );
    }

    #[test]
    fn sizes_are_clamped_and_wild_arguments_stay_inside() {
        let mut s = Screen::new(0, 0);
        assert_eq!(s.size(), (1, 1));
        s.feed("ab\u{65E5}\r\n\x1b[5;5Hc\x1b[99999;99999H\x1b[65535S\x1b[0;0r".as_bytes());
        let mut s = Screen::new(u16::MAX, u16::MAX);
        assert_eq!(s.size(), (MAX_COLS, MAX_ROWS));
        s.feed(b"\x1b[99999;99999Hx\x1b[99999A\x1b[99999D\x1b[99999L\x1b[99999M\x1b[99999@\x1b[99999P\x1b[99999X\x1b[99999T\x1b[5;2r\x1b[99999B\n\n");
        assert_eq!(s.cursor().col, 0);
    }

    #[test]
    fn debug_never_prints_the_content() {
        let s = screen(80, 24, &menu(0));
        let text = format!("{s:?} {:?} {:?}", s.options(), s.cursor());
        assert!(!text.contains("First") && !text.contains("method"));
    }
}
