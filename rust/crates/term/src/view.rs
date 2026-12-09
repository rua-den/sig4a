//! egui widget that renders a [`Session`] and feeds it keyboard / mouse input.

use alacritty_terminal::grid::{Dimensions, Scroll};
use alacritty_terminal::index::{Column, Line, Point, Side};
use alacritty_terminal::selection::{Selection, SelectionType};
use alacritty_terminal::term::cell::Flags;
use alacritty_terminal::term::{RenderableContent, Term, TermMode};
use alacritty_terminal::vte::ansi::{Color, CursorShape, NamedColor};
use egui::{
    Align2, Color32, CursorIcon, Event, EventFilter, FontId, ImeEvent, Pos2, Rect, Sense, Stroke,
    Ui, Vec2, ViewportCommand,
};

use crate::keys::encode_key;
use crate::links::url_at;
use crate::palette;
use crate::session::Session;

/// What happened during one `show` call.
pub struct TerminalResponse {
    /// The widget's egui response (focus, hover, ...).
    pub response: egui::Response,
    /// A http(s) URL the user Ctrl+clicked. The widget never opens it itself.
    pub clicked_url: Option<String>,
}

/// Terminal grid widget. Cheap to construct each frame.
#[derive(Clone, Copy)]
pub struct TerminalView {
    font_size: f32,
}

impl Default for TerminalView {
    fn default() -> Self {
        Self { font_size: 13.0 }
    }
}

/// Selection overlay: accent colour, translucent.
const SELECTION: Color32 = Color32::from_rgba_premultiplied(0x4b, 0x35, 0x27, 0x60);

fn row_chars(term: &Term<impl alacritty_terminal::event::EventListener>, line: Line) -> Vec<char> {
    let grid = term.grid();
    (0..grid.columns())
        .map(|c| match grid[line][Column(c)].c {
            '\0' => ' ',
            ch => ch,
        })
        .collect()
}

impl TerminalView {
    pub fn new() -> Self {
        Self::default()
    }

    /// Monospace font size in points (default 13).
    pub fn font_size(mut self, size: f32) -> Self {
        self.font_size = size.clamp(6.0, 48.0);
        self
    }

