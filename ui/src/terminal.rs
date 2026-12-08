//! The terminal on the right of the window: `tmux attach` to the selected session in a PTY of its
//! own, its screen drawn by egui and the keyboard sent back. alacritty_terminal (the core of the
//! Alacritty terminal) reads the PTY and keeps the screen; this file translates between it and egui.

use alacritty_terminal::event::{Event as TermEvent, EventListener, WindowSize};
use alacritty_terminal::event_loop::{EventLoop, EventLoopSender, Msg};
use alacritty_terminal::grid::Dimensions;
use alacritty_terminal::index::{Column, Line, Point, Side};
use alacritty_terminal::selection::{Selection, SelectionType};
use alacritty_terminal::sync::FairMutex;
use alacritty_terminal::term::cell::Flags;
use alacritty_terminal::term::{Config, Term, TermMode};
use alacritty_terminal::tty;
use alacritty_terminal::vte::ansi::CursorShape;
use alacritty_terminal::vte::ansi::{Color as AnsiColor, NamedColor, Rgb};
use eframe::egui::{self, Color32, Key, Modifiers};
use std::collections::HashMap;
use std::io;
use std::process::Command;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

/// A search in the session's history, done by tmux itself (copy mode): it finds, marks and scrolls.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Search {
    Find(String),
    Next,
    Previous,
    Stop,
}

/// A live `tmux attach` in a PTY of its own.
pub struct Terminal {
    session: String,
    env: Vec<(String, String)>,
    term: Arc<FairMutex<Term<Listener>>>,
    to_pty: EventLoopSender,
    shared: Arc<Shared>,
    /// The tmux client's PID: how it is found again for switch-client.
    pid: u32,
    size: (u16, u16),
    /// A cell's size where it was last drawn (for the mouse).
    cell: egui::Vec2,
    /// What opens a web address (the browser; replaced in tests).
    opener: Arc<dyn Fn(&str) + Send + Sync>,
    /// The cells of the address under the pointer while Ctrl is held: drawn underlined.
    hint: Vec<Point>,
}

/// What the PTY's thread tells the window.
#[derive(Default)]
struct Shared {
    to_pty: Mutex<Option<EventLoopSender>>,
    repaint: Mutex<Option<egui::Context>>,
    exited: AtomicBool,
}

#[derive(Clone)]
struct Listener(Arc<Shared>);

impl EventListener for Listener {
    fn send_event(&self, event: TermEvent) {
        match event {
            // Answers to tmux's questions about the terminal go back to it.
            TermEvent::PtyWrite(text) => {
                if let Some(tx) = self.0.to_pty.lock().unwrap().as_ref() {
                    let _ = tx.send(Msg::Input(text.into_bytes().into()));
                }
            }
            TermEvent::ChildExit(_) | TermEvent::Exit => {
                self.0.exited.store(true, Ordering::SeqCst)
            }
            // A copy made inside tmux (OSC 52; programs in it may copy, never read the clipboard).
            TermEvent::ClipboardStore(_, text) => {
                if let Some(ctx) = self.0.repaint.lock().unwrap().as_ref() {
                    ctx.copy_text(text);
                }
            }
            TermEvent::Wakeup => {
                if let Some(ctx) = self.0.repaint.lock().unwrap().as_ref() {
                    ctx.request_repaint();
                }
            }
            _ => {}
        }
    }
}

/// The screen's own shades: the background of the brasa window's screen, its text and cursor.
const SCREEN: Color32 = Color32::from_rgb(0x12, 0x13, 0x17);
const TEXT: Color32 = Color32::from_rgb(0xd6, 0xd7, 0xdc);
const CURSOR: Color32 = Color32::from_rgb(0xfa, 0xb0, 0x05);
const SELECTION: Color32 = Color32::from_rgb(0x8a, 0x3c, 0x0c);

/// Whether URL may be handed to the browser: a web address and nothing else (the text comes from the
/// terminal, so it is not trusted: no other scheme, no spaces or control characters, nothing that
/// could pass as an option).
fn openable(url: &str) -> bool {
    let rest = url
        .strip_prefix("https://")
        .or_else(|| url.strip_prefix("http://"));
    rest.is_some_and(|r| !r.is_empty() && !url.chars().any(|c| c.is_whitespace() || c.is_control()))
}

/// The character ranges of the web addresses in TEXT: from `http://` or `https://` up to a space or a
/// delimiter, without the punctuation that follows an address in prose.
fn find_links(text: &str) -> Vec<std::ops::Range<usize>> {
    let chars: Vec<char> = text.chars().collect();
    let mut found = Vec::new();
    let mut i = 0;
    while i < chars.len() {
        let rest: String = chars[i..chars.len().min(i + 8)].iter().collect();
        let scheme = ["https://", "http://"]
            .into_iter()
            .find(|s| rest.starts_with(s))
            .map(str::len);
        let Some(scheme) = scheme else {
            i += 1;
            continue;
        };
        let stop = |c: char| c.is_whitespace() || c.is_control() || "<>\"`{}|\\^".contains(c);
        let mut end = i + scheme;
        while end < chars.len() && !stop(chars[end]) {
            end += 1;
        }
        // Trailing punctuation belongs to the sentence; a closing bracket only if it has no opener.
        while end > i + scheme {
            let last = chars[end - 1];
            let opener = match last {
                ')' => Some('('),
                ']' => Some('['),
                '\'' | '.' | ',' | ';' | ':' | '!' | '?' => None,
                _ => break,
            };
            let unbalanced = opener.is_none_or(|o| {
                let body = &chars[i..end];
                body.iter().filter(|c| **c == last).count()
                    > body.iter().filter(|c| **c == o).count()
            });
            if !unbalanced {
                break;
            }
            end -= 1;
        }
        if end > i + scheme {
            found.push(i..end);
        }
        i = end.max(i + 1);
    }
    found
}

/// The web address under POINT in TERM: the explicit hyperlink of the cell (OSC 8) or an address written in
/// the text, which may run over several rows when the line was wrapped. None if it is not openable.
fn link_in_term(term: &Term<Listener>, point: Point) -> Option<(String, Vec<Point>)> {
    let grid = term.grid();
    let rows = term.screen_lines() as i32;
    let last = Column(term.columns() - 1);
    if let Some(link) = grid[point].hyperlink() {
        let uri = link.uri().to_string();
        // The cells sharing the link on this row.
        let cells = (0..term.columns())
            .map(|c| Point::new(point.line, Column(c)))
            .filter(|p| grid[*p].hyperlink().is_some_and(|l| l == link))
            .collect();
        return openable(&uri).then_some((uri, cells));
    }
    // The logical line: the rows joined while one ends with the wrap flag.
    let wraps = |line: i32| {
        grid[Point::new(Line(line), last)]
            .flags
            .contains(Flags::WRAPLINE)
    };
    let mut first = point.line.0;
    while first > 0 && wraps(first - 1) {
        first -= 1;
    }
    let mut end = point.line.0;
    while end + 1 < rows && wraps(end) {
        end += 1;
    }
    let mut text = String::new();
    let mut at = Vec::new();
    for line in first..=end {
        for col in 0..term.columns() {
            let p = Point::new(Line(line), Column(col));
            let cell = &grid[p];
            if cell
                .flags
                .intersects(Flags::WIDE_CHAR_SPACER | Flags::LEADING_WIDE_CHAR_SPACER)
            {
                continue;
            }
            text.push(cell.c);
            at.push(p);
        }
    }
    let range = find_links(&text).into_iter().find(|r| {
        at.get(r.clone())
            .is_some_and(|cells| cells.contains(&point))
    })?;
    let url: String = text.chars().skip(range.start).take(range.len()).collect();
    openable(&url).then(|| (url, at[range].to_vec()))
}

/// Starts the browser on URL, if it is a web address; it does not wait for it and shows no errors.
fn open_in_browser(url: &str) {
    if !openable(url) {
        return;
    }
    // One argument, no shell: the address cannot become a command.
    if let Ok(mut child) = std::process::Command::new("xdg-open")
        .arg(url)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()
    {
        // Reaped in the background so it does not stay a zombie.
        std::thread::spawn(move || {
            let _ = child.wait();
        });
    }
}

/// Cells next to each other on a line with the same colors, drawn together.
#[derive(Default)]
struct Run {
    line: i32,
    col: usize,
    fg: Color32,
    bg: Option<Color32>,
    text: String,
    cells: usize,
}

impl Run {
    fn joins(&self, line: i32, col: usize, fg: Color32, bg: Option<Color32>) -> bool {
        self.line == line && self.col + self.cells == col && self.fg == fg && self.bg == bg
    }

    fn draw(&self, p: &egui::Painter, at: egui::Pos2, cell: egui::Vec2, font: &egui::FontId) {
        if let Some(bg) = self.bg {
            let size = egui::vec2(cell.x * self.cells as f32, cell.y);
            p.rect_filled(egui::Rect::from_min_size(at, size), 0.0, bg);
        }
        if !self.text.trim().is_empty() {
            p.text(
                at,
                egui::Align2::LEFT_TOP,
                &self.text,
                font.clone(),
                self.fg,
            );
        }
    }
}

/// Columns and rows, as alacritty_terminal wants them (no scrollback: tmux keeps the history).
struct Size(u16, u16);

impl Dimensions for Size {
    fn total_lines(&self) -> usize {
        self.1 as usize
    }
    fn screen_lines(&self) -> usize {
        self.1 as usize
    }
    fn columns(&self) -> usize {
        self.0 as usize
    }
}

fn window_size((cols, rows): (u16, u16)) -> WindowSize {
    WindowSize {
        num_lines: rows,
        num_cols: cols,
        cell_width: 1,
        cell_height: 1,
    }
}

impl Terminal {
    /// Attaches to SESSION (exact name). ENV is added for the tmux processes (the tests give their
    /// own server). REPAINT, if given, is asked to redraw when the screen changes.
    pub fn attach(
        session: &str,
        env: &[(String, String)],
        size: (u16, u16),
        repaint: Option<egui::Context>,
    ) -> io::Result<Terminal> {
        let mut vars: HashMap<String, String> = env.iter().cloned().collect();
        vars.insert("TERM".into(), "xterm-256color".into());
        vars.insert("COLORTERM".into(), "truecolor".into());
        // env -u: started from a terminal inside tmux, TMUX would make tmux refuse ("nested").
        let args = [
            "-u",
            "TMUX",
            "-u",
            "TMUX_PANE",
            "tmux",
            "attach-session",
            "-t",
        ];
        let mut args: Vec<String> = args.iter().map(|a| a.to_string()).collect();
        args.push(format!("={session}"));
        let opts = tty::Options {
            shell: Some(tty::Shell::new("env".into(), args)),
            env: vars,
            ..Default::default()
        };
        let pty = tty::new(&opts, window_size(size), 0)?;
        let pid = pty.child().id();
        let shared = Arc::new(Shared::default());
        *shared.repaint.lock().unwrap() = repaint;
        let listener = Listener(shared.clone());
        let config = Config {
            scrolling_history: 0,
            ..Default::default()
        };
        let term = Arc::new(FairMutex::new(Term::new(
            config,
            &Size(size.0, size.1),
            listener.clone(),
        )));
        let event_loop = EventLoop::new(term.clone(), listener, pty, false, false)?;
        let to_pty = event_loop.channel();
        *shared.to_pty.lock().unwrap() = Some(to_pty.clone());
        event_loop.spawn();
        Ok(Terminal {
            session: session.to_string(),
            env: env.to_vec(),
            term,
            to_pty,
            shared,
            pid,
            size,
            cell: egui::vec2(8.0, 16.0),
            opener: Arc::new(open_in_browser),
            hint: Vec::new(),
        })
    }

    pub fn session(&self) -> &str {
        &self.session
    }

    pub fn send(&self, bytes: Vec<u8>) {
        let _ = self.to_pty.send(Msg::Input(bytes.into()));
    }

    /// The screen as text, a line per row, without trailing spaces.
    pub fn text(&self) -> String {
        let term = self.term.lock();
        let content = term.renderable_content();
        let mut rows = vec![String::new(); term.screen_lines()];
        for cell in content.display_iter {
            let row = cell.point.line.0 + content.display_offset as i32;
            if let Some(line) = usize::try_from(row).ok().and_then(|r| rows.get_mut(r)) {
                line.push(cell.c);
            }
        }
        let rows: Vec<&str> = rows.iter().map(|r| r.trim_end()).collect();
        rows.join("\n")
    }

    /// Moves this same tmux client to SESSION (no new attach, so nothing flickers).
    pub fn switch(&mut self, session: &str) -> Result<(), String> {
        let tty = self
            .client_tty()
            .ok_or("the window's tmux client is gone")?;
        let target = format!("={session}");
        self.tmux(&["switch-client", "-c", &tty, "-t", &target])?;
        self.session = session.to_string();
        Ok(())
    }

    /// Searches the session's history with tmux's copy mode (the screen shows the match).
    pub fn search(&self, how: &Search) -> Result<(), String> {
        let target = format!("={}:", self.session);
        let copy = |command: &str, arg: Option<&str>| {
            let mut args = vec!["send-keys", "-t", &target, "-X", command];
            args.extend(arg);
            self.tmux(&args).map(drop)
        };
        match how {
            Search::Find(text) if text.is_empty() => self.search(&Search::Stop),
            Search::Find(text) => {
                self.tmux(&["copy-mode", "-t", &target])?;
                // From the bottom up, as text (not a pattern): what was just on screen comes first.
                copy("search-backward-text", Some(text))
            }
            Search::Next => copy("search-again", None),
            Search::Previous => copy("search-reverse", None),
            Search::Stop => {
                let in_mode = self.tmux(&["display", "-p", "-t", &target, "#{pane_in_mode}"])?;
                if in_mode.trim() == "1" {
                    copy("cancel", None)?;
                }
                Ok(())
            }
        }
    }

    /// Starts a selection at POINT (a drag, or a double click for a word).
    pub fn select(&mut self, point: Point, side: Side, kind: SelectionType) {
        self.term.lock().selection = Some(Selection::new(kind, point, side));
    }