    /// Draws the session filling the available space, resizes the PTY to fit, and handles input.
    ///
    /// Click the widget to focus it; while focused it receives all keys (Tab, Esc and arrows
    /// included). Ctrl+C sends an interrupt, Ctrl+Shift+C copies the selection, Ctrl+V /
    /// Ctrl+Shift+V paste, right-click copies the selection or pastes when there is none.
    pub fn show(&self, ui: &mut Ui, session: &mut Session) -> TerminalResponse {
        let font = FontId::monospace(self.font_size);
        let (cw, ch) = ui
            .ctx()
            .fonts_mut(|f| (f.glyph_width(&font, 'M'), f.row_height(&font).ceil()));
        let (cw, ch) = (cw.max(1.0), ch.max(1.0));

        let avail = ui.available_size().max(Vec2::splat(1.0));
        let (rect, response) = ui.allocate_exact_size(avail, Sense::click_and_drag());
        let cols = ((rect.width() / cw).floor() as u16).max(2);
        let rows = ((rect.height() / ch).floor() as u16).max(1);
        session.resize(cols, rows, cw as u16, ch as u16);

        if response.clicked() || response.drag_started() || response.secondary_clicked() {
            response.request_focus();
        }
        let focused = response.has_focus();
        if focused {
            ui.memory_mut(|m| {
                m.set_focus_lock_filter(
                    response.id,
                    EventFilter {
                        tab: true,
                        horizontal_arrows: true,
                        vertical_arrows: true,
                        escape: true,
                    },
                );
            });
            self.handle_keyboard(ui, session);
        }

        let cell_at = |pos: Pos2| -> (usize, usize, Side) {
            let x = (pos.x - rect.min.x).max(0.0);
            let y = (pos.y - rect.min.y).max(0.0);
            let col = ((x / cw) as usize).min(cols as usize - 1);
            let row = ((y / ch) as usize).min(rows as usize - 1);
            let side = if (x / cw).fract() < 0.5 {
                Side::Left
            } else {
                Side::Right
            };
            (col, row, side)
        };
        let to_point = |term: &Term<_>, col: usize, row: usize| Point {
            line: Line(row as i32 - term.grid().display_offset() as i32),
            column: Column(col),
        };

        let ctrl = ui.input(|i| i.modifiers.ctrl);
        let mut clicked_url = None;
        let mut hover_url: Option<(usize, usize, usize)> = None; // (row, start_col, end_col)

        // Mouse: selection, links, context paste.
        if let Some(pos) = response
            .interact_pointer_pos()
            .or_else(|| response.hover_pos())
        {
            let (col, row, side) = cell_at(pos);
            let term_arc = session.term().clone();
            let mut term = term_arc.lock();
            let point = to_point(&term, col, row);
            if response.drag_started_by(egui::PointerButton::Primary) {
                term.selection = Some(Selection::new(SelectionType::Simple, point, side));
            } else if response.dragged_by(egui::PointerButton::Primary) {
                // Auto-scroll while dragging above/below the widget.
                if pos.y < rect.min.y {
                    term.scroll_display(Scroll::Delta(1));
                } else if pos.y > rect.max.y {
                    term.scroll_display(Scroll::Delta(-1));
                }
                let point = to_point(&term, col, row);
                if let Some(sel) = term.selection.as_mut() {
                    sel.update(point, side);
                }
            } else if response.triple_clicked() {
                term.selection = Some(Selection::new(SelectionType::Lines, point, side));
            } else if response.double_clicked() {
                term.selection = Some(Selection::new(SelectionType::Semantic, point, side));
            } else if response.clicked_by(egui::PointerButton::Primary) {
                let line = point.line;
                if ctrl {
                    clicked_url = url_at(&row_chars(&term, line), col).map(|(_, _, u)| u);
                } else {
                    term.selection = None;
                }
            }
            if ctrl && response.hovered() {
                if let Some((s, e, _)) = url_at(&row_chars(&term, point.line), col) {
                    hover_url = Some((row, s, e));
                }
            }
            let secondary = response.secondary_clicked();
            let selected = if secondary {
                term.selection_to_string()
            } else {
                None
            };
            if secondary && selected.is_some() {
                term.selection = None;
            }
            drop(term);
            if secondary {
                match selected {
                    Some(text) if !text.is_empty() => ui.ctx().copy_text(text),
                    _ => ui.ctx().send_viewport_cmd(ViewportCommand::RequestPaste),
                }
            }
        }
        if hover_url.is_some() {
            ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
        } else if response.hovered() {
            ui.ctx().set_cursor_icon(CursorIcon::Text);
        }

        // Wheel: scrollback, or arrow keys on the alternate screen (less, vim, ...).
        if response.hovered() {
            let dy = ui.input(|i| i.smooth_scroll_delta.y);
            if dy != 0.0 {
                ui.input_mut(|i| i.smooth_scroll_delta = Vec2::ZERO);
                session.view.scroll_accum += dy / ch;
                let lines = session.view.scroll_accum.trunc();
                session.view.scroll_accum -= lines;
                if lines != 0.0 {
                    let mut term = session.term().lock();
                    if term.mode().contains(TermMode::ALT_SCREEN)
                        && term.mode().contains(TermMode::ALTERNATE_SCROLL)
                    {
                        let app = term.mode().contains(TermMode::APP_CURSOR);
                        drop(term);
                        let key = if lines > 0.0 {
                            egui::Key::ArrowUp
                        } else {
                            egui::Key::ArrowDown
                        };
                        for _ in 0..lines.abs() as usize {
                            if let Some(b) = encode_key(key, egui::Modifiers::NONE, app) {
                                session.write(b);
                            }
                        }
                    } else {
                        term.scroll_display(Scroll::Delta(lines as i32));
                    }
                }
            }
        }

        self.paint(ui, session, rect, (cw, ch), focused, hover_url);

        TerminalResponse {
            response,
            clicked_url,
        }
    }