    pub fn select_to(&mut self, point: Point, side: Side) {
        if let Some(selection) = self.term.lock().selection.as_mut() {
            selection.update(point, side);
        }
    }

    pub fn selection_text(&self) -> Option<String> {
        self.term
            .lock()
            .selection_to_string()
            .filter(|t| !t.is_empty())
    }

    pub fn clear_selection(&mut self) {
        self.term.lock().selection = None;
    }

    /// tmux attach ended: the session was killed or this client detached.
    pub fn exited(&self) -> bool {
        self.shared.exited.load(Ordering::SeqCst)
    }

    /// Follows the space it is drawn in: the screen, the PTY and so tmux get the new size.
    pub fn resize(&mut self, size: (u16, u16)) {
        if size == self.size {
            return;
        }
        self.size = size;
        self.term.lock().resize(Size(size.0, size.1));
        let _ = self.to_pty.send(Msg::Resize(window_size(size)));
    }

    /// Draws the screen in all the space left and, once clicked, takes the keyboard (Tab, arrows and
    /// Escape too) and the mouse wheel. LABEL is its name for screen readers.
    pub fn show(&mut self, ui: &mut egui::Ui, label: &str) -> egui::Response {
        let font = egui::FontId::monospace(13.0);
        let cell = ui
            .ctx()
            .fonts_mut(|f| egui::vec2(f.glyph_width(&font, 'M'), f.row_height(&font)));
        self.cell = cell;
        let (rect, resp) =
            ui.allocate_exact_size(ui.available_size(), egui::Sense::click_and_drag());
        resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Terminal, true, label));
        // The PTY's thread redraws the window when the screen changes.
        self.shared
            .repaint
            .lock()
            .unwrap()
            .get_or_insert_with(|| ui.ctx().clone());
        self.resize(fit(rect.size(), cell));
        self.mouse(ui, &resp, rect.min);
        let focused = resp.has_focus();
        if focused {
            // Tab, arrows and Escape belong to the program in the terminal, not to egui's focus moves.
            let all = egui::EventFilter {
                tab: true,
                horizontal_arrows: true,
                vertical_arrows: true,
                escape: true,
            };
            ui.memory_mut(|m| m.set_focus_lock_filter(resp.id, all));
            self.keyboard(ui);
        }
        if resp.hovered() {
            self.wheel(ui, rect, cell);
        }
        self.paint(ui, rect, cell, &font, focused);
        resp
    }

    fn keyboard(&mut self, ui: &egui::Ui) {
        for event in ui.input(|i| i.events.clone()) {
            let modes = {
                let term = self.term.lock();
                Modes {
                    app_cursor: term.mode().contains(TermMode::APP_CURSOR),
                    bracketed: term.mode().contains(TermMode::BRACKETED_PASTE),
                    selection: term.selection.is_some(),
                }
            };
            match input(&event, modes) {
                Some(Input::Send(bytes)) => {
                    self.clear_selection();
                    self.send(bytes);
                }
                Some(Input::CopySelection) => {
                    if let Some(text) = self.selection_text() {
                        ui.ctx().copy_text(text);
                    }
                    self.clear_selection();
                }
                Some(Input::RequestPaste) => ui
                    .ctx()
                    .send_viewport_cmd(egui::ViewportCommand::RequestPaste),
                None => {}
            }
        }
    }

    /// The web address under POINT, with the cells it covers (see `link_in_term`).
    fn link_at(&self, point: Point) -> Option<(String, Vec<Point>)> {
        link_in_term(&self.term.lock(), point)
    }

    /// A click takes the keyboard; a drag selects, a double click selects a word.
    fn mouse(&mut self, ui: &egui::Ui, resp: &egui::Response, origin: egui::Pos2) {
        let primary = egui::PointerButton::Primary;
        let at = |pos| point_at(pos, origin, self.cell, self.size);
        if resp.clicked() || resp.drag_started_by(primary) {
            resp.request_focus();
        }
        let (press, now) = ui.input(|i| (i.pointer.press_origin(), i.pointer.interact_pos()));
        // Ctrl over an address: it is a link (underlined, a hand), and a click opens it.
        self.hint.clear();
        if ui.input(|i| i.modifiers.ctrl)
            && let Some(link) = ui
                .input(|i| i.pointer.hover_pos())
                .filter(|p| resp.rect.contains(*p))
                .and_then(|p| self.link_at(at(p).0))
        {
            ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
            self.hint = link.1;
            if resp.clicked() {
                (self.opener)(&link.0);
                return;
            }
        }
        if resp.double_clicked() {
            if let Some((point, side)) = now.map(at) {
                self.select(point, side, SelectionType::Semantic);
            }
        } else if resp.drag_started_by(primary) {
            if let Some((point, side)) = press.or(now).map(at) {
                self.select(point, side, SelectionType::Simple);
            }
        } else if resp.dragged_by(primary) {
            if let Some((point, side)) = now.map(at) {
                self.select_to(point, side);
            }
        } else if resp.clicked() {
            self.clear_selection();
        }
    }

    /// The wheel scrolls tmux's history (its mouse mode: brasa's tmux.conf turns it on).
    fn wheel(&self, ui: &egui::Ui, rect: egui::Rect, cell: egui::Vec2) {
        let rows = self.size.1 as f32;
        let (dy, pos) = ui.input(|i| {
            let lines = i.events.iter().map(|e| match e {
                egui::Event::MouseWheel { unit, delta, .. } => match unit {
                    egui::MouseWheelUnit::Point => delta.y / cell.y,
                    egui::MouseWheelUnit::Line => delta.y,
                    egui::MouseWheelUnit::Page => delta.y * rows,
                },
                _ => 0.0,
            });
            (lines.sum::<f32>(), i.pointer.hover_pos())
        });
        let mode = *self.term.lock().mode();
        if dy == 0.0
            || !mode.intersects(TermMode::MOUSE_MODE)
            || !mode.contains(TermMode::SGR_MOUSE)
        {
            return;
        }
        let at = pos.unwrap_or(rect.min) - rect.min;
        let col = (at.x / cell.x) as u32 + 1;
        let row = (at.y / cell.y) as u32 + 1;
        let button = if dy > 0.0 { 64 } else { 65 };
        let lines = (dy.abs().round() as u32).clamp(1, 10);
        let event = format!("\x1b[<{button};{col};{row}M").repeat(lines as usize);
        self.send(event.into_bytes());
    }

    /// Runs of cells with the same colors are drawn as one text, each placed at its own column.
    fn paint(
        &self,
        ui: &egui::Ui,
        rect: egui::Rect,
        cell: egui::Vec2,
        font: &egui::FontId,
        focused: bool,
    ) {
        let p = ui.painter_at(rect);
        p.rect_filled(rect, 0.0, SCREEN);
        let term = self.term.lock();
        let content = term.renderable_content();
        let offset = content.display_offset as i32;
        let at = |line: i32, col: usize| {
            rect.min + egui::vec2(col as f32 * cell.x, (line + offset) as f32 * cell.y)
        };
        let mut run = Run::default();
        for c in content.display_iter {
            if c.flags
                .intersects(Flags::WIDE_CHAR_SPACER | Flags::LEADING_WIDE_CHAR_SPACER)
            {
                continue;
            }
            let (mut fg, mut bg) = (color(c.fg).unwrap_or(TEXT), color(c.bg));
            if c.flags.contains(Flags::INVERSE) {
                (fg, bg) = (bg.unwrap_or(SCREEN), Some(fg));
            }
            if content.selection.is_some_and(|s| s.contains(c.point)) {
                (fg, bg) = (Color32::WHITE, Some(SELECTION));
            }
            let ch = if c.flags.contains(Flags::HIDDEN) {
                ' '
            } else {
                c.c
            };
            let line = c.point.line.0;
            let col = c.point.column.0;
            if !run.joins(line, col, fg, bg) {
                run.draw(&p, at(run.line, run.col), cell, font);
                run = Run {
                    line,
                    col,
                    fg,
                    bg,
                    text: String::new(),
                    cells: 0,
                };
            }
            run.text.push(ch);
            run.cells += if c.flags.contains(Flags::WIDE_CHAR) {
                2
            } else {
                1
            };
        }
        run.draw(&p, at(run.line, run.col), cell, font);
        for point in &self.hint {
            let from = at(point.line.0, point.column.0) + egui::vec2(0.0, cell.y - 2.0);
            p.line_segment(
                [from, from + egui::vec2(cell.x, 0.0)],
                egui::Stroke::new(1.0, CURSOR),
            );
        }
        let cursor = content.cursor;
        if cursor.shape != CursorShape::Hidden {
            let r = egui::Rect::from_min_size(at(cursor.point.line.0, cursor.point.column.0), cell);
            if focused {
                p.rect_filled(r, 0.0, CURSOR.gamma_multiply(0.7));
            } else {
                p.rect_stroke(
                    r,
                    0.0,
                    egui::Stroke::new(1.0, CURSOR),
                    egui::StrokeKind::Inside,
                );
            }
        }
    }

    /// This client's terminal device, as tmux names it ("/dev/pts/7").
    fn client_tty(&self) -> Option<String> {
        let out = self
            .tmux(&["list-clients", "-F", "#{client_pid} #{client_tty}"])
            .ok()?;
        out.lines().find_map(|l| {
            let (pid, tty) = l.split_once(' ')?;
            (pid == self.pid.to_string()).then(|| tty.to_string())
        })
    }

    fn tmux(&self, args: &[&str]) -> Result<String, String> {
        let out = Command::new("tmux")
            .args(args)
            .envs(self.env.iter().cloned())
            .env_remove("TMUX")
            .output()
            .map_err(|e| format!("could not run tmux: {e}"))?;
        if out.status.success() {
            Ok(String::from_utf8_lossy(&out.stdout).into_owned())
        } else {
            Err(String::from_utf8_lossy(&out.stderr).trim().to_string())
        }
    }
}

impl Drop for Terminal {
    /// Ends tmux attach (the session keeps running) and the PTY's thread.
    fn drop(&mut self) {
        let _ = self.to_pty.send(Msg::Shutdown);
    }
}

/// What the terminal does with a key or event.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Input {
    /// Bytes for the program, as a terminal sends them.
    Send(Vec<u8>),
    /// Put the selected text on the clipboard.
    CopySelection,
    /// Ask the window for the clipboard (it comes back as a paste event).
    RequestPaste,
}

/// What the screen is in, for the keys that depend on it.
#[derive(Debug, Clone, Copy, Default)]
pub struct Modes {
    /// The program asked for "application" arrow keys (ESC O A instead of ESC [ A).
    pub app_cursor: bool,
    /// The program asked to know where a paste starts and ends.
    pub bracketed: bool,
    /// Some text on screen is selected.
    pub selection: bool,
}

/// What an egui input event does in the terminal, as in VS Code's: Ctrl+C copies a selection (and
/// interrupts without one), Ctrl+Shift+C copies, Ctrl+V, Ctrl+Shift+V and Shift+Insert paste.
pub fn input(event: &egui::Event, modes: Modes) -> Option<Input> {
    let pressed = |want: Key, ctrl: bool, shift: bool| {
        matches!(event, egui::Event::Key { key, pressed: true, modifiers, .. }
            if *key == want && modifiers.ctrl == ctrl && modifiers.shift == shift)
    };
    if matches!(event, egui::Event::Copy) && modes.selection || pressed(Key::C, true, true) {
        Some(Input::CopySelection)
    } else if pressed(Key::V, true, true) || pressed(Key::Insert, false, true) {
        Some(Input::RequestPaste)
    } else {
        send(event, modes.app_cursor, modes.bracketed).map(Input::Send)
    }
}

/// The bytes for EVENT; none for events a terminal does not send.
fn send(event: &egui::Event, app_cursor: bool, bracketed: bool) -> Option<Vec<u8>> {
    match event {
        egui::Event::Text(text) => Some(text.as_bytes().to_vec()),
        egui::Event::Copy => Some(vec![0x03]),
        egui::Event::Cut => Some(vec![0x18]),
        egui::Event::Paste(text) => Some(paste(text, bracketed)),
        egui::Event::Key {
            key,
            pressed: true,
            modifiers,
            ..
        } => key_bytes(*key, *modifiers, app_cursor),
        _ => None,
    }
}

/// Line ends as Enter sends them. Marked, the text loses its ESC bytes: a paste holding the end
/// marker would otherwise end the block and have the rest run as if typed.
fn paste(text: &str, bracketed: bool) -> Vec<u8> {
    let text = text.replace("\r\n", "\r").replace('\n', "\r");
    if bracketed {
        format!("\x1b[200~{}\x1b[201~", text.replace('\x1b', "")).into_bytes()
    } else {
        text.into_bytes()
    }
}

fn key_bytes(key: Key, m: Modifiers, app_cursor: bool) -> Option<Vec<u8>> {
    let arrow = |c: char| {
        let lead = if app_cursor { 'O' } else { '[' };
        format!("\x1b{lead}{c}").into_bytes()
    };
    let seq = |s: &str| Some(s.as_bytes().to_vec());
    let bytes = match key {
        Key::Enter => vec![b'\r'],
        Key::Backspace => vec![0x7f],
        Key::Tab if m.shift => b"\x1b[Z".to_vec(),
        Key::Tab => vec![b'\t'],
        Key::Escape => vec![0x1b],
        Key::ArrowUp => arrow('A'),
        Key::ArrowDown => arrow('B'),
        Key::ArrowRight => arrow('C'),
        Key::ArrowLeft => arrow('D'),
        Key::Home => return seq("\x1b[H"),
        Key::End => return seq("\x1b[F"),
        Key::Insert => return seq("\x1b[2~"),
        Key::Delete => return seq("\x1b[3~"),
        Key::PageUp => return seq("\x1b[5~"),
        Key::PageDown => return seq("\x1b[6~"),
        Key::F1 => return seq("\x1bOP"),
        Key::F2 => return seq("\x1bOQ"),
        Key::F3 => return seq("\x1bOR"),
        Key::F4 => return seq("\x1bOS"),
        Key::F5 => return seq("\x1b[15~"),
        Key::F6 => return seq("\x1b[17~"),
        Key::F7 => return seq("\x1b[18~"),
        Key::F8 => return seq("\x1b[19~"),
        Key::F9 => return seq("\x1b[20~"),
        Key::F10 => return seq("\x1b[21~"),
        Key::F11 => return seq("\x1b[23~"),
        Key::F12 => return seq("\x1b[24~"),
        Key::Space if m.ctrl => vec![0x00],
        _ => {
            // Ctrl and Alt with a letter; a letter alone arrives as a Text event.
            let letter = letter(key)?;
            if m.ctrl {
                vec![letter & 0x1f]
            } else if m.alt {
                let c = if m.shift {
                    letter.to_ascii_uppercase()
                } else {
                    letter
                };
                return Some(vec![0x1b, c]);
            } else {
                return None;
            }
        }
    };
    Some(if m.alt {
        [&[0x1b], &bytes[..]].concat()
    } else {
        bytes
    })
}