    fn handle_keyboard(&self, ui: &Ui, session: &mut Session) {
        let events = ui.input(|i| i.events.clone());
        let app_cursor = session.term().lock().mode().contains(TermMode::APP_CURSOR);
        let mut out: Vec<u8> = Vec::new();
        let mut interrupt = false;
        let mut cut = false;
        for ev in events {
            match ev {
                Event::Text(t) | Event::Ime(ImeEvent::Commit(t)) => {
                    out.extend(
                        t.chars()
                            .filter(|c| !c.is_control())
                            .collect::<String>()
                            .as_bytes(),
                    );
                }
                Event::Paste(t) => out.extend(paste_bytes(&t, session)),
                // egui turns plain Ctrl+C / Ctrl+X into these (and drops the key event).
                Event::Copy => interrupt = true,
                Event::Cut => cut = true,
                Event::Key {
                    key,
                    pressed: true,
                    modifiers,
                    ..
                } => {
                    if modifiers.ctrl && modifiers.shift && key == egui::Key::C {
                        let text = session.term().lock().selection_to_string();
                        if let Some(t) = text.filter(|t| !t.is_empty()) {
                            ui.ctx().copy_text(t);
                        }
                    } else if modifiers.ctrl && key == egui::Key::V {
                        ui.ctx().send_viewport_cmd(ViewportCommand::RequestPaste);
                    } else if modifiers.ctrl && !modifiers.shift && key == egui::Key::C {
                        interrupt = true;
                    } else if let Some(bytes) = encode_key(key, modifiers, app_cursor) {
                        out.extend(bytes);
                    }
                }
                _ => {}
            }
        }
        if interrupt {
            out.push(0x03);
        }
        if cut {
            out.push(0x18);
        }
        if !out.is_empty() {
            session.term().lock().scroll_display(Scroll::Bottom);
            session.write(out);
        }
    }