/// The lowercase ASCII letter of KEY, if it is one.
fn letter(key: Key) -> Option<u8> {
    let name = key.name();
    let b = name.as_bytes();
    (b.len() == 1 && b[0].is_ascii_alphabetic()).then(|| b[0].to_ascii_lowercase())
}

/// The 256 colors of xterm: 16 named (brasa's own shades), a 6x6x6 cube, then 24 grays.
pub fn palette(i: u8) -> Color32 {
    const NAMED: [u32; 16] = [
        0x2a2c32, 0xe5534b, 0x7ec98f, 0xfab005, 0x5c9ded, 0xc678dd, 0x56b6c2, 0xd6d7dc, //
        0x5c5f69, 0xff6b62, 0x98e0a8, 0xffc94d, 0x7fb6ff, 0xdc9ef0, 0x7fd3dd, 0xf2f1ec,
    ];
    const STEPS: [u8; 6] = [0, 95, 135, 175, 215, 255];
    match i {
        0..=15 => {
            let c = NAMED[i as usize];
            Color32::from_rgb((c >> 16) as u8, (c >> 8) as u8, c as u8)
        }
        16..=231 => {
            let n = (i - 16) as usize;
            Color32::from_rgb(STEPS[n / 36], STEPS[n / 6 % 6], STEPS[n % 6])
        }
        _ => {
            let g = 8 + 10 * (i - 232);
            Color32::from_rgb(g, g, g)
        }
    }
}

/// The egui color of a cell color; none for the defaults (foreground, background, cursor), which
/// the window picks.
pub fn color(c: AnsiColor) -> Option<Color32> {
    match c {
        AnsiColor::Spec(Rgb { r, g, b }) => Some(Color32::from_rgb(r, g, b)),
        AnsiColor::Indexed(i) => Some(palette(i)),
        AnsiColor::Named(n) => {
            let i = n as usize;
            let dim = NamedColor::DimBlack as usize;
            if i < 16 {
                Some(palette(i as u8))
            } else if (dim..dim + 8).contains(&i) {
                let c = palette((i - dim) as u8);
                let d = |v: u8| (v as u16 * 2 / 3) as u8;
                Some(Color32::from_rgb(d(c.r()), d(c.g()), d(c.b())))
            } else {
                None
            }
        }
    }
}

/// The cell under POS on a screen drawn from ORIGIN, and which half of it (the nearest cell if POS
/// is outside).
pub fn point_at(
    pos: egui::Pos2,
    origin: egui::Pos2,
    cell: egui::Vec2,
    size: (u16, u16),
) -> (Point, Side) {
    let at = pos - origin;
    let width = cell.x * size.0.max(1) as f32;
    let height = cell.y * size.1.max(1) as f32;
    let x = at.x.clamp(0.0, width - 0.01);
    let y = at.y.clamp(0.0, height - 0.01);
    let col = (x / cell.x) as usize;
    let side = if x - col as f32 * cell.x < cell.x / 2.0 {
        Side::Left
    } else {
        Side::Right
    };
    (Point::new(Line((y / cell.y) as i32), Column(col)), side)
}

/// How many columns and rows of CELL fit in SIZE (at least 2 columns and 1 row).
pub fn fit(size: egui::Vec2, cell: egui::Vec2) -> (u16, u16) {
    let count = |space: f32, step: f32, least: u16| {
        let n = (space / step.max(1.0)).floor();
        (n.clamp(0.0, u16::MAX as f32) as u16).max(least)
    };
    (count(size.x, cell.x, 2), count(size.y, cell.y, 1))
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::Event;
    use std::path::PathBuf;
    use std::process::Command;
    use std::time::{Duration, Instant};

    /// A tmux server of the test's own (its own TMUX_TMPDIR), killed with the value.
    struct Server {
        dir: PathBuf,
        env: Vec<(String, String)>,
    }

    impl Server {
        fn new(test: &str) -> Server {
            let dir =
                std::env::temp_dir().join(format!("brasa-term-{test}-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(&dir).unwrap();
            let env = vec![("TMUX_TMPDIR".to_string(), dir.display().to_string())];
            Server { dir, env }
        }

        fn tmux(&self, args: &[&str]) -> String {
            let out = Command::new("tmux")
                .args(args)
                .envs(self.env.iter().cloned())
                .env_remove("TMUX")
                .output()
                .unwrap();
            String::from_utf8_lossy(&out.stdout).into_owned()
        }

        /// A session running a plain sh that first prints GREETING.
        fn session(&self, name: &str, greeting: &str) {
            let cmd = format!("echo {greeting}; PS1='$ ' exec sh");
            self.tmux(&[
                "-f",
                "/dev/null",
                "new-session",
                "-d",
                "-s",
                name,
                "-x",
                "80",
                "-y",
                "24",
                &cmd,
            ]);
        }
    }

    impl Drop for Server {
        fn drop(&mut self) {
            self.tmux(&["kill-server"]);
            let _ = std::fs::remove_dir_all(&self.dir);
        }
    }

    fn until(what: &str, t: &Terminal, ok: impl Fn(&str) -> bool) {
        let start = Instant::now();
        while !ok(&t.text()) {
            assert!(
                start.elapsed() < Duration::from_secs(10),
                "{what}; screen:\n{}",
                t.text()
            );
            std::thread::sleep(Duration::from_millis(50));
        }
    }

    #[test]
    fn shows_the_session_and_takes_what_is_typed() {
        let s = Server::new("typing");
        s.session("one", "hello-from-one");
        let t = Terminal::attach("one", &s.env, (80, 24), None).unwrap();
        assert_eq!(t.session(), "one");
        until("the session's screen", &t, |x| x.contains("hello-from-one"));
        t.send(b"echo brasa-$((40+2))\r".to_vec());
        until("the typed command's output", &t, |x| x.contains("brasa-42"));
    }

    #[test]
    fn switching_moves_the_same_client() {
        let s = Server::new("switch");
        s.session("one", "hello-from-one");
        s.session("two", "hello-from-two");
        let mut t = Terminal::attach("one", &s.env, (80, 24), None).unwrap();
        until("the first session", &t, |x| x.contains("hello-from-one"));
        t.switch("two").unwrap();
        until("the second session", &t, |x| x.contains("hello-from-two"));
        assert_eq!(t.session(), "two");
        assert_eq!(s.tmux(&["list-clients", "-F", "#{session_name}"]), "two\n");
    }

    #[test]
    fn selects_text_on_the_screen() {
        let s = Server::new("select");
        s.session("one", "hello-from-one");
        let mut t = Terminal::attach("one", &s.env, (80, 24), None).unwrap();
        until("the session's screen", &t, |x| {
            x.starts_with("hello-from-one")
        });
        let p = |col| Point::new(Line(0), Column(col));
        t.select(p(0), Side::Left, SelectionType::Simple);
        t.select_to(p(13), Side::Right);
        assert_eq!(t.selection_text().as_deref(), Some("hello-from-one"));
        // A double click picks the word: "from" and its neighbors are joined by "-".
        t.select(p(7), Side::Left, SelectionType::Semantic);
        assert_eq!(t.selection_text().as_deref(), Some("hello-from-one"));
        t.clear_selection();
        assert_eq!(t.selection_text(), None);
    }

    #[test]
    fn dragging_selects_and_ctrl_c_copies() {
        use egui_kittest::Harness;
        use egui_kittest::kittest::Queryable;
        let s = Server::new("drag");
        s.session("one", "hello-from-one");
        let t = Terminal::attach("one", &s.env, (80, 24), None).unwrap();
        until("the session's screen", &t, |x| {
            x.starts_with("hello-from-one")
        });
        let mut h = Harness::builder()
            .with_size(egui::vec2(640.0, 400.0))
            .build_ui_state(|ui, t: &mut Terminal| _ = t.show(ui, "Terminal"), t);
        h.step();
        let r = h.get_by_label("Terminal").rect();
        let cell = h.state().cell;
        let row0 = r.top() + cell.y / 2.0;
        // From the first letter of "hello" to the last of "one" (14 letters).
        h.hover_at(egui::pos2(r.left() + 1.0, row0));
        h.step();
        h.drag_at(egui::pos2(r.left() + 1.0, row0));
        h.step();
        for x in [cell.x * 6.0, cell.x * 13.6] {
            h.hover_at(egui::pos2(r.left() + x, row0));
            h.step();
        }
        h.drop_at(egui::pos2(r.left() + cell.x * 13.6, row0));
        h.step();
        assert_eq!(
            h.state().selection_text().as_deref(),
            Some("hello-from-one")
        );
        h.event(Event::Copy);
        h.step();
        let copied = h
            .output()
            .platform_output
            .commands
            .iter()
            .any(|c| matches!(c, egui::OutputCommand::CopyText(t) if t == "hello-from-one"));
        assert!(copied, "{:?}", h.output().platform_output.commands);
        // Copied, so the selection is gone and the next Ctrl+C interrupts again.
        assert_eq!(h.state().selection_text(), None);
    }

    #[test]
    fn search_is_tmux_copy_mode() {
        let s = Server::new("search");
        s.session("one", "hello-from-one");
        let t = Terminal::attach("one", &s.env, (80, 24), None).unwrap();
        until("the session's screen", &t, |x| x.contains("hello-from-one"));
        let state = || {
            s.tmux(&[
                "display",
                "-p",
                "-t",
                "=one:",
                "#{pane_in_mode} #{search_present}",
            ])
        };
        t.search(&Search::Find("hello".into())).unwrap();
        assert_eq!(state(), "1 1\n");
        t.search(&Search::Next).unwrap();
        t.search(&Search::Previous).unwrap();
        t.search(&Search::Stop).unwrap();
        // Out of copy mode (tmux then leaves search_present empty).
        assert!(state().starts_with("0 "), "{}", state());
        // Stopping with no search going on is not an error.
        t.search(&Search::Stop).unwrap();
    }

    #[test]
    fn knows_when_tmux_attach_ended() {
        let s = Server::new("exit");
        s.session("one", "hello-from-one");
        let t = Terminal::attach("one", &s.env, (80, 24), None).unwrap();
        until("the session's screen", &t, |x| x.contains("hello-from-one"));
        assert!(!t.exited());
        s.tmux(&["kill-session", "-t", "=one"]);
        let start = Instant::now();
        while !t.exited() {
            assert!(
                start.elapsed() < Duration::from_secs(10),
                "attach did not end"
            );
            std::thread::sleep(Duration::from_millis(50));
        }
    }

    fn key(key: Key, modifiers: Modifiers) -> Event {
        Event::Key {
            key,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers,
        }
    }

    /// The bytes sent for E (no selection on screen, no modes asked).
    fn sent(e: Event) -> Option<Vec<u8>> {
        bytes(input(&e, Modes::default()))
    }

    fn bytes(i: Option<Input>) -> Option<Vec<u8>> {
        match i? {
            Input::Send(b) => Some(b),
            other => panic!("not bytes: {other:?}"),
        }
    }

    #[test]
    fn text_goes_as_typed() {
        assert_eq!(sent(Event::Text("ls é".into())), Some("ls é".into()));
    }

    #[test]
    fn keys_send_what_terminals_send() {
        let n = Modifiers::NONE;
        assert_eq!(sent(key(Key::Enter, n)), Some(b"\r".to_vec()));
        assert_eq!(sent(key(Key::Backspace, n)), Some(vec![0x7f]));
        assert_eq!(sent(key(Key::Tab, n)), Some(b"\t".to_vec()));
        assert_eq!(sent(key(Key::Escape, n)), Some(vec![0x1b]));
        assert_eq!(sent(key(Key::ArrowUp, n)), Some(b"\x1b[A".to_vec()));
        assert_eq!(sent(key(Key::ArrowLeft, n)), Some(b"\x1b[D".to_vec()));
        assert_eq!(sent(key(Key::Delete, n)), Some(b"\x1b[3~".to_vec()));
        assert_eq!(sent(key(Key::PageUp, n)), Some(b"\x1b[5~".to_vec()));
        assert_eq!(sent(key(Key::Home, n)), Some(b"\x1b[H".to_vec()));
        assert_eq!(sent(key(Key::F1, n)), Some(b"\x1bOP".to_vec()));
        assert_eq!(sent(key(Key::F5, n)), Some(b"\x1b[15~".to_vec()));
        // Letters come as Text events; the key event alone sends nothing (no double letters).
        assert_eq!(sent(key(Key::A, n)), None);
    }

    #[test]
    fn application_arrows_when_asked() {
        let e = key(Key::ArrowUp, Modifiers::NONE);
        let app = Modes {
            app_cursor: true,
            ..Modes::default()
        };
        assert_eq!(bytes(input(&e, app)), Some(b"\x1bOA".to_vec()));
    }

    #[test]
    fn ctrl_letters_are_control_codes_tmux_prefix_included() {
        assert_eq!(sent(key(Key::B, Modifiers::CTRL)), Some(vec![0x02]));
        assert_eq!(sent(key(Key::D, Modifiers::CTRL)), Some(vec![0x04]));
        assert_eq!(sent(key(Key::Space, Modifiers::CTRL)), Some(vec![0x00]));
        // Alt puts ESC before the key.
        assert_eq!(sent(key(Key::B, Modifiers::ALT)), Some(b"\x1bb".to_vec()));
    }

    #[test]
    fn copy_and_paste_as_in_vs_code() {
        let selecting = Modes {
            selection: true,
            ..Modes::default()
        };
        // Ctrl+C copies what is selected; with nothing selected it interrupts, as always.
        assert_eq!(input(&Event::Copy, selecting), Some(Input::CopySelection));
        assert_eq!(sent(Event::Copy), Some(vec![0x03]));
        let ctrl_shift = Modifiers::CTRL | Modifiers::SHIFT;
        let plain = Modes::default();
        assert_eq!(
            input(&key(Key::C, ctrl_shift), plain),
            Some(Input::CopySelection)
        );
        assert_eq!(
            input(&key(Key::V, ctrl_shift), plain),
            Some(Input::RequestPaste)
        );
        assert_eq!(
            input(&key(Key::Insert, Modifiers::SHIFT), plain),
            Some(Input::RequestPaste)
        );
    }

    #[test]
    fn mouse_positions_to_cells() {
        let at = |x, y| {
            point_at(
                egui::pos2(x, y),
                egui::Pos2::ZERO,
                egui::vec2(8.0, 16.0),
                (10, 5),
            )
        };
        let p = |line, col| Point::new(Line(line), Column(col));
        assert_eq!(at(3.0, 3.0), (p(0, 0), Side::Left));
        assert_eq!(at(13.0, 20.0), (p(1, 1), Side::Right));
        // Outside the screen: the nearest cell.
        assert_eq!(at(500.0, 500.0), (p(4, 9), Side::Right));
        assert_eq!(at(-5.0, -5.0), (p(0, 0), Side::Left));
    }

    #[test]
    fn copy_and_cut_shortcuts_stay_ctrl_c_and_ctrl_x() {
        // egui turns Ctrl+C into a Copy event; in a terminal it must interrupt, as always.
        assert_eq!(sent(Event::Copy), Some(vec![0x03]));
        assert_eq!(sent(Event::Cut), Some(vec![0x18]));
    }

    #[test]
    fn paste_is_marked_when_the_program_asks() {
        assert_eq!(sent(Event::Paste("a\nb".into())), Some(b"a\rb".to_vec()));
        let marked = Modes {
            bracketed: true,
            ..Modes::default()
        };
        assert_eq!(
            bytes(input(&Event::Paste("x".into()), marked)),
            Some(b"\x1b[200~x\x1b[201~".to_vec())
        );
        // A paste cannot end the marked block early and run what follows as typed keys.
        assert_eq!(
            bytes(input(&Event::Paste("a\x1b[201~rm".into()), marked)),
            Some(b"\x1b[200~a[201~rm\x1b[201~".to_vec())
        );
    }

    #[test]
    fn released_keys_send_nothing() {
        let up = Event::Key {
            key: Key::Enter,
            physical_key: None,
            pressed: false,
            repeat: false,
            modifiers: Modifiers::NONE,
        };
        assert_eq!(sent(up), None);
    }

    #[test]
    fn finds_web_addresses_in_text() {
        let found = |t: &str| -> Vec<String> {
            find_links(t)
                .into_iter()
                .map(|r| t.chars().skip(r.start).take(r.len()).collect())
                .collect()
        };
        assert_eq!(
            found("see https://example.com/a?b=1#c now"),
            ["https://example.com/a?b=1#c"]
        );
        assert_eq!(
            found("http://a.io and https://b.io/x"),
            ["http://a.io", "https://b.io/x"]
        );
        // Punctuation around the address is not part of it.
        assert_eq!(found("(https://example.com/x)"), ["https://example.com/x"]);
        assert_eq!(found("go to https://example.com."), ["https://example.com"]);
        assert_eq!(
            found("<https://example.com/x>, ok"),
            ["https://example.com/x"]
        );
        assert_eq!(
            found("\"https://example.com/x\";"),
            ["https://example.com/x"]
        );
        // A parenthesis that belongs to the address stays.
        assert_eq!(
            found("https://en.wikipedia.org/wiki/Rust_(language)"),
            ["https://en.wikipedia.org/wiki/Rust_(language)"]
        );
        assert_eq!(found("[x](https://e.com/a)"), ["https://e.com/a"]);
        // Not an address: no host, or another scheme.
        assert!(found("https:// and http://").is_empty());
        assert!(found("ftp://example.com javascript:alert(1)").is_empty());
        assert!(found("nothing here").is_empty());
        // Columns count characters, not bytes.
        assert_eq!(find_links("é https://a.io"), vec![2..14]);
    }

    #[test]
    fn only_web_addresses_are_opened() {
        assert!(openable("https://example.com/x"));
        assert!(openable("http://example.com"));
        for bad in [
            "javascript:alert(1)",
            "file:///etc/passwd",
            "ftp://example.com",
            "-o/tmp/x",
            "--help",
            "https://",
            "",
            "https://exa mple.com",
            "https://example.com\n--version",
        ] {
            assert!(!openable(bad), "{bad:?}");
        }
    }

    /// A session that printed LINE (with printf's FORMAT: `%s` as is, `%b` with escapes), in a window.
    fn printed_window(
        s: &Server,
        format: &str,
        line: &str,
    ) -> egui_kittest::Harness<'static, Terminal> {
        use egui_kittest::Harness;
        let t = Terminal::attach("one", &s.env, (80, 24), None).unwrap();
        until("the session's screen", &t, |x| x.contains("hello-from-one"));
        t.send(format!("printf '{format}\\n' '{line}'\r").into_bytes());
        until("the line", &t, |x| x.contains("LINK-DONE"));
        let mut h = Harness::builder()
            .with_size(egui::vec2(640.0, 400.0))
            .build_ui_state(|ui, t: &mut Terminal| _ = t.show(ui, "Terminal"), t);
        h.step();
        h.step();
        h
    }

    fn link_window(s: &Server, line: &str) -> egui_kittest::Harness<'static, Terminal> {
        printed_window(s, "%s", line)
    }

    /// The center of the window's cell at COL, ROW (1-based).
    fn cell_center(h: &egui_kittest::Harness<'static, Terminal>, col: u16, row: u16) -> egui::Pos2 {
        use egui_kittest::kittest::Queryable;
        let r = h.get_by_label("Terminal").rect();
        let c = h.state().cell;
        r.min + egui::vec2((col as f32 - 0.5) * c.x, (row as f32 - 0.5) * c.y)
    }

    /// The window's cell holding the first character of TEXT on the screen.
    fn find_cell(h: &egui_kittest::Harness<'static, Terminal>, text: &str) -> (u16, u16) {
        let screen = h.state().text();
        let lines: Vec<&str> = screen.lines().collect();
        let row = lines
            .iter()
            .rposition(|l| l.contains(text))
            .expect("the text is on the screen");
        let line = lines[row];
        let col = line.find(text).unwrap();
        (line[..col].chars().count() as u16 + 1, row as u16 + 1)
    }

    fn opened_by(h: &mut egui_kittest::Harness<'static, Terminal>) -> Arc<Mutex<Vec<String>>> {
        let opened = Arc::new(Mutex::new(Vec::new()));
        let sink = opened.clone();
        h.state_mut().opener =
            Arc::new(move |url: &str| sink.lock().unwrap().push(url.to_string()));
        opened
    }

    fn click_with(h: &mut egui_kittest::Harness<'static, Terminal>, at: egui::Pos2, m: Modifiers) {
        h.event(Event::ModifiersChanged(m));
        h.event(Event::PointerMoved(at));
        h.step();
        for pressed in [true, false] {
            h.event(Event::PointerButton {
                pos: at,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: m,
            });
            h.step();
        }
        h.event(Event::ModifiersChanged(Modifiers::NONE));
        h.step();
    }

    #[test]
    fn ctrl_click_opens_the_address_under_the_pointer() {
        let s = Server::new("link-click");
        s.session("one", "hello-from-one");
        let mut h = link_window(&s, "docs: https://example.com/guide?x=1 (LINK-DONE)");
        let opened = opened_by(&mut h);
        let (col, row) = find_cell(&h, "https://");
        // Over the address, with Ctrl.
        let inside = cell_center(&h, col + 10, row);
        click_with(&mut h, inside, Modifiers::CTRL);
        assert_eq!(*opened.lock().unwrap(), ["https://example.com/guide?x=1"]);
        // Without Ctrl a click only clicks.
        click_with(&mut h, inside, Modifiers::NONE);
        // Ctrl elsewhere on the line opens nothing.
        let elsewhere = cell_center(&h, 2, row);
        click_with(&mut h, elsewhere, Modifiers::CTRL);
        assert_eq!(opened.lock().unwrap().len(), 1);
    }

    #[test]
    fn an_address_wrapped_over_two_rows_is_one_link() {
        let s = Server::new("link-wrap");
        s.session("one", "hello-from-one");
        let long = format!("https://example.com/{}", "a".repeat(90));
        let mut h = link_window(&s, &format!("{long} LINK-DONE"));
        let opened = opened_by(&mut h);
        let (col, row) = find_cell(&h, "https://");
        // The click lands on the second row of the address.
        let second_row = cell_center(&h, col + 3, row + 1);
        click_with(&mut h, second_row, Modifiers::CTRL);
        assert_eq!(*opened.lock().unwrap(), [long]);
    }

    /// The address under POINT of a terminal that was sent BYTES (no tmux in between).
    fn link_in(bytes: &[u8], point: Point) -> Option<String> {
        use alacritty_terminal::vte::ansi::Processor;
        let mut term = Term::new(
            Config::default(),
            &Size(40, 5),
            Listener(Arc::new(Shared::default())),
        );
        let mut parser: Processor = Processor::new();
        parser.advance(&mut term, bytes);
        link_in_term(&term, point).map(|l| l.0)
    }

    #[test]
    fn an_explicit_hyperlink_opens_its_target_not_its_text() {
        // OSC 8: the text says one thing, the link another.
        let bytes = b"\x1b]8;id=a;https://target.example/page\x1b\\click\x1b]8;;\x1b\\ end";
        let at = |col| Point::new(Line(0), Column(col));
        assert_eq!(
            link_in(bytes, at(1)).as_deref(),
            Some("https://target.example/page")
        );
        assert_eq!(link_in(bytes, at(7)), None, "past the link");
    }

    #[test]
    fn an_explicit_hyperlink_to_another_scheme_is_not_opened() {
        let bytes = b"\x1b]8;;file:///etc/passwd\x1b\\click\x1b]8;;\x1b\\";
        assert_eq!(link_in(bytes, Point::new(Line(0), Column(1))), None);
        let bytes = b"\x1b]8;;javascript:alert(1)\x1b\\click\x1b]8;;\x1b\\";
        assert_eq!(link_in(bytes, Point::new(Line(0), Column(1))), None);
    }

    #[test]
    fn the_256_colors() {
        assert_eq!(palette(16), Color32::from_rgb(0, 0, 0));
        assert_eq!(palette(196), Color32::from_rgb(255, 0, 0));
        assert_eq!(palette(231), Color32::from_rgb(255, 255, 255));
        assert_eq!(palette(232), Color32::from_rgb(8, 8, 8));
        assert_eq!(palette(255), Color32::from_rgb(238, 238, 238));
    }

    #[test]
    fn cell_colors() {
        assert_eq!(color(AnsiColor::Named(NamedColor::Red)), Some(palette(1)));
        assert_eq!(
            color(AnsiColor::Named(NamedColor::BrightWhite)),
            Some(palette(15))
        );
        assert_eq!(color(AnsiColor::Indexed(196)), Some(palette(196)));
        let rgb = Rgb { r: 1, g: 2, b: 3 };
        assert_eq!(
            color(AnsiColor::Spec(rgb)),
            Some(Color32::from_rgb(1, 2, 3))
        );
        assert_eq!(color(AnsiColor::Named(NamedColor::Foreground)), None);
        assert_eq!(color(AnsiColor::Named(NamedColor::Background)), None);
        let dim = color(AnsiColor::Named(NamedColor::DimRed)).unwrap();
        assert!(dim.r() < palette(1).r());
    }

    #[test]
    fn the_widget_takes_the_keyboard_once_clicked_and_fits_its_space() {
        use egui_kittest::Harness;
        use egui_kittest::kittest::Queryable;
        let s = Server::new("widget");
        s.session("one", "hello-from-one");
        let t = Terminal::attach("one", &s.env, (80, 24), None).unwrap();
        until("the session's screen", &t, |x| x.contains("hello-from-one"));
        let mut h = Harness::builder()
            .with_size(egui::vec2(640.0, 400.0))
            .build_ui_state(|ui, t: &mut Terminal| _ = t.show(ui, "Terminal"), t);
        h.step();
        // Sized to its space, not the 80x24 it started with.
        assert_ne!(h.state().size, (80, 24));
        // Typing before it has the keyboard goes nowhere.
        h.event(Event::Text("echo lost-$((1+1))".into()));
        h.step();
        h.get_by_label("Terminal").click();
        h.step();
        h.event(Event::Text("echo typed-$((1+1))".into()));
        h.key_press(Key::Enter);
        h.step();
        until("the typed command's output", h.state(), |x| {
            x.contains("typed-2")
        });
        assert!(!h.state().text().contains("lost-2"));
    }

    #[test]
    fn cells_that_fit() {
        let cell = egui::vec2(8.0, 16.0);
        assert_eq!(fit(egui::vec2(800.0, 480.0), cell), (100, 30));
        assert_eq!(fit(egui::vec2(803.0, 487.0), cell), (100, 30));
        assert_eq!(fit(egui::vec2(1.0, 1.0), cell), (2, 1));
    }
}