    fn paint(
        &self,
        ui: &Ui,
        session: &Session,
        rect: Rect,
        (cw, ch): (f32, f32),
        focused: bool,
        hover_url: Option<(usize, usize, usize)>,
    ) {
        let painter = ui.painter_at(rect);
        painter.rect_filled(rect, 0.0, palette::BG);
        let font = FontId::monospace(self.font_size);
        let term_arc = session.term().clone();
        let term = term_arc.lock();
        let RenderableContent {
            display_iter,
            selection,
            cursor,
            display_offset,
            mode,
            ..
        } = term.renderable_content();
        let rows = term.screen_lines() as i32;

        for indexed in display_iter {
            let cell = indexed.cell;
            let row = indexed.point.line.0 + display_offset as i32;
            if !(0..rows).contains(&row) {
                continue;
            }
            let col = indexed.point.column.0;
            let pos = Pos2::new(rect.min.x + col as f32 * cw, rect.min.y + row as f32 * ch);
            let width = if cell.flags.contains(Flags::WIDE_CHAR) {
                cw * 2.0
            } else {
                cw
            };
            let cell_rect = Rect::from_min_size(pos, Vec2::new(width, ch));

            let bold = cell.flags.contains(Flags::BOLD);
            let (mut fg, mut bg) = (
                palette::resolve(cell.fg, bold),
                palette::resolve(cell.bg, false),
            );
            if cell.flags.contains(Flags::INVERSE) {
                std::mem::swap(&mut fg, &mut bg);
            }
            if cell.flags.contains(Flags::DIM) {
                fg = palette::dim(fg);
            }
            let default_bg = matches!(cell.bg, Color::Named(NamedColor::Background));
            if bg != palette::BG || (cell.flags.contains(Flags::INVERSE) && !default_bg) {
                painter.rect_filled(cell_rect, 0.0, bg);
            }
            if selection.is_some_and(|s| s.contains(indexed.point)) {
                painter.rect_filled(cell_rect, 0.0, SELECTION);
            }
            let c = cell.c;
            if c != ' '
                && c != '\0'
                && !cell
                    .flags
                    .intersects(Flags::HIDDEN | Flags::WIDE_CHAR_SPACER)
            {
                painter.text(pos, Align2::LEFT_TOP, c, font.clone(), fg);
            }
            if cell.flags.intersects(Flags::ALL_UNDERLINES) {
                let y = pos.y + ch - 1.5;
                painter.line_segment(
                    [Pos2::new(pos.x, y), Pos2::new(pos.x + width, y)],
                    Stroke::new(1.0, fg),
                );
            }
            if cell.flags.contains(Flags::STRIKEOUT) {
                let y = pos.y + ch * 0.5;
                painter.line_segment(
                    [Pos2::new(pos.x, y), Pos2::new(pos.x + width, y)],
                    Stroke::new(1.0, fg),
                );
            }
        }

        if let Some((row, s, e)) = hover_url {
            let y = rect.min.y + (row + 1) as f32 * ch - 1.0;
            let x0 = rect.min.x + s as f32 * cw;
            let x1 = rect.min.x + (e + 1) as f32 * cw;
            painter.line_segment(
                [Pos2::new(x0, y), Pos2::new(x1, y)],
                Stroke::new(1.0, palette::ACCENT),
            );
        }

        let visible = mode.contains(TermMode::SHOW_CURSOR)
            && cursor.shape != CursorShape::Hidden
            && display_offset == 0
            && (0..rows).contains(&cursor.point.line.0);
        if visible {
            let pos = Pos2::new(
                rect.min.x + cursor.point.column.0 as f32 * cw,
                rect.min.y + cursor.point.line.0 as f32 * ch,
            );
            let cell = &term.grid()[cursor.point];
            let width = if cell.flags.contains(Flags::WIDE_CHAR) {
                cw * 2.0
            } else {
                cw
            };
            let cell_rect = Rect::from_min_size(pos, Vec2::new(width, ch));
            match (focused, cursor.shape) {
                (true, CursorShape::Beam) => {
                    painter.rect_filled(
                        Rect::from_min_size(pos, Vec2::new(2.0, ch)),
                        0.0,
                        palette::ACCENT,
                    );
                }
                (true, CursorShape::Underline) => {
                    painter.rect_filled(
                        Rect::from_min_size(
                            Pos2::new(pos.x, pos.y + ch - 2.0),
                            Vec2::new(width, 2.0),
                        ),
                        0.0,
                        palette::ACCENT,
                    );
                }
                (true, _) => {
                    painter.rect_filled(cell_rect, 0.0, palette::ACCENT);
                    if cell.c != ' ' && cell.c != '\0' {
                        painter.text(pos, Align2::LEFT_TOP, cell.c, font, palette::BG);
                    }
                }
                (false, _) => {
                    painter.rect_stroke(
                        cell_rect.shrink(0.5),
                        0.0,
                        Stroke::new(1.0, palette::ACCENT),
                        egui::StrokeKind::Inside,
                    );
                }
            }
        }
    }
}

/// Converts pasted text to terminal input: newlines become CR, bracketed-paste markers added
/// when the application enabled that mode.
fn paste_bytes(text: &str, session: &Session) -> Vec<u8> {
    let norm = text.replace("\r\n", "\r").replace('\n', "\r");
    let bracketed = session
        .term()
        .lock()
        .mode()
        .contains(TermMode::BRACKETED_PASTE);
    let mut out = Vec::with_capacity(norm.len() + 12);
    if bracketed {
        out.extend_from_slice(b"\x1b[200~");
    }
    out.extend_from_slice(norm.as_bytes());
    if bracketed {
        out.extend_from_slice(b"\x1b[201~");
    }
    out
}
