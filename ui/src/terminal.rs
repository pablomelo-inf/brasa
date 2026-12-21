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
use std::path::PathBuf;
use std::process::Command;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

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
    /// A shell without tmux: what needs tmux (history, search) is not there.
    loose: bool,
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
    /// The button held down while the program has the mouse, and the cell the pointer was last reported in.
    held: Option<u8>,
    last_cell: Option<(u32, u32)>,
    /// A Shift press started a selection of the window's own, which goes on until the button is released.
    local: bool,
    /// Where the screen is in tmux's history (the scroll bar), and when tmux was last asked.
    history: Option<History>,
    history_at: Instant,
    /// Where in the thumb it was grabbed, as a fraction of the track: it stays under the pointer.
    grab: f32,
    /// Whether the program was last told the window has focus (for its focus reports).
    told_focus: Option<bool>,
    /// When the bell last rang, while its flash is still on screen.
    bell_at: Option<Instant>,
    /// What an input method is composing, shown at the cursor until it is committed.
    preedit: String,
}

/// What the PTY's thread tells the window.
#[derive(Default)]
struct Shared {
    to_pty: Mutex<Option<EventLoopSender>>,
    repaint: Mutex<Option<egui::Context>>,
    exited: AtomicBool,
    /// The program rang the bell since the window last looked.
    bell: AtomicBool,
    /// The same, for the attention rules: tmux keeps no bell flag for a session that has a client.
    rang: AtomicBool,
    /// Off the screen: its output draws nothing and its copies leave the clipboard alone.
    hidden: AtomicBool,
}

impl Shared {
    /// The window's context, while the terminal is on the screen.
    fn on_screen(&self) -> Option<egui::Context> {
        let ctx = self.repaint.lock().unwrap();
        ctx.as_ref()
            .filter(|_| !self.hidden.load(Ordering::SeqCst))
            .cloned()
    }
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
                if let Some(ctx) = self.0.on_screen() {
                    ctx.copy_text(text);
                }
            }
            // A program asked for a color (OSC 4, 10, 11, 12: vim and bat choose light or dark from the
            // background, and tmux asks for them to answer its panes): the window's own colors.
            TermEvent::ColorRequest(index, format) => {
                if let Some(rgb) = color_rgb(index)
                    && let Some(tx) = self.0.to_pty.lock().unwrap().as_ref()
                {
                    let _ = tx.send(Msg::Input(format(rgb).into_bytes().into()));
                }
            }
            TermEvent::Bell => {
                self.0.bell.store(true, Ordering::SeqCst);
                self.0.rang.store(true, Ordering::SeqCst);
                if let Some(ctx) = self.0.repaint.lock().unwrap().as_ref() {
                    ctx.request_repaint();
                }
            }
            TermEvent::Wakeup => {
                if let Some(ctx) = self.0.on_screen() {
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
/// How often the scroll bar asks tmux where the screen is in the history, and how soon after the wheel.
const HISTORY_EVERY: Duration = Duration::from_millis(500);
const HISTORY_AFTER_WHEEL: Duration = Duration::from_millis(120);
/// The scroll bar's width, at the right edge of the terminal (the text never runs under it).
const BAR: f32 = 12.0;
/// The shortest the bar's thumb gets, as a fraction of the track, so it can always be seen and hit.
pub const MIN_THUMB: f32 = 0.06;

/// What a cell shows: its character followed by the zero-width ones stored with it (combining marks, the
/// joiner of emoji sequences, variation selectors), so "é" written as e + accent, a family or a flag keep
/// together. An empty cell is a space.
fn cell_text(cell: &alacritty_terminal::term::cell::Cell) -> String {
    let mut text = String::from(cell.c);
    if let Some(extra) = cell.zerowidth() {
        text.extend(extra);
    }
    text
}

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

/// TEXT as it is drawn: without the characters that only glue others (the zero-width joiner of emoji
/// sequences, the variation selectors). The font has no glyph for them, or draws one of its own; they
/// stay in `cell_text`, so a copy keeps the sequence whole.
fn shown(text: &str) -> String {
    text.chars()
        .filter(|c| !matches!(c, '\u{200D}' | '\u{FE0E}' | '\u{FE0F}'))
        .collect()
}

/// How a cell's underline is drawn.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Underline {
    Single,
    Double,
    Curl,
    Dotted,
    Dashed,
}

/// The text style of a cell, apart from its colors: what the program asked for with bold, italic, dim,
/// the underlines and strike-through.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
struct Style {
    bold: bool,
    italic: bool,
    dim: bool,
    strike: bool,
    underline: Option<Underline>,
}

impl Style {
    fn of(flags: Flags) -> Style {
        let underline = [
            (Flags::UNDERCURL, Underline::Curl),
            (Flags::DOUBLE_UNDERLINE, Underline::Double),
            (Flags::DOTTED_UNDERLINE, Underline::Dotted),
            (Flags::DASHED_UNDERLINE, Underline::Dashed),
            (Flags::UNDERLINE, Underline::Single),
        ]
        .into_iter()
        .find(|(flag, _)| flags.intersects(*flag))
        .map(|(_, kind)| kind);
        Style {
            bold: flags.intersects(Flags::BOLD),
            italic: flags.intersects(Flags::ITALIC),
            dim: flags.intersects(Flags::DIM),
            strike: flags.intersects(Flags::STRIKEOUT),
            underline,
        }
    }
}

/// The lines that draw a style's underline and strike-through over CELLS cells starting at AT (the row's
/// top left): each one is the two ends of a segment.
fn decoration_lines(
    style: Style,
    at: egui::Pos2,
    cell: egui::Vec2,
    cells: usize,
) -> Vec<[egui::Pos2; 2]> {
    let width = cell.x * cells as f32;
    let base = at.y + cell.y - 2.0;
    let line = |y: f32| [egui::pos2(at.x, y), egui::pos2(at.x + width, y)];
    let mut lines = Vec::new();
    match style.underline {
        None => {}
        Some(Underline::Single) => lines.push(line(base)),
        Some(Underline::Double) => {
            lines.push(line(base));
            lines.push(line(base - 3.0));
        }
        Some(Underline::Curl) => {
            // A zigzag, two segments per cell.
            let step = cell.x / 2.0;
            for k in 0..cells * 2 {
                let (x0, up0) = (at.x + k as f32 * step, k % 2 == 0);
                let y = |up: bool| if up { base - 2.0 } else { base };
                lines.push([egui::pos2(x0, y(up0)), egui::pos2(x0 + step, y(!up0))]);
            }
        }
        Some(Underline::Dotted) => {
            // A dot every other quarter of a cell.
            let step = cell.x / 4.0;
            for k in (0..cells * 4).step_by(2) {
                let x = at.x + k as f32 * step;
                lines.push([egui::pos2(x, base), egui::pos2(x + step, base)]);
            }
        }
        Some(Underline::Dashed) => {
            // A dash of three quarters of a cell, one quarter apart.
            let step = cell.x / 4.0;
            for k in (0..cells * 4).step_by(4) {
                let x = at.x + k as f32 * step;
                lines.push([egui::pos2(x, base), egui::pos2(x + 3.0 * step, base)]);
            }
        }
    }
    if style.strike {
        lines.push(line(at.y + cell.y / 2.0));
    }
    lines
}

/// Cells next to each other on a line with the same colors and style, drawn together.
#[derive(Default)]
struct Run {
    line: i32,
    col: usize,
    fg: Color32,
    bg: Option<Color32>,
    style: Style,
    text: String,
    cells: usize,
    /// A wide cell or one with combining marks: drawn alone.
    solo: bool,
}

impl Run {
    /// Whether the next cell, at LINE and COL, continues this run. SOLO says it is a wide cell or has
    /// combining marks: those stand alone (before and after), each at its own column.
    fn joins(
        &self,
        line: i32,
        col: usize,
        fg: Color32,
        bg: Option<Color32>,
        style: Style,
        solo: bool,
    ) -> bool {
        !self.solo
            && !solo
            && self.line == line
            && self.col + self.cells == col
            && self.fg == fg
            && self.bg == bg
            && self.style == style
    }

    fn draw(&self, p: &egui::Painter, at: egui::Pos2, cell: egui::Vec2, font: &egui::FontId) {
        if let Some(bg) = self.bg {
            let size = egui::vec2(cell.x * self.cells as f32, cell.y);
            p.rect_filled(egui::Rect::from_min_size(at, size), 0.0, bg);
        }
        // Dim: the text fades toward whatever is behind it.
        let fg = if self.style.dim {
            self.fg.gamma_multiply(0.6)
        } else {
            self.fg
        };
        if !self.text.trim().is_empty() {
            let draw_at = |at: egui::Pos2| {
                let mut job = egui::text::LayoutJob::default();
                job.append(
                    &self.text,
                    0.0,
                    egui::TextFormat {
                        font_id: font.clone(),
                        color: fg,
                        italics: self.style.italic,
                        ..Default::default()
                    },
                );
                let galley = p.layout_job(job);
                p.galley(at, galley, fg);
            };
            draw_at(at);
            if self.style.bold {
                // The built-in monospace font has no bold: the same text again, a little to the side.
                draw_at(at + egui::vec2(0.6, 0.0));
            }
        }
        let stroke = egui::Stroke::new(1.0, fg);
        for [a, b] in decoration_lines(self.style, at, cell, self.cells) {
            p.line_segment([a, b], stroke);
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
        let target = format!("={session}");
        let command = ["tmux", "attach-session", "-t", &target];
        Self::spawn(session, false, &command, None, env, size, repaint)
    }

    /// A loose terminal: SHELL in the folder DIR, without tmux. It ends when it is dropped.
    pub fn shell(
        shell: &str,
        dir: &str,
        env: &[(String, String)],
        size: (u16, u16),
        repaint: Option<egui::Context>,
    ) -> io::Result<Terminal> {
        let dir = Some(PathBuf::from(dir)).filter(|d| d.is_dir());
        Self::spawn("", true, &[shell], dir, env, size, repaint)
    }

    fn spawn(
        session: &str,
        loose: bool,
        command: &[&str],
        dir: Option<PathBuf>,
        env: &[(String, String)],
        size: (u16, u16),
        repaint: Option<egui::Context>,
    ) -> io::Result<Terminal> {
        let mut vars: HashMap<String, String> = env.iter().cloned().collect();
        vars.insert("TERM".into(), "xterm-256color".into());
        vars.insert("COLORTERM".into(), "truecolor".into());
        // env -u: started from a terminal inside tmux, TMUX would make tmux refuse ("nested").
        let args = ["-u", "TMUX", "-u", "TMUX_PANE"];
        let args = args.iter().chain(command).map(|a| a.to_string()).collect();
        let opts = tty::Options {
            shell: Some(tty::Shell::new("env".into(), args)),
            working_directory: dir,
            env: vars,
            ..Default::default()
        };
        let pty = tty::new(&opts, window_size(size), 0)?;
        let pid = pty.child().id();
        let shared = Arc::new(Shared::default());
        *shared.repaint.lock().unwrap() = repaint;
        let listener = Listener(shared.clone());
        // No history of its own: tmux keeps it (a loose terminal has none yet).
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
            loose,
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
            held: None,
            last_cell: None,
            local: false,
            history: None,
            history_at: Instant::now() - HISTORY_EVERY,
            grab: 0.0,
            told_focus: None,
            bell_at: None,
            preedit: String::new(),
        })
    }

    pub fn is_loose(&self) -> bool {
        self.loose
    }

    /// Whether the shell of a loose terminal has a program running, in front or behind.
    pub fn busy(&self) -> bool {
        let children = format!("/proc/{0}/task/{0}/children", self.pid);
        std::fs::read_to_string(children).is_ok_and(|c| !c.trim().is_empty())
    }

    /// The folder the terminal's process is in.
    pub fn folder(&self) -> Option<PathBuf> {
        std::fs::read_link(format!("/proc/{}/cwd", self.pid)).ok()
    }

    #[cfg(test)]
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
                line.push_str(&cell_text(cell.cell));
            }
        }
        let rows: Vec<&str> = rows.iter().map(|r| r.trim_end()).collect();
        rows.join("\n")
    }

    /// The session of each tmux client by its process, on this terminal's server.
    pub fn client_sessions(&self) -> HashMap<u32, String> {
        let format = "#{client_pid} #{session_name}";
        let out = self
            .tmux(&["list-clients", "-F", format])
            .unwrap_or_default();
        out.lines()
            .filter_map(|l| {
                let (pid, session) = l.split_once(' ')?;
                Some((pid.parse().ok()?, session.to_string()))
            })
            .collect()
    }

    /// The process of this terminal's tmux client.
    pub fn pid(&self) -> u32 {
        self.pid
    }

    /// The client is on SESSION now: it was renamed, or switched from inside the terminal.
    pub fn moved_to(&mut self, session: String) {
        self.session = session;
        self.history_at = Instant::now() - HISTORY_EVERY;
    }

    /// Off the screen: the program loses the focus, if it was told it had it.
    pub fn hide(&mut self) {
        self.shared.hidden.store(true, Ordering::SeqCst);
        if self.told_focus == Some(true) {
            self.report_focus(false);
        }
    }

    pub fn unhide(&mut self) {
        self.shared.hidden.store(false, Ordering::SeqCst);
    }

    /// Whether the bell rang since the last call.
    pub fn take_rang(&self) -> bool {
        self.shared.rang.swap(false, Ordering::SeqCst)
    }

    /// How long the session's history is and where the screen is in it, as tmux says.
    pub fn history(&self) -> Option<History> {
        if self.loose {
            return None;
        }
        let target = format!("={}:", self.session);
        let format = "#{history_size},#{scroll_position},#{pane_in_mode}";
        let out = self.tmux(&["display", "-p", "-t", &target, format]).ok()?;
        parse_history(&out)
    }

    /// Searches the session's history with tmux's copy mode (the screen shows the match).
    pub fn search(&self, how: &Search) -> Result<(), String> {
        // Without tmux there is no copy mode, and an empty name would point at some other session.
        if self.loose {
            return Ok(());
        }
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
    /// Whether the program in the terminal (tmux) asked for mouse events.
    pub fn mouse_on(&self) -> bool {
        let mode = *self.term.lock().mode();
        mode.intersects(TermMode::MOUSE_MODE) && mode.contains(TermMode::SGR_MOUSE)
    }

    /// Scrolls the session to POSITION lines up from the live screen (0: the live screen itself), in
    /// tmux's copy mode; past the oldest line it stops at the oldest.
    pub fn scroll_to(&self, position: u32) {
        if self.loose {
            return;
        }
        let target = format!("={}:", self.session);
        if position == 0 {
            // Outside copy mode tmux says "not in a mode": nothing to do.
            let _ = self.tmux(&["send-keys", "-t", &target, "-X", "cancel"]);
        } else {
            let _ = self.tmux(&["copy-mode", "-e", "-t", &target]);
            let line = position.to_string();
            let _ = self.tmux(&["send-keys", "-t", &target, "-X", "goto-line", &line]);
        }
    }

    /// The part of the terminal's rectangle RECT where the text is: without the scroll bar's strip.
    fn text_area(rect: egui::Rect) -> egui::Rect {
        egui::Rect::from_min_max(rect.min, egui::pos2(rect.right() - BAR, rect.bottom()))
    }

    /// The scroll bar's track inside the terminal's rectangle RECT: its right edge.
    pub fn track(rect: egui::Rect) -> egui::Rect {
        egui::Rect::from_min_max(
            egui::pos2(rect.right() - BAR, rect.top() + 2.0),
            egui::pos2(rect.right(), rect.bottom() - 2.0),
        )
    }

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
        let (rect, resp) =
            ui.allocate_exact_size(ui.available_size(), egui::Sense::click_and_drag());
        let over = ui
            .input(|i| i.pointer.hover_pos())
            .is_some_and(|p| rect.contains(p));
        let font = egui::FontId::monospace(zoom_size(ui, resp.has_focus(), over));
        let cell = ui
            .ctx()
            .fonts_mut(|f| egui::vec2(f.glyph_width(&font, 'M'), f.row_height(&font)));
        self.cell = cell;
        resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Terminal, true, label));
        // The PTY's thread redraws the window when the screen changes.
        self.shared
            .repaint
            .lock()
            .unwrap()
            .get_or_insert_with(|| ui.ctx().clone());
        self.resize(fit(egui::vec2(rect.width() - BAR, rect.height()), cell));
        // With Ctrl held over an address the pointer is for the link, not for the program or the selection.
        if !self.link(ui, &resp, rect) && !self.report_mouse(ui, &resp, rect) {
            self.mouse(ui, &resp, rect.min);
        }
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
        // The wheel also over the scroll bar, which sits on top of the screen.
        let over = ui
            .input(|i| i.pointer.hover_pos())
            .is_some_and(|p| rect.contains(p));
        let scrolled = over && self.wheel(ui, rect, cell);
        if scrolled {
            // Soon, not at once: tmux has to scroll first.
            self.history_at = Instant::now() - HISTORY_EVERY + HISTORY_AFTER_WHEEL;
        }
        // A file dragged in from the file manager: on X11 the pointer may not be reported while it is
        // carried, so an unknown position counts as "here"; a known one must be over the screen.
        if ui
            .input(|i| i.pointer.hover_pos())
            .is_none_or(|p| rect.contains(p))
        {
            self.dropped(ui);
        }
        if self.history_at.elapsed() >= HISTORY_EVERY {
            self.history = self.history();
            self.history_at = Instant::now();
        }
        ui.ctx().request_repaint_after(HISTORY_EVERY);
        // The window counts as focused only while the system has it too (a click elsewhere on the desktop).
        let focused = focused && ui.input(|i| i.focused);
        self.report_focus(focused);
        if self.shared.bell.swap(false, Ordering::SeqCst) {
            self.bell_at = Some(Instant::now());
        }
        self.paint(ui, rect, cell, &font, focused);
        if let Some(rang) = self.bell_at {
            match bell_flash(rang.elapsed()) {
                0 => self.bell_at = None,
                alpha => {
                    ui.painter_at(rect)
                        .rect_filled(rect, 0.0, Color32::from_white_alpha(alpha));
                    ui.ctx().request_repaint();
                }
            }
        }
        self.scrollbar(ui, rect, resp.id);
        resp
    }

    /// Tells the program the window gained or lost focus (CSI I / CSI O) when it asked for it (vim, tmux
    /// with focus-events): once at each change, and the first time only if focus is already there.
    fn report_focus(&mut self, focused: bool) {
        let on = self.term.lock().mode().contains(TermMode::FOCUS_IN_OUT);
        if let Some(bytes) = focus_report(self.told_focus, focused, on) {
            self.send(bytes.to_vec());
        }
        self.told_focus = Some(focused);
    }

    fn keyboard(&mut self, ui: &egui::Ui) {
        for event in ui.input(|i| i.events.clone()) {
            self.handle(ui, &event);
        }
    }

    /// Files dropped on the screen: their paths are typed in, as every terminal does (a screenshot dragged
    /// into Claude is attached by its path). Pasted as text, so it is marked as a paste when the program asks.
    fn dropped(&mut self, ui: &egui::Ui) {
        let paths: Vec<PathBuf> = ui.input(|i| {
            i.raw
                .dropped_files
                .iter()
                .map(|f| f.path().to_path_buf())
                .collect()
        });
        let text = dropped_text(&paths);
        if !text.is_empty() {
            self.handle(ui, &egui::Event::Paste(text));
        }
    }

    /// One event for the program in the terminal: keys, pastes, the copy of a selection.
    fn handle(&mut self, ui: &egui::Ui, event: &egui::Event) {
        let modes = {
            let term = self.term.lock();
            Modes {
                app_cursor: term.mode().contains(TermMode::APP_CURSOR),
                bracketed: term.mode().contains(TermMode::BRACKETED_PASTE),
                selection: term.selection.is_some(),
            }
        };
        if let egui::Event::Ime(ime) = event {
            match ime {
                egui::ImeEvent::Preedit { text, .. } => self.preedit.clone_from(text),
                egui::ImeEvent::Commit(_) => self.preedit.clear(),
                _ => {}
            }
        }
        match input(event, modes) {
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

    /// Ctrl over a web address makes it a link: underlined, a hand for the pointer, and a click opens it.
    /// Returns whether the pointer is over one (then it is not for the program nor for the selection).
    fn link(&mut self, ui: &egui::Ui, resp: &egui::Response, rect: egui::Rect) -> bool {
        self.hint.clear();
        if !ui.input(|i| i.modifiers.ctrl) {
            return false;
        }
        let Some(pos) = ui
            .input(|i| i.pointer.hover_pos())
            .filter(|p| Self::text_area(rect).contains(*p))
        else {
            return false;
        };
        let Some((url, cells)) = link_in_term(
            &self.term.lock(),
            point_at(pos, rect.min, self.cell, self.size).0,
        ) else {
            return false;
        };
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
        self.hint = cells;
        if resp.clicked() {
            resp.request_focus();
            (self.opener)(&url);
        }
        true
    }

    /// When the program in the terminal asked for the mouse (tmux with `mouse on`, vim, htop, less...) the
    /// presses, releases and drags go to it as xterm reports them, and the window does not select. Shift
    /// keeps the window's own selection, as in every terminal. Returns whether the program has the mouse.
    fn report_mouse(&mut self, ui: &egui::Ui, resp: &egui::Response, rect: egui::Rect) -> bool {
        let mode = *self.term.lock().mode();
        if !self.mouse_on() {
            self.held = None;
            self.local = false;
            return false;
        }
        let text = Self::text_area(rect);
        let drag = mode.intersects(TermMode::MOUSE_DRAG | TermMode::MOUSE_MOTION);
        let motion = mode.contains(TermMode::MOUSE_MOTION);
        let mut local = self.local;
        for event in ui.input(|i| i.events.clone()) {
            match event {
                egui::Event::PointerButton {
                    pos,
                    button,
                    pressed: true,
                    modifiers,
                } if resp.contains_pointer() && text.contains(pos) => {
                    if modifiers.shift {
                        local = true;
                        self.local = true;
                        continue;
                    }
                    resp.request_focus();
                    let code = button_code(button);
                    let cell = cell_at(pos, rect.min, self.cell, self.size);
                    self.held = Some(code);
                    self.last_cell = Some(cell);
                    self.send(report(code, modifiers, false, cell));
                }
                egui::Event::PointerButton {
                    button: egui::PointerButton::Primary,
                    pressed: false,
                    ..
                } if self.local => {
                    // The end of the selection the window itself made.
                    self.local = false;
                }
                egui::Event::PointerButton {
                    pos,
                    button,
                    pressed: false,
                    modifiers,
                } if self.held == Some(button_code(button)) => {
                    let cell = cell_at(pos, rect.min, self.cell, self.size);
                    self.held = None;
                    self.send(report(button_code(button), modifiers, true, cell));
                }
                egui::Event::PointerMoved(pos) if drag => {
                    let cell = cell_at(pos, rect.min, self.cell, self.size);
                    if self.last_cell == Some(cell) {
                        continue;
                    }
                    // A drag reports the held button; plain motion only when the program asked for all of it.
                    let code = match self.held {
                        Some(code) => code,
                        None if motion && text.contains(pos) => 3,
                        None => continue,
                    };
                    self.last_cell = Some(cell);
                    self.send(report(code + 32, ui.input(|i| i.modifiers), false, cell));
                }
                _ => {}
            }
        }
        // A press with Shift is the window's own selection, even with the program having the mouse.
        !local
    }

    /// A click takes the keyboard; a drag selects, a double click selects a word.
    fn mouse(&mut self, ui: &egui::Ui, resp: &egui::Response, origin: egui::Pos2) {
        let primary = egui::PointerButton::Primary;
        let at = |pos| point_at(pos, origin, self.cell, self.size);
        if resp.clicked() || resp.drag_started_by(primary) {
            resp.request_focus();
        }
        let (press, now) = ui.input(|i| (i.pointer.press_origin(), i.pointer.interact_pos()));
        if resp.triple_clicked() {
            // The whole line, as in every terminal.
            if let Some((point, side)) = now.map(at) {
                self.select(point, side, SelectionType::Lines);
            }
        } else if resp.double_clicked() {
            if let Some((point, side)) = now.map(at) {
                self.select(point, side, SelectionType::Semantic);
            }
        } else if resp.drag_started_by(primary) {
            if let Some((point, side)) = press.or(now).map(at) {
                // Alt drags a rectangle of columns, as in other terminals.
                let kind = if ui.input(|i| i.modifiers.alt) {
                    SelectionType::Block
                } else {
                    SelectionType::Simple
                };
                self.select(point, side, kind);
            }
        } else if resp.dragged_by(primary) {
            if let Some((point, side)) = now.map(at) {
                self.select_to(point, side);
            }
        } else if resp.clicked_by(egui::PointerButton::Middle) {
            // The middle button pastes, as terminals do; the window has the clipboard, not X's primary selection.
            ui.ctx()
                .send_viewport_cmd(egui::ViewportCommand::RequestPaste);
        } else if resp.clicked() {
            self.clear_selection();
        }
    }

    /// The wheel scrolls tmux's history (its mouse mode: brasa's tmux.conf turns it on).
    fn wheel(&self, ui: &egui::Ui, rect: egui::Rect, cell: egui::Vec2) -> bool {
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
        if dy == 0.0 {
            return false;
        }
        let lines = (dy.abs().round() as u32).clamp(1, 10);
        if !self.mouse_on() {
            // tmux without "set -g mouse on" never asked for mouse events: the window scrolls its history
            // itself, in copy mode (-e: it ends by itself at the bottom).
            self.scroll_history(dy > 0.0, lines);
            return true;
        }
        let at = pos.unwrap_or(rect.min) - rect.min;
        // Over the scroll bar or the margin the pointer is past the text: tmux ignores a spot outside its pane.
        let col = ((at.x / cell.x).max(0.0) as u32 + 1).min(self.size.0 as u32);
        let row = ((at.y / cell.y).max(0.0) as u32 + 1).min(self.size.1 as u32);
        let button = if dy > 0.0 { 64 } else { 65 };
        let event = format!("\x1b[<{button};{col};{row}M").repeat(lines as usize);
        self.send(event.into_bytes());
        true
    }

    /// The scroll bar on the right edge, as in VS Code: the thumb is where the screen is in tmux's history,
    /// brighter under the pointer; drag it, or click the track to go there. Shown only when there is a
    /// history to scroll.
    fn scrollbar(&mut self, ui: &egui::Ui, rect: egui::Rect, id: egui::Id) {
        let rows = self.size.1;
        let Some(hist) = self.history else {
            return;
        };
        let Some((top, len)) = thumb(&hist, rows) else {
            return;
        };
        let track = Self::track(rect);
        let bar = ui.interact(track, id.with("scrollbar"), egui::Sense::click_and_drag());
        let at = |p: egui::Pos2| (p.y - track.top()) / track.height();
        if bar.drag_started() || bar.clicked() {
            // Grabbing the thumb keeps the spot grabbed; the track elsewhere centres the thumb on the pointer.
            let origin = ui.input(|i| i.pointer.press_origin());
            if let Some(f) = origin.or(bar.interact_pointer_pos()).map(at) {
                self.grab = if (top..=top + len).contains(&f) {
                    f - top
                } else {
                    len / 2.0
                };
            }
        }
        let pressed = bar.dragged() || bar.drag_started() || bar.clicked();
        if pressed && let Some(p) = bar.interact_pointer_pos() {
            let want = position_at(&hist, rows, at(p) - self.grab);
            if want != hist.position {
                self.scroll_to(want);
                self.history = Some(History {
                    position: want,
                    ..hist
                });
            }
        }
        if bar.drag_stopped() || bar.clicked() {
            self.history_at = Instant::now() - HISTORY_EVERY + HISTORY_AFTER_WHEEL;
        }
        let (top, len) = self
            .history
            .and_then(|h| thumb(&h, rows))
            .unwrap_or((top, len));
        let (track_alpha, thumb_alpha) = match (bar.dragged(), bar.hovered()) {
            (true, _) => (24, 170),
            (_, true) => (20, 120),
            _ => (8, 70),
        };
        let p = ui.painter_at(rect);
        p.rect_filled(track, 0.0, Color32::from_white_alpha(track_alpha));
        let h = track.height();
        let thumb = egui::Rect::from_min_max(
            egui::pos2(track.left() + 2.0, track.top() + top * h),
            egui::pos2(track.right() - 2.0, track.top() + (top + len) * h),
        );
        p.rect_filled(thumb, 3.0, Color32::from_white_alpha(thumb_alpha));
    }

    /// Scrolls the session's history LINES up or down with tmux's copy mode.
    fn scroll_history(&self, up: bool, lines: u32) {
        if self.loose {
            return;
        }
        let target = format!("={}:", self.session);
        let n = lines.to_string();
        if up {
            let _ = self.tmux(&["copy-mode", "-e", "-t", &target]);
        }
        // Down, outside copy mode: tmux says "not in a mode", which is nothing to do.
        let command = if up { "scroll-up" } else { "scroll-down" };
        let _ = self.tmux(&["send-keys", "-t", &target, "-X", "-N", &n, command]);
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
        let term = self.term.lock();
        let content = term.renderable_content();
        // A program may have changed the colors (OSC 4, 10, 11); what it did not touch stays ours.
        let screen =
            themed(AnsiColor::Named(NamedColor::Background), content.colors).unwrap_or(SCREEN);
        let text_color =
            themed(AnsiColor::Named(NamedColor::Foreground), content.colors).unwrap_or(TEXT);
        p.rect_filled(rect, 0.0, screen);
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
            let (mut fg, mut bg) = (
                themed(c.fg, content.colors).unwrap_or(text_color),
                themed(c.bg, content.colors),
            );
            if c.flags.contains(Flags::INVERSE) {
                (fg, bg) = (bg.unwrap_or(screen), Some(fg));
            }
            if content.selection.is_some_and(|s| s.contains(c.point)) {
                (fg, bg) = (Color32::WHITE, Some(SELECTION));
            }
            let text = if c.flags.contains(Flags::HIDDEN) {
                " ".to_string()
            } else {
                cell_text(c.cell)
            };
            let line = c.point.line.0;
            let col = c.point.column.0;
            let style = Style::of(c.flags);
            let solo = c.flags.contains(Flags::WIDE_CHAR) || c.cell.zerowidth().is_some();
            if !run.joins(line, col, fg, bg, style, solo) {
                run.draw(&p, at(run.line, run.col), cell, font);
                run = Run {
                    line,
                    col,
                    fg,
                    bg,
                    style,
                    text: String::new(),
                    cells: 0,
                    solo,
                };
            }
            run.text.push_str(&shown(&text));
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
            let (r, filled) = cursor_look(cursor.shape, r, focused);
            if filled {
                p.rect_filled(r, 0.0, CURSOR.gamma_multiply(0.7));
            } else {
                p.rect_stroke(
                    r,
                    0.0,
                    egui::Stroke::new(1.0, CURSOR),
                    egui::StrokeKind::Inside,
                );
            }
            if focused {
                // Where the input method puts its candidate window.
                ui.output_mut(|o| {
                    o.ime = Some(egui::output::IMEOutput {
                        purpose: egui::IMEPurpose::Terminal,
                        rect,
                        cursor_rect: egui::Rect::from_min_size(r.min, egui::vec2(2.0, cell.y)),
                        should_interrupt_composition: false,
                    });
                });
                if !self.preedit.is_empty() {
                    let galley =
                        p.layout_no_wrap(self.preedit.clone(), font.clone(), Color32::WHITE);
                    let area = egui::Rect::from_min_size(r.min, galley.size());
                    p.rect_filled(area, 0.0, SCREEN);
                    p.galley(r.min, galley, Color32::WHITE);
                    p.line_segment(
                        [area.left_bottom(), area.right_bottom()],
                        egui::Stroke::new(1.0, CURSOR),
                    );
                }
            }
        }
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
        egui::Event::Ime(egui::ImeEvent::Commit(text)) if !text.is_empty() => {
            Some(text.as_bytes().to_vec())
        }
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

/// How xterm writes the keys that carry a modifier: the final letter of `CSI 1 ; P X` (cursor keys, Home,
/// End, F1 to F4) or the number of `CSI N ; P ~` (the editing keys and F5 to F12).
enum Seq {
    Letter(char),
    Tilde(u8),
}

fn sequence(key: Key) -> Option<Seq> {
    Some(match key {
        Key::ArrowUp => Seq::Letter('A'),
        Key::ArrowDown => Seq::Letter('B'),
        Key::ArrowRight => Seq::Letter('C'),
        Key::ArrowLeft => Seq::Letter('D'),
        Key::Home => Seq::Letter('H'),
        Key::End => Seq::Letter('F'),
        Key::F1 => Seq::Letter('P'),
        Key::F2 => Seq::Letter('Q'),
        Key::F3 => Seq::Letter('R'),
        Key::F4 => Seq::Letter('S'),
        Key::Insert => Seq::Tilde(2),
        Key::Delete => Seq::Tilde(3),
        Key::PageUp => Seq::Tilde(5),
        Key::PageDown => Seq::Tilde(6),
        Key::F5 => Seq::Tilde(15),
        Key::F6 => Seq::Tilde(17),
        Key::F7 => Seq::Tilde(18),
        Key::F8 => Seq::Tilde(19),
        Key::F9 => Seq::Tilde(20),
        Key::F10 => Seq::Tilde(21),
        Key::F11 => Seq::Tilde(23),
        Key::F12 => Seq::Tilde(24),
        _ => return None,
    })
}

fn key_bytes(key: Key, m: Modifiers, app_cursor: bool) -> Option<Vec<u8>> {
    if let Some(seq) = sequence(key) {
        // The modifier parameter: 1 + shift + 2 alt + 4 ctrl. Alt is part of it, not an ESC in front.
        let param = 1 + m.shift as u8 + 2 * m.alt as u8 + 4 * m.ctrl as u8;
        let text = match (seq, param) {
            (Seq::Letter(c), 1) if matches!(key, Key::F1 | Key::F2 | Key::F3 | Key::F4) => {
                format!("\x1bO{c}")
            }
            (Seq::Letter(c), 1) if app_cursor && !matches!(key, Key::Home | Key::End) => {
                format!("\x1bO{c}")
            }
            (Seq::Letter(c), 1) => format!("\x1b[{c}"),
            (Seq::Letter(c), p) => format!("\x1b[1;{p}{c}"),
            (Seq::Tilde(n), 1) => format!("\x1b[{n}~"),
            (Seq::Tilde(n), p) => format!("\x1b[{n};{p}~"),
        };
        return Some(text.into_bytes());
    }
    let bytes = match key {
        Key::Enter => vec![b'\r'],
        Key::Backspace if m.ctrl => vec![0x08],
        Key::Backspace => vec![0x7f],
        Key::Tab if m.shift => b"\x1b[Z".to_vec(),
        Key::Tab => vec![b'\t'],
        Key::Escape => vec![0x1b],
        Key::Space if m.ctrl => vec![0x00],
        // Ctrl with a symbol, as on a terminal keyboard: Ctrl+[ is Escape, Ctrl+/ and Ctrl+- are 0x1f.
        Key::Num2 if m.ctrl => vec![0x00],
        Key::OpenBracket if m.ctrl => vec![0x1b],
        Key::Backslash if m.ctrl => vec![0x1c],
        Key::CloseBracket if m.ctrl => vec![0x1d],
        Key::Num6 if m.ctrl => vec![0x1e],
        Key::Minus | Key::Slash if m.ctrl => vec![0x1f],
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

/// The xterm code of a mouse button: left 0, middle 1, right 2 (other buttons count as the left one).
fn button_code(button: egui::PointerButton) -> u8 {
    match button {
        egui::PointerButton::Middle => 1,
        egui::PointerButton::Secondary => 2,
        _ => 0,
    }
}

/// The 1-based cell (column, row) under POS in a terminal drawn from ORIGIN, the nearest one if POS is outside.
fn cell_at(pos: egui::Pos2, origin: egui::Pos2, cell: egui::Vec2, size: (u16, u16)) -> (u32, u32) {
    let at = pos - origin;
    let col = ((at.x / cell.x).max(0.0) as u32 + 1).min(size.0 as u32);
    let row = ((at.y / cell.y).max(0.0) as u32 + 1).min(size.1 as u32);
    (col, row)
}

/// The SGR mouse report of xterm: `CSI < code ; col ; row M` for a press or motion, `m` for a release; the
/// code is the button (plus 32 for motion) plus 4 for Shift, 8 for Alt and 16 for Ctrl.
fn report(code: u8, m: Modifiers, release: bool, (col, row): (u32, u32)) -> Vec<u8> {
    let code = code + 4 * m.shift as u8 + 8 * m.alt as u8 + 16 * m.ctrl as u8;
    let end = if release { 'm' } else { 'M' };
    format!("\x1b[<{code};{col};{row}{end}").into_bytes()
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

/// The color the window shows for INDEX, as a terminal reports it: 0 to 255 the palette, then the
/// foreground, background and cursor (the numbers alacritty gives its named colors).
fn color_rgb(index: usize) -> Option<Rgb> {
    let c = match index {
        0..=255 => palette(index as u8),
        i if i == NamedColor::Foreground as usize => TEXT,
        i if i == NamedColor::Background as usize => SCREEN,
        i if i == NamedColor::Cursor as usize => CURSOR,
        _ => return None,
    };
    Some(Rgb {
        r: c.r(),
        g: c.g(),
        b: c.b(),
    })
}

/// Like [`color`], but a color the program changed (OSC 4, 10, 11: COLORS holds the changes) wins.
fn themed(c: AnsiColor, colors: &alacritty_terminal::term::color::Colors) -> Option<Color32> {
    let changed = match c {
        AnsiColor::Spec(_) => None,
        AnsiColor::Indexed(i) => colors[i as usize],
        AnsiColor::Named(n) => colors[n],
    };
    match changed {
        Some(Rgb { r, g, b }) => Some(Color32::from_rgb(r, g, b)),
        None => color(c),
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
/// PATH as a shell reads it: bare when nothing in it needs care, else in single quotes (a quote in it
/// as '\''), so no name can run anything or split in two.
pub fn quote_path(path: &str) -> String {
    let plain = |c: char| c.is_ascii_alphanumeric() || "_-./+,:@%=".contains(c);
    if !path.is_empty() && path.chars().all(plain) {
        return path.to_string();
    }
    format!("'{}'", path.replace('\'', "'\\''"))
}

/// What dropping FILES types in: each path quoted and followed by a space, so the next thing typed or
/// dropped does not stick to it.
pub fn dropped_text(files: &[PathBuf]) -> String {
    files
        .iter()
        .map(|f| format!("{} ", quote_path(&f.to_string_lossy())))
        .collect()
}

pub fn fit(size: egui::Vec2, cell: egui::Vec2) -> (u16, u16) {
    let count = |space: f32, step: f32, least: u16| {
        let n = (space / step.max(1.0)).floor();
        (n.clamp(0.0, u16::MAX as f32) as u16).max(least)
    };
    (count(size.x, cell.x, 2), count(size.y, cell.y, 1))
}

/// How long tmux's history of a pane is, and how many lines up from the live screen the view is.
#[derive(Debug, PartialEq, Clone, Copy)]
pub struct History {
    pub size: u32,
    pub position: u32,
}

/// Reads "history_size,scroll_position,pane_in_mode" as tmux prints it (the position is empty outside
/// copy mode: the live screen, 0).
pub fn parse_history(out: &str) -> Option<History> {
    let mut fields = out.trim().split(',');
    let size = fields.next()?.parse().ok()?;
    let position = match fields.next()? {
        "" => 0,
        n => n.parse().ok()?,
    };
    Some(History { size, position })
}

/// The thumb's length as a fraction of the track: as long as the screen is of the whole text, but never
/// too small to see and to hit.
fn thumb_len(h: &History, rows: u16) -> f32 {
    (rows as f32 / (h.size as f32 + rows as f32)).max(MIN_THUMB)
}

/// The bar's thumb as fractions of the track, (top, length): as long as the screen is of the whole text,
/// at the bottom on the live screen and at the top at the oldest line. None with no history.
pub fn thumb(h: &History, rows: u16) -> Option<(f32, f32)> {
    if h.size == 0 {
        return None;
    }
    let len = thumb_len(h, rows);
    let up = h.position.min(h.size) as f32 / h.size as f32;
    Some(((1.0 - len) * (1.0 - up), len))
}

/// The inverse of `thumb`: how many lines up from the live screen the view is when the thumb's top is at
/// TOP (a fraction of the track; outside it, the nearest end).
pub fn position_at(h: &History, rows: u16, top: f32) -> u32 {
    if h.size == 0 {
        return 0;
    }
    let room = 1.0 - thumb_len(h, rows);
    let up = 1.0 - (top / room).clamp(0.0, 1.0);
    (up * h.size as f32).round() as u32
}

/// The font size when the program starts, and the range Ctrl+wheel and Ctrl+plus/minus keep it in.
const FONT_DEFAULT: f32 = 13.0;
const FONT_MIN: f32 = 8.0;
const FONT_MAX: f32 = 32.0;

/// What a zoom gesture asks for.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Zoom {
    In,
    Out,
    Reset,
}

/// The size after a gesture, kept inside the range.
fn zoomed(size: f32, by: Zoom) -> f32 {
    match by {
        Zoom::In => (size + 1.0).min(FONT_MAX),
        Zoom::Out => (size - 1.0).max(FONT_MIN),
        Zoom::Reset => FONT_DEFAULT,
    }
}

/// The zoom a Ctrl key press means: plus (or equals, which is plus without Shift), minus, zero.
fn zoom_key(key: egui::Key, ctrl: bool) -> Option<Zoom> {
    if !ctrl {
        return None;
    }
    match key {
        egui::Key::Plus | egui::Key::Equals => Some(Zoom::In),
        egui::Key::Minus => Some(Zoom::Out),
        egui::Key::Num0 => Some(Zoom::Reset),
        _ => None,
    }
}

/// The font size in use, shared by every terminal of the window (kept in egui's memory, not on disk).
/// Reads and applies the zoom gestures of this frame; they are taken from the input so that neither the
/// program (Ctrl+minus is a control code) nor egui's own whole-window zoom sees them.
/// Keys count while the terminal has focus (FOCUSED); the wheel only over it (OVER).
fn zoom_size(ui: &egui::Ui, focused: bool, over: bool) -> f32 {
    let id = egui::Id::unique("brasa-terminal-font-size");
    let mut size = ui
        .ctx()
        .data(|d| d.get_temp::<f32>(id))
        .unwrap_or(FONT_DEFAULT);
    let mut changes = Vec::new();
    ui.input_mut(|i| {
        i.events.retain(|e| {
            let by = match e {
                egui::Event::Key {
                    key,
                    pressed: true,
                    modifiers,
                    ..
                } if focused => zoom_key(*key, modifiers.ctrl || modifiers.command),
                egui::Event::MouseWheel {
                    delta, modifiers, ..
                } if over && (modifiers.ctrl || modifiers.command) && delta.y != 0.0 => {
                    Some(if delta.y > 0.0 { Zoom::In } else { Zoom::Out })
                }
                _ => None,
            };
            if let Some(by) = by {
                changes.push(by);
            }
            by.is_none()
        });
    });
    for by in changes {
        size = zoomed(size, by);
    }
    ui.ctx().data_mut(|d| d.insert_temp(id, size));
    size
}

/// How long the bell's flash stays on the screen.
const BELL_FLASH: Duration = Duration::from_millis(250);

/// The white laid over the screen ELAPSED after the bell rang: faint, fading out; 0 once it is over.
fn bell_flash(elapsed: Duration) -> u8 {
    if elapsed >= BELL_FLASH {
        return 0;
    }
    let left = 1.0 - elapsed.as_secs_f32() / BELL_FLASH.as_secs_f32();
    (60.0 * left).ceil() as u8
}

/// What to tell the program when focus is NOW and it was WAS before (none: never told): CSI I when it
/// is gained, CSI O when lost; nothing when the program did not ask (ON), when nothing changed, or at the
/// start while the window is not focused (the program assumes it is not).
fn focus_report(was: Option<bool>, now: bool, on: bool) -> Option<&'static [u8]> {
    if !on || was.unwrap_or(false) == now {
        return None;
    }
    Some(if now { b"\x1b[I" } else { b"\x1b[O" })
}

/// The cursor's rectangle in the cell R and whether it is filled: a block (solid while focused, an outline
/// otherwise), a bar at the left or a line at the bottom (both solid), or the outline a program asks for.
fn cursor_look(shape: CursorShape, r: egui::Rect, focused: bool) -> (egui::Rect, bool) {
    match shape {
        CursorShape::Beam => (r.with_max_x(r.min.x + 2.0_f32.min(r.width())), true),
        CursorShape::Underline => (r.with_min_y(r.max.y - 2.0_f32.min(r.height())), true),
        CursorShape::HollowBlock => (r, false),
        _ => (r, focused),
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use egui::Event;
    use std::path::PathBuf;
    use std::process::Command;
    use std::time::{Duration, Instant};

    /// A tmux server of the test's own (its own TMUX_TMPDIR), killed with the value.
    pub(crate) struct Server {
        dir: PathBuf,
        pub(crate) env: Vec<(String, String)>,
    }

    impl Server {
        pub(crate) fn new(test: &str) -> Server {
            let dir =
                std::env::temp_dir().join(format!("brasa-term-{test}-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(&dir).unwrap();
            let env = vec![("TMUX_TMPDIR".to_string(), dir.display().to_string())];
            Server { dir, env }
        }

        pub(crate) fn tmux(&self, args: &[&str]) -> String {
            let out = Command::new("tmux")
                .args(args)
                .envs(self.env.iter().cloned())
                .env_remove("TMUX")
                .output()
                .unwrap();
            String::from_utf8_lossy(&out.stdout).into_owned()
        }

        /// A session running a plain sh that first prints GREETING.
        pub(crate) fn session(&self, name: &str, greeting: &str) {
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

    #[test]
    fn a_loose_terminal_never_asks_tmux_to_search_or_scroll() {
        // A tmux that cannot be found: asking it for anything is an error.
        let env = [("PATH".to_string(), "/nonexistent".to_string())];
        let mut t = Terminal::shell("/bin/sh", "/tmp", &[], (80, 24), None).unwrap();
        t.env = env.to_vec();
        for how in [Search::Find("x".into()), Search::Next, Search::Stop] {
            assert_eq!(t.search(&how), Ok(()), "{how:?}");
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

    /// Types `seq 1 200` and waits until the last number is a line of its own: the command line the shell
    /// echoes already holds "200", so waiting for that text alone returns before anything was printed.
    fn print_200_lines(t: &Terminal) {
        t.send(b"seq 1 200\r".to_vec());
        until("the output", t, |x| x.lines().any(|l| l.trim() == "200"));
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
    fn a_search_match_is_marked_on_the_window_screen() {
        let s = Server::new("search-mark");
        s.session("one", "hello-from-one");
        let t = Terminal::attach("one", &s.env, (80, 24), None).unwrap();
        until("the session's screen", &t, |x| x.contains("hello-from-one"));
        // The background of the first cells of the first line, as the window received them.
        let backgrounds = |t: &Terminal| -> Vec<alacritty_terminal::vte::ansi::Color> {
            let term = t.term.lock();
            (0..5)
                .map(|c| term.grid()[Point::new(Line(0), Column(c))].bg)
                .collect()
        };
        let before = backgrounds(&t);
        t.search(&Search::Find("hello".into())).unwrap();
        let start = Instant::now();
        while backgrounds(&t) == before {
            assert!(
                start.elapsed() < Duration::from_secs(10),
                "no mark on the match: {:?}",
                backgrounds(&t)
            );
            std::thread::sleep(Duration::from_millis(50));
        }
        let after = backgrounds(&t);
        assert!(
            after.iter().all(|c| *c == after[0]) && after[0] != before[0],
            "the five letters of the match share a new background: {after:?}"
        );
    }

    /// A file the desktop dropped on the window.
    #[derive(Debug)]
    struct Dropped(PathBuf);

    impl egui::DroppedFile for Dropped {
        fn path(&self) -> &std::path::Path {
            &self.0
        }
        fn bytes(&self) -> Result<Vec<u8>, String> {
            Err("not read here".into())
        }
    }

    #[test]
    fn a_dropped_path_is_quoted_as_a_terminal_does() {
        assert_eq!(quote_path("/home/u/pic.png"), "/home/u/pic.png");
        assert_eq!(
            quote_path("/home/u/Screenshot from 2026-12-07 20-45-46.png"),
            "'/home/u/Screenshot from 2026-12-07 20-45-46.png'"
        );
        assert_eq!(quote_path("/tmp/it's.png"), "'/tmp/it'\\''s.png'");
        // Nothing in a name can run: the shell reads it all inside the quotes.
        assert_eq!(quote_path("/tmp/a;rm -rf x"), "'/tmp/a;rm -rf x'");
        assert_eq!(quote_path("/tmp/$(id).png"), "'/tmp/$(id).png'");
        assert_eq!(quote_path("/tmp/`id`"), "'/tmp/`id`'");
        assert_eq!(quote_path(""), "''");
    }

    #[test]
    fn dropped_files_become_their_paths_with_a_space_after_each() {
        let paths = [PathBuf::from("/a/b.png"), PathBuf::from("/c d/e.png")];
        assert_eq!(dropped_text(&paths), "/a/b.png '/c d/e.png' ");
        assert_eq!(dropped_text(&[]), "");
    }

    #[test]
    fn a_file_dropped_on_the_screen_types_its_path() {
        use egui_kittest::Harness;
        use egui_kittest::kittest::Queryable;
        let s = Server::new("drop");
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
        h.hover_at(r.center());
        h.step();
        h.input_mut()
            .dropped_files
            .push(Arc::new(Dropped(PathBuf::from(
                "/tmp/Screenshot from 2026.png",
            ))));
        h.step();
        until("the path on the screen", h.state(), |x| {
            x.contains("'/tmp/Screenshot from 2026.png'")
        });
    }

    #[test]
    fn reads_the_history_position_tmux_prints() {
        // history_size, scroll_position (empty outside copy mode), pane_in_mode
        assert_eq!(
            parse_history("120,,0\n"),
            Some(History {
                size: 120,
                position: 0
            })
        );
        assert_eq!(
            parse_history("120,30,1"),
            Some(History {
                size: 120,
                position: 30
            })
        );
        assert_eq!(parse_history(""), None);
        assert_eq!(parse_history("no,thing"), None);
    }

    #[test]
    fn the_thumb_is_where_the_screen_is_in_the_history() {
        let at = |size, position, rows| thumb(&History { size, position }, rows);
        // Nothing to scroll: no bar.
        assert_eq!(at(0, 0, 24), None);
        // At the bottom (the live screen): the thumb touches the bottom, 24 of 124 lines tall.
        let (top, len) = at(100, 0, 24).unwrap();
        assert!((len - 24.0 / 124.0).abs() < 1e-6);
        assert!((top + len - 1.0).abs() < 1e-6);
        // At the very top of the history: the thumb touches the top.
        let (top, _) = at(100, 100, 24).unwrap();
        assert!(top.abs() < 1e-6);
        // In between it moves up as the position grows.
        let (a, _) = at(100, 20, 24).unwrap();
        let (b, _) = at(100, 60, 24).unwrap();
        assert!(b < a);
        // A position past the history (tmux counts differently at times) stays on the track.
        let (top, len) = at(100, 500, 24).unwrap();
        assert!(top >= 0.0 && top + len <= 1.0 + 1e-6);
        // Huge history: the thumb stays big enough to see and to hit.
        let (_, len) = at(1_000_000, 0, 24).unwrap();
        assert!(len >= MIN_THUMB);
    }

    /// The tmux scroll position of the session's pane: (in copy mode, lines up from the bottom).
    fn scrolled(s: &Server) -> (bool, u32) {
        let out = s.tmux(&[
            "display",
            "-p",
            "-t",
            "=one:",
            "#{pane_in_mode} #{scroll_position}",
        ]);
        let mut f = out.split_whitespace();
        let in_mode = f.next() == Some("1");
        (in_mode, f.next().and_then(|n| n.parse().ok()).unwrap_or(0))
    }

    fn wheel_event(lines: f32) -> Event {
        Event::MouseWheel {
            unit: egui::MouseWheelUnit::Line,
            delta: egui::vec2(0.0, lines),
            phase: egui::TouchPhase::Move,
            source: egui::MouseWheelSource::Wheel,
            modifiers: Modifiers::NONE,
        }
    }

    #[test]
    fn dragging_the_thumb_maps_back_to_a_position_in_the_history() {
        let h = |size, position| History { size, position };
        for (size, position) in [(100, 0), (100, 100), (100, 37), (5000, 1234), (1, 1)] {
            let hist = h(size, position);
            let (top, _) = thumb(&hist, 24).unwrap();
            assert_eq!(position_at(&hist, 24, top), position, "round trip {hist:?}");
        }
        // Past either end of the track stays on it.
        assert_eq!(
            position_at(&h(100, 0), 24, -0.5),
            100,
            "above the track: the oldest line"
        );
        assert_eq!(
            position_at(&h(100, 0), 24, 2.0),
            0,
            "below it: the live screen"
        );
        assert_eq!(position_at(&h(0, 0), 24, 0.5), 0, "nothing to scroll");
    }

    #[test]
    fn the_session_scrolls_to_a_line_of_its_history() {
        let s = Server::new("scroll-to");
        s.session("one", "hello-from-one");
        let t = Terminal::attach("one", &s.env, (80, 24), None).unwrap();
        until("the session's screen", &t, |x| x.contains("hello-from-one"));
        print_200_lines(&t);
        t.scroll_to(50);
        assert_eq!(scrolled(&s), (true, 50));
        t.scroll_to(120);
        assert_eq!(scrolled(&s), (true, 120));
        // The live screen: copy mode ends.
        t.scroll_to(0);
        assert_eq!(scrolled(&s), (false, 0));
        // Past the oldest line it stops at the oldest.
        t.scroll_to(1_000_000);
        let (in_mode, up) = scrolled(&s);
        assert!(in_mode && up > 100 && up < 1_000_000, "{up}");
    }

    /// A window on the terminal of a session with 200 lines printed, after the first frame that reads the history.
    fn scrolled_window(s: &Server) -> egui_kittest::Harness<'static, Terminal> {
        use egui_kittest::Harness;
        let t = Terminal::attach("one", &s.env, (80, 24), None).unwrap();
        until("the session's screen", &t, |x| x.contains("hello-from-one"));
        print_200_lines(&t);
        if s.tmux(&["show", "-gv", "mouse"]).trim() == "on" {
            let start = Instant::now();
            while !t.mouse_on() {
                assert!(start.elapsed() < Duration::from_secs(10), "no mouse mode");
                std::thread::sleep(Duration::from_millis(50));
            }
        }
        let mut h = Harness::builder()
            .with_size(egui::vec2(640.0, 400.0))
            .build_ui_state(|ui, t: &mut Terminal| _ = t.show(ui, "Terminal"), t);
        h.step();
        h.step();
        h
    }

    /// The bar's track, at the right edge of the terminal's rectangle.
    fn track_of(h: &egui_kittest::Harness<'static, Terminal>) -> egui::Rect {
        use egui_kittest::kittest::Queryable;
        let r = h.get_by_label("Terminal").rect();
        Terminal::track(r)
    }

    #[test]
    fn dragging_the_thumb_scrolls_the_history() {
        let s = Server::new("bar-drag");
        s.session("one", "hello-from-one");
        let mut h = scrolled_window(&s);
        let track = track_of(&h);
        let (top, len) = thumb(&h.state().history.unwrap(), h.state().size.1).unwrap();
        // At the bottom: the thumb touches the end of the track. Grab its middle and pull to the top.
        let grab = egui::pos2(
            track.center().x,
            track.top() + (top + len / 2.0) * track.height(),
        );
        h.hover_at(grab);
        h.step();
        h.drag_at(grab);
        h.step();
        for y in [0.6, 0.3, 0.0] {
            h.hover_at(egui::pos2(
                track.center().x,
                track.top() + y * track.height(),
            ));
            h.step();
        }
        h.drop_at(egui::pos2(track.center().x, track.top()));
        h.step();
        let (in_mode, up) = scrolled(&s);
        let size = h.state().history.unwrap().size;
        assert!(
            in_mode && up + 3 >= size,
            "at the top of the history: {up} of {size}"
        );
        // The drag did not select text in the terminal.
        assert_eq!(h.state().selection_text(), None);
    }

    #[test]
    fn clicking_the_track_jumps_there() {
        let s = Server::new("bar-click");
        s.session("one", "hello-from-one");
        let mut h = scrolled_window(&s);
        let track = track_of(&h);
        // A click in the upper part of the track, away from the thumb (it is at the bottom).
        let at = egui::pos2(track.center().x, track.top() + 0.2 * track.height());
        h.hover_at(at);
        h.step();
        h.drag_at(at);
        h.step();
        h.drop_at(at);
        h.step();
        let (in_mode, up) = scrolled(&s);
        let size = h.state().history.unwrap().size;
        assert!(in_mode && up > size / 2, "jumped up: {up} of {size}");
    }

    #[test]
    fn the_wheel_scrolls_history_even_when_tmux_has_the_mouse_off() {
        let s = Server::new("wheel-off");
        s.session("one", "hello-from-one");
        let mut h = scrolled_window(&s);
        assert!(!h.state().mouse_on());
        let track = track_of(&h);
        h.hover_at(egui::pos2(track.left() - 100.0, track.center().y));
        h.step();
        h.event(wheel_event(3.0));
        h.step();
        let (in_mode, up) = scrolled(&s);
        assert!(
            in_mode && up > 0,
            "up: in copy mode {in_mode}, {up} lines up"
        );
        // And back down, to the bottom, where copy mode ends by itself.
        for _ in 0..2 {
            h.event(wheel_event(-30.0));
            h.step();
        }
        assert_eq!(scrolled(&s), (false, 0), "back at the bottom");
    }

    #[test]
    fn zoom_steps_stay_inside_the_range_and_zero_resets() {
        assert_eq!(zoomed(13.0, Zoom::In), 14.0);
        assert_eq!(zoomed(13.0, Zoom::Out), 12.0);
        assert_eq!(zoomed(FONT_MAX, Zoom::In), FONT_MAX);
        assert_eq!(zoomed(FONT_MIN, Zoom::Out), FONT_MIN);
        assert_eq!(zoomed(20.0, Zoom::Reset), FONT_DEFAULT);
        assert_eq!(zoom_key(Key::Plus, true), Some(Zoom::In));
        assert_eq!(zoom_key(Key::Equals, true), Some(Zoom::In));
        assert_eq!(zoom_key(Key::Minus, true), Some(Zoom::Out));
        assert_eq!(zoom_key(Key::Num0, true), Some(Zoom::Reset));
        assert_eq!(
            zoom_key(Key::Minus, false),
            None,
            "without Ctrl it is a plain key"
        );
        assert_eq!(zoom_key(Key::A, true), None);
    }

    #[test]
    fn ctrl_wheel_zooms_the_text_and_does_not_scroll() {
        let s = Server::new("zoom-wheel");
        s.session("one", "hello-from-one");
        let mut h = scrolled_window(&s);
        let before = h.state().cell;
        let track = track_of(&h);
        h.hover_at(egui::pos2(track.left() - 100.0, track.center().y));
        h.step();
        let mut e = wheel_event(1.0);
        if let Event::MouseWheel { modifiers, .. } = &mut e {
            *modifiers = Modifiers::CTRL;
        }
        h.event(e);
        h.step();
        h.step();
        assert!(
            h.state().cell.x > before.x,
            "bigger cells after Ctrl+wheel up"
        );
        assert_eq!(scrolled(&s), (false, 0), "and the history did not move");
    }

    #[test]
    fn ctrl_minus_zooms_out_instead_of_reaching_the_program() {
        let s = Server::new("zoom-key");
        s.session("one", "hello-from-one");
        let mut h = scrolled_window(&s);
        let before = h.state().cell;
        let track = track_of(&h);
        let at = egui::pos2(track.left() - 100.0, track.center().y);
        h.hover_at(at);
        h.step();
        h.drag_at(at);
        h.drop_at(at);
        h.step();
        h.key_press_modifiers(Modifiers::CTRL, Key::Minus);
        h.step();
        h.step();
        assert!(
            h.state().cell.x < before.x,
            "smaller cells after Ctrl+minus"
        );
    }

    #[test]
    fn the_wheel_over_the_bar_scrolls_too() {
        let s = Server::new("bar-wheel");
        s.session("one", "hello-from-one");
        s.tmux(&["set", "-g", "mouse", "on"]);
        let mut h = scrolled_window(&s);
        let track = track_of(&h);
        h.hover_at(track.center());
        h.step();
        h.event(wheel_event(3.0));
        h.step();
        // tmux handles the mouse event on its own time.
        let start = Instant::now();
        while scrolled(&s).1 == 0 {
            assert!(
                start.elapsed() < Duration::from_secs(5),
                "the wheel over the bar did not scroll"
            );
            std::thread::sleep(Duration::from_millis(50));
        }
    }

    #[test]
    fn the_history_comes_from_tmux() {
        let s = Server::new("history");
        s.session("one", "hello-from-one");
        let t = Terminal::attach("one", &s.env, (80, 24), None).unwrap();
        until("the session's screen", &t, |x| x.contains("hello-from-one"));
        // A short screen has nothing above it.
        assert_eq!(t.history().unwrap().size, 0);
        print_200_lines(&t);
        let h = t.history().unwrap();
        assert!(h.size > 100, "history of {} lines", h.size);
        assert_eq!(h.position, 0, "on the live screen");
        // The top of the history, in copy mode: the position is all of it.
        s.tmux(&["copy-mode", "-t", "=one:"]);
        s.tmux(&["send-keys", "-t", "=one:", "-X", "history-top"]);
        let h = t.history().unwrap();
        assert_eq!(h.position, h.size);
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
    fn modified_cursor_and_editing_keys_carry_the_modifier_as_xterm_does() {
        let m = |shift, alt, ctrl| Modifiers {
            shift,
            alt,
            ctrl,
            ..Modifiers::NONE
        };
        // The parameter is 1 + shift + 2 alt + 4 ctrl.
        let cases = [
            (Key::ArrowRight, m(false, false, true), "\x1b[1;5C"),
            (Key::ArrowLeft, m(false, false, true), "\x1b[1;5D"),
            (Key::ArrowLeft, m(false, true, false), "\x1b[1;3D"),
            (Key::ArrowUp, m(true, false, false), "\x1b[1;2A"),
            (Key::ArrowDown, m(true, true, true), "\x1b[1;8B"),
            (Key::Home, m(false, false, true), "\x1b[1;5H"),
            (Key::End, m(true, false, false), "\x1b[1;2F"),
            (Key::Delete, m(false, false, true), "\x1b[3;5~"),
            (Key::PageUp, m(false, true, false), "\x1b[5;3~"),
            (Key::PageDown, m(true, false, false), "\x1b[6;2~"),
            (Key::F1, m(false, false, true), "\x1b[1;5P"),
            (Key::F4, m(true, false, false), "\x1b[1;2S"),
            (Key::F5, m(false, false, true), "\x1b[15;5~"),
            (Key::F12, m(true, false, false), "\x1b[24;2~"),
        ];
        for (k, mods, want) in cases {
            assert_eq!(sent(key(k, mods)), Some(want.into()), "{k:?} {mods:?}");
        }
        // With the application cursor mode a modified arrow still uses the "[" form.
        let up = key(Key::ArrowUp, m(false, false, true));
        let app = Modes {
            app_cursor: true,
            bracketed: false,
            selection: false,
        };
        assert_eq!(bytes(input(&up, app)), Some(b"\x1b[1;5A".to_vec()));
    }

    #[test]
    fn ctrl_with_symbols_and_alt_with_backspace() {
        let ctrl = Modifiers::CTRL;
        let cases = [
            (Key::OpenBracket, 0x1b),
            (Key::Backslash, 0x1c),
            (Key::CloseBracket, 0x1d),
            (Key::Num6, 0x1e),
            (Key::Minus, 0x1f),
            (Key::Slash, 0x1f),
            (Key::Num2, 0x00),
            (Key::Backspace, 0x08),
        ];
        for (k, want) in cases {
            assert_eq!(sent(key(k, ctrl)), Some(vec![want]), "ctrl {k:?}");
        }
        assert_eq!(
            sent(key(Key::Backspace, Modifiers::ALT)),
            Some(vec![0x1b, 0x7f])
        );
        assert_eq!(
            sent(key(Key::Enter, Modifiers::ALT)),
            Some(vec![0x1b, b'\r'])
        );
        // Without Ctrl these keys arrive as text.
        assert_eq!(sent(key(Key::Minus, Modifiers::NONE)), None);
    }

    #[test]
    fn mouse_reports_follow_xterm_sgr() {
        let none = Modifiers::NONE;
        // Button, column, row (1-based), press or release.
        assert_eq!(report(0, none, false, (5, 3)), b"\x1b[<0;5;3M");
        assert_eq!(report(0, none, true, (5, 3)), b"\x1b[<0;5;3m");
        assert_eq!(report(1, none, false, (1, 1)), b"\x1b[<1;1;1M");
        assert_eq!(report(2, none, false, (80, 24)), b"\x1b[<2;80;24M");
        // Shift adds 4, Alt 8, Ctrl 16; motion adds 32.
        assert_eq!(report(0, Modifiers::CTRL, false, (2, 2)), b"\x1b[<16;2;2M");
        let sa = Modifiers {
            shift: true,
            alt: true,
            ..none
        };
        assert_eq!(report(0, sa, false, (2, 2)), b"\x1b[<12;2;2M");
        assert_eq!(report(32, none, false, (2, 2)), b"\x1b[<32;2;2M");
        assert_eq!(report(35, none, false, (2, 2)), b"\x1b[<35;2;2M");
    }

    #[test]
    fn a_pointer_position_is_a_cell_inside_the_text() {
        let origin = egui::pos2(10.0, 20.0);
        let cell = egui::vec2(8.0, 16.0);
        assert_eq!(
            cell_at(egui::pos2(10.0, 20.0), origin, cell, (80, 24)),
            (1, 1)
        );
        assert_eq!(
            cell_at(egui::pos2(26.5, 52.5), origin, cell, (80, 24)),
            (3, 3)
        );
        // Outside, as when a drag leaves the window: the nearest cell.
        assert_eq!(
            cell_at(egui::pos2(0.0, 0.0), origin, cell, (80, 24)),
            (1, 1)
        );
        assert_eq!(
            cell_at(egui::pos2(9999.0, 9999.0), origin, cell, (80, 24)),
            (80, 24)
        );
    }

    /// A session whose program asked for the mouse (press, release and drag, SGR) and echoes what it gets.
    fn mouse_window(s: &Server) -> egui_kittest::Harness<'static, Terminal> {
        use egui_kittest::Harness;
        s.tmux(&["set", "-g", "mouse", "on"]);
        let t = Terminal::attach("one", &s.env, (80, 24), None).unwrap();
        until("the session's screen", &t, |x| x.contains("hello-from-one"));
        t.send(b"printf '\\033[?1002h\\033[?1006h'; cat -v\r".to_vec());
        let start = Instant::now();
        while !t.mouse_on() {
            assert!(start.elapsed() < Duration::from_secs(10), "no mouse mode");
            std::thread::sleep(Duration::from_millis(50));
        }
        let mut h = Harness::builder()
            .with_size(egui::vec2(640.0, 400.0))
            .build_ui_state(|ui, t: &mut Terminal| _ = t.show(ui, "Terminal"), t);
        h.step();
        h.step();
        h
    }

    fn cell_center(h: &egui_kittest::Harness<'static, Terminal>, col: u16, row: u16) -> egui::Pos2 {
        use egui_kittest::kittest::Queryable;
        let r = h.get_by_label("Terminal").rect();
        let c = h.state().cell;
        r.min + egui::vec2((col as f32 - 0.5) * c.x, (row as f32 - 0.5) * c.y)
    }

    #[test]
    fn a_click_reaches_the_program_that_asked_for_the_mouse() {
        let s = Server::new("mouse-click");
        s.session("one", "hello-from-one");
        let mut h = mouse_window(&s);
        let at = cell_center(&h, 12, 7);
        h.hover_at(at);
        h.step();
        h.drag_at(at);
        h.step();
        h.drop_at(at);
        h.step();
        until("the press and the release", h.state(), |x| {
            x.contains("^[[<0;12;7M") && x.contains("^[[<0;12;7m")
        });
        // Nothing was selected in the window: the program has the mouse.
        assert_eq!(h.state().selection_text(), None);
    }

    #[test]
    fn a_drag_is_reported_as_motion_with_the_button_down() {
        let s = Server::new("mouse-drag");
        s.session("one", "hello-from-one");
        let mut h = mouse_window(&s);
        let from = cell_center(&h, 4, 5);
        h.hover_at(from);
        h.step();
        h.drag_at(from);
        h.step();
        for col in [6, 8, 10] {
            h.hover_at(cell_center(&h, col, 5));
            h.step();
        }
        h.drop_at(cell_center(&h, 10, 5));
        h.step();
        until("the drag", h.state(), |x| {
            x.contains("^[[<0;4;5M") && x.contains("^[[<32;10;5M") && x.contains("^[[<0;10;5m")
        });
    }

    #[test]
    fn a_click_on_the_scroll_bar_strip_does_not_reach_the_program() {
        let s = Server::new("mouse-bar");
        s.session("one", "hello-from-one");
        let mut h = mouse_window(&s);
        // The strip at the right edge, where the scroll bar sits.
        let strip = {
            use egui_kittest::kittest::Queryable;
            Terminal::track(h.get_by_label("Terminal").rect()).center()
        };
        h.hover_at(strip);
        h.step();
        h.drag_at(strip);
        h.step();
        h.drop_at(strip);
        h.step();
        // Then a click in the text, so there is a report to wait for: the strip's would have come first.
        let at = cell_center(&h, 5, 5);
        h.hover_at(at);
        h.step();
        h.drag_at(at);
        h.step();
        h.drop_at(at);
        h.step();
        until("the click in the text", h.state(), |x| {
            x.contains("^[[<0;5;5M")
        });
        assert!(
            !h.state().text().matches("^[[<0;").skip(2).any(|_| true),
            "only the click in the text was reported: {}",
            h.state().text()
        );
    }

    #[test]
    fn three_clicks_select_the_whole_line_and_two_a_word() {
        let s = Server::new("triple");
        s.session("one", "hello-from-one more words here");
        let t = Terminal::attach("one", &s.env, (80, 24), None).unwrap();
        until("the screen", &t, |x| x.contains("more words here"));
        let mut h = egui_kittest::Harness::builder()
            .with_size(egui::vec2(640.0, 400.0))
            // Clicks close together in time, as a hand makes them (egui's limit is 0.3 s).
            .with_step_dt(0.02)
            .build_ui_state(|ui, t: &mut Terminal| _ = t.show(ui, "Terminal"), t);
        h.step();
        let at = cell_center(&h, 17, 1);
        let button = |pressed| Event::PointerButton {
            pos: at,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        };
        h.event(Event::PointerMoved(at));
        h.step();
        let click = |h: &mut egui_kittest::Harness<'static, Terminal>| {
            h.event(button(true));
            h.step();
            h.event(button(false));
            h.step();
        };
        click(&mut h);
        click(&mut h);
        assert_eq!(
            h.state().selection_text().as_deref(),
            Some("more"),
            "two clicks: the word"
        );
        click(&mut h);
        assert_eq!(
            h.state().selection_text().map(|t| t.trim_end().to_owned()),
            Some("hello-from-one more words here".to_owned()),
            "three clicks: the line"
        );
    }

    #[test]
    fn the_middle_button_asks_for_a_paste() {
        let s = Server::new("middle");
        s.session("one", "hello-from-one");
        let t = Terminal::attach("one", &s.env, (80, 24), None).unwrap();
        until("the screen", &t, |x| x.contains("hello-from-one"));
        let mut h = egui_kittest::Harness::builder()
            .with_size(egui::vec2(640.0, 400.0))
            .build_ui_state(|ui, t: &mut Terminal| _ = t.show(ui, "Terminal"), t);
        h.step();
        let at = cell_center(&h, 5, 3);
        let button = |pressed| Event::PointerButton {
            pos: at,
            button: egui::PointerButton::Middle,
            pressed,
            modifiers: Modifiers::NONE,
        };
        let asked = |h: &egui_kittest::Harness<'static, Terminal>| {
            h.output().viewport_output.values().any(|v| {
                v.commands
                    .iter()
                    .any(|c| matches!(c, egui::ViewportCommand::RequestPaste))
            })
        };
        h.event(Event::PointerMoved(at));
        h.step();
        assert!(!asked(&h));
        h.event(button(true));
        h.step();
        h.event(button(false));
        h.step();
        assert!(asked(&h), "a middle click requests the clipboard");
    }

    #[test]
    fn alt_drag_selects_a_block_of_columns() {
        let s = Server::new("block");
        s.session("one", "hello-from-one");
        let t = Terminal::attach("one", &s.env, (80, 24), None).unwrap();
        until("the screen", &t, |x| x.contains("hello-from-one"));
        t.send(b"printf 'abcdef\\nghijkl\\n'\r".to_vec());
        until("the two lines", &t, |x| x.contains("ghijkl"));
        let text = t.text();
        let row = text
            .lines()
            .position(|l| l.starts_with("abcdef"))
            .expect("the line is on the screen") as u16
            + 1;
        let mut h = egui_kittest::Harness::builder()
            .with_size(egui::vec2(640.0, 400.0))
            .with_step_dt(0.02)
            .build_ui_state(|ui, t: &mut Terminal| _ = t.show(ui, "Terminal"), t);
        h.step();
        let alt = Modifiers::ALT;
        // The press in the left half of "b" and the release in the right half of "d" take both of them.
        let half = egui::vec2(h.state().cell.x * 0.4, 0.0);
        let (from, to) = (
            cell_center(&h, 2, row) - half,
            cell_center(&h, 4, row + 1) + half,
        );
        h.event(Event::ModifiersChanged(alt));
        let button = |pos, pressed| Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: alt,
        };
        h.event(Event::PointerMoved(from));
        h.step();
        h.event(button(from, true));
        h.step();
        for pos in [cell_center(&h, 3, row), cell_center(&h, 3, row + 1), to] {
            h.event(Event::PointerMoved(pos));
            h.step();
        }
        h.event(button(to, false));
        h.step();
        assert_eq!(
            h.state().selection_text().as_deref(),
            Some("bcd\nhij"),
            "columns 2 to 4 of both lines, not the lines in between"
        );
    }

    #[test]
    fn focus_is_reported_only_when_asked_and_when_it_changes() {
        assert_eq!(focus_report(None, true, true), Some(&b"\x1b[I"[..]));
        assert_eq!(focus_report(Some(false), true, true), Some(&b"\x1b[I"[..]));
        assert_eq!(focus_report(Some(true), false, true), Some(&b"\x1b[O"[..]));
        assert_eq!(focus_report(Some(true), true, true), None, "no change");
        assert_eq!(
            focus_report(None, false, true),
            None,
            "starts unfocused: nothing to say"
        );
        assert_eq!(
            focus_report(Some(false), true, false),
            None,
            "the program did not ask"
        );
    }

    #[test]
    fn the_cursor_shape_decides_its_look() {
        let r = egui::Rect::from_min_size(egui::pos2(10.0, 20.0), egui::vec2(8.0, 16.0));
        assert_eq!(cursor_look(CursorShape::Block, r, true), (r, true));
        assert_eq!(cursor_look(CursorShape::Block, r, false), (r, false));
        assert_eq!(cursor_look(CursorShape::HollowBlock, r, true), (r, false));
        let (bar, filled) = cursor_look(CursorShape::Beam, r, false);
        assert!(filled && bar.width() == 2.0 && bar.height() == 16.0 && bar.min == r.min);
        let (line, filled) = cursor_look(CursorShape::Underline, r, false);
        assert!(filled && line.height() == 2.0 && line.width() == 8.0 && line.max == r.max);
    }

    #[test]
    fn a_program_that_asked_hears_the_window_gain_and_lose_focus() {
        let s = Server::new("focus");
        s.session("one", "hello-from-one");
        s.tmux(&["set", "-g", "focus-events", "on"]);
        let t = Terminal::attach("one", &s.env, (80, 24), None).unwrap();
        until("the session's screen", &t, |x| x.contains("hello-from-one"));
        t.send(b"printf '\\033[?1004h'; cat -v\r".to_vec());
        let start = Instant::now();
        while !t.term.lock().mode().contains(TermMode::FOCUS_IN_OUT) {
            assert!(start.elapsed() < Duration::from_secs(10), "no focus mode");
            std::thread::sleep(Duration::from_millis(50));
        }
        let mut h = egui_kittest::Harness::builder()
            .with_size(egui::vec2(640.0, 400.0))
            .build_ui_state(|ui, t: &mut Terminal| _ = t.show(ui, "Terminal"), t);
        h.step();
        let at = cell_center(&h, 5, 5);
        h.hover_at(at);
        h.step();
        h.drag_at(at);
        h.drop_at(at);
        h.step();
        until("focus gained", h.state(), |x| x.contains("^[[I"));
        h.input_mut().focused = false;
        h.step();
        until("focus lost", h.state(), |x| x.contains("^[[O"));
    }

    #[test]
    fn the_bell_flash_fades_and_ends() {
        let at = |ms| bell_flash(Duration::from_millis(ms));
        assert!(at(0) >= 59, "strongest at the start");
        assert!(at(100) > at(200) && at(200) > 0);
        assert_eq!(at(250), 0);
        assert_eq!(at(5000), 0);
    }

    #[test]
    fn the_bell_of_a_program_flashes_the_window() {
        let s = Server::new("bell");
        s.session("one", "hello-from-one");
        let t = Terminal::attach("one", &s.env, (80, 24), None).unwrap();
        until("the session's screen", &t, |x| x.contains("hello-from-one"));
        let mut h = egui_kittest::Harness::builder()
            .with_size(egui::vec2(640.0, 400.0))
            .build_ui_state(|ui, t: &mut Terminal| _ = t.show(ui, "Terminal"), t);
        h.step();
        assert!(h.state().bell_at.is_none());
        h.state().send(b"printf '\\a'\r".to_vec());
        let start = Instant::now();
        while h.state().bell_at.is_none() {
            assert!(start.elapsed() < Duration::from_secs(10), "no bell");
            std::thread::sleep(Duration::from_millis(50));
            h.step();
        }
    }

    #[test]
    fn an_input_method_commit_is_typed_and_its_preedit_is_shown_until_then() {
        assert_eq!(
            sent(Event::Ime(egui::ImeEvent::Commit("漢字".into()))),
            Some("漢字".as_bytes().to_vec())
        );
        assert_eq!(
            sent(Event::Ime(egui::ImeEvent::Commit(String::new()))),
            None
        );
        let s = Server::new("ime");
        s.session("one", "hello-from-one");
        let t = Terminal::attach("one", &s.env, (80, 24), None).unwrap();
        until("the session's screen", &t, |x| x.contains("hello-from-one"));
        t.send(b"cat -v\r".to_vec());
        let mut h = egui_kittest::Harness::builder()
            .with_size(egui::vec2(640.0, 400.0))
            .build_ui_state(|ui, t: &mut Terminal| _ = t.show(ui, "Terminal"), t);
        h.step();
        let at = cell_center(&h, 5, 5);
        h.hover_at(at);
        h.step();
        h.drag_at(at);
        h.drop_at(at);
        h.step();
        h.event(Event::Ime(egui::ImeEvent::Preedit {
            text: "ñu".into(),
            active_range_chars: None,
        }));
        h.step();
        assert_eq!(h.state().preedit, "ñu");
        assert!(!h.state().text().contains("ñu"), "composing sends nothing");
        h.event(Event::Ime(egui::ImeEvent::Commit("é".into())));
        h.step();
        assert_eq!(h.state().preedit, "");
        h.state().send(b"\r".to_vec());
        // cat -v shows the two UTF-8 bytes of é as text (this tmux has no UTF-8 locale to show it).
        until("the committed text", h.state(), |x| x.contains("M-CM-)"));
    }

    #[test]
    fn a_color_report_gives_the_windows_own_colors() {
        let rgb = |i| color_rgb(i).map(|c| (c.r, c.g, c.b));
        assert_eq!(
            rgb(NamedColor::Background as usize),
            Some((0x12, 0x13, 0x17))
        );
        assert_eq!(
            rgb(NamedColor::Foreground as usize),
            Some((0xd6, 0xd7, 0xdc))
        );
        assert_eq!(rgb(NamedColor::Cursor as usize), Some((0xfa, 0xb0, 0x05)));
        assert_eq!(rgb(1), Some((0xe5, 0x53, 0x4b)), "palette red");
        assert_eq!(rgb(1000), None, "not a color it knows");
    }

    /// Collects what a terminal asks the window for.
    #[derive(Clone, Default)]
    struct Asked(Arc<Mutex<Vec<(usize, String)>>>);

    impl EventListener for Asked {
        fn send_event(&self, event: TermEvent) {
            if let TermEvent::ColorRequest(index, format) = event {
                // The answer the window would write back, for its own color of that index.
                if let Some(rgb) = color_rgb(index) {
                    self.0.lock().unwrap().push((index, format(rgb)));
                }
            }
        }
    }

    #[test]
    fn a_program_that_asks_for_the_background_is_answered_with_the_windows() {
        use alacritty_terminal::vte::ansi::Processor;
        let asked = Asked::default();
        let mut term = Term::new(Config::default(), &Size(40, 5), asked.clone());
        let mut parser: Processor = Processor::new();
        // OSC 11 ; ? (background), OSC 10 ; ? (foreground) and OSC 4 ; 1 ; ? (palette red).
        parser.advance(&mut term, b"\x1b]11;?\x1b\\\x1b]10;?\x1b\\\x1b]4;1;?\x1b\\");
        let got = asked.0.lock().unwrap().clone();
        let answers: Vec<&str> = got.iter().map(|(_, a)| a.as_str()).collect();
        assert_eq!(
            answers,
            [
                "\x1b]11;rgb:1212/1313/1717\x1b\\",
                "\x1b]10;rgb:d6d6/d7d7/dcdc\x1b\\",
                "\x1b]4;1;rgb:e5e5/5353/4b4b\x1b\\"
            ]
        );
    }

    #[test]
    fn a_color_the_program_changed_wins_and_the_rest_stays() {
        use alacritty_terminal::vte::ansi::Processor;
        let mut term = Term::new(
            Config::default(),
            &Size(40, 5),
            Listener(Arc::new(Shared::default())),
        );
        let mut parser: Processor = Processor::new();
        // OSC 4 sets palette red; OSC 11 sets the background.
        parser.advance(
            &mut term,
            b"\x1b]4;1;rgb:10/20/30\x1b\\\x1b]11;rgb:ff/00/00\x1b\\",
        );
        let colors = term.renderable_content().colors;
        let red = themed(AnsiColor::Indexed(1), colors);
        assert_eq!(red, Some(Color32::from_rgb(0x10, 0x20, 0x30)));
        assert_eq!(
            themed(AnsiColor::Named(NamedColor::Red), colors),
            red,
            "by name too"
        );
        assert_eq!(
            themed(AnsiColor::Named(NamedColor::Background), colors),
            Some(Color32::from_rgb(0xff, 0, 0))
        );
        assert_eq!(
            themed(AnsiColor::Indexed(2), colors),
            Some(palette(2)),
            "untouched"
        );
        assert_eq!(
            themed(AnsiColor::Named(NamedColor::Foreground), colors),
            None,
            "ours"
        );
        let own = Rgb { r: 1, g: 2, b: 3 };
        assert_eq!(
            themed(AnsiColor::Spec(own), colors),
            Some(Color32::from_rgb(1, 2, 3))
        );
    }

    #[test]
    fn shift_keeps_the_selection_in_the_window() {
        let s = Server::new("mouse-shift");
        s.session("one", "hello-from-one");
        let mut h = mouse_window(&s);
        let from = cell_center(&h, 1, 1);
        let to = cell_center(&h, 6, 1);
        let shift = Modifiers::SHIFT;
        let button = |pos, pressed| Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: shift,
        };
        h.event(Event::PointerMoved(from));
        h.step();
        h.event(button(from, true));
        h.step();
        for col in [3, 5, 6] {
            h.event(Event::PointerMoved(cell_center(&h, col, 1)));
            h.step();
        }
        h.event(button(to, false));
        h.step();
        assert!(
            h.state().selection_text().is_some(),
            "Shift selects in the window"
        );
        assert!(
            !h.state().text().contains("^[[<0;1;1M"),
            "and nothing is sent"
        );
    }

    #[test]
    fn a_cell_style_comes_from_its_flags() {
        let plain = Style::of(Flags::empty());
        assert_eq!(plain, Style::default());
        let s = Style::of(Flags::BOLD | Flags::ITALIC | Flags::STRIKEOUT);
        assert!(s.bold && s.italic && s.strike && !s.dim);
        assert_eq!(s.underline, None);
        assert!(Style::of(Flags::DIM).dim);
        for (flag, kind) in [
            (Flags::UNDERLINE, Underline::Single),
            (Flags::DOUBLE_UNDERLINE, Underline::Double),
            (Flags::UNDERCURL, Underline::Curl),
            (Flags::DOTTED_UNDERLINE, Underline::Dotted),
            (Flags::DASHED_UNDERLINE, Underline::Dashed),
        ] {
            assert_eq!(Style::of(flag).underline, Some(kind));
        }
        // Inverse and hidden are colors, not style: runs with and without them still join by color.
        assert_eq!(Style::of(Flags::INVERSE | Flags::HIDDEN), Style::default());
    }

    #[test]
    fn decorations_are_lines_over_the_cells_of_the_run() {
        let at = egui::pos2(10.0, 100.0);
        let cell = egui::vec2(8.0, 16.0);
        let lines = |style: Style, cells: usize| decoration_lines(style, at, cell, cells);
        assert!(lines(Style::default(), 5).is_empty());
        let under = Style {
            underline: Some(Underline::Single),
            ..Style::default()
        };
        let l = lines(under, 5);
        assert_eq!(l.len(), 1);
        // One line over the 5 cells, near the bottom of the row.
        assert_eq!((l[0][0].x, l[0][1].x), (10.0, 50.0));
        assert!(l[0][0].y > 100.0 + 12.0 && l[0][0].y < 116.0, "{l:?}");
        let double = Style {
            underline: Some(Underline::Double),
            ..Style::default()
        };
        assert_eq!(lines(double, 5).len(), 2);
        let strike = Style {
            strike: true,
            ..Style::default()
        };
        let l = lines(strike, 3);
        assert_eq!(l.len(), 1);
        assert_eq!(l[0][0].y, 108.0, "through the middle of the row");
        // Curly, dotted and dashed are made of several short segments, still inside the run.
        for kind in [Underline::Curl, Underline::Dotted, Underline::Dashed] {
            let style = Style {
                underline: Some(kind),
                ..Style::default()
            };
            let l = lines(style, 4);
            assert!(l.len() >= 4, "{kind:?}: {} segments", l.len());
            assert!(
                l.iter().flatten().all(|p| p.x >= 10.0 && p.x <= 42.0),
                "{kind:?}"
            );
        }
    }

    #[test]
    fn wide_and_combined_cells_are_drawn_alone_at_their_column() {
        let red = Color32::RED;
        let run = Run {
            fg: red,
            cells: 2,
            ..Run::default()
        };
        // A plain cell joins the run; one that is wide or carries combining marks never does, so a glyph
        // whose width is not exactly its cells cannot push the rest of the line.
        assert!(run.joins(0, 2, red, None, Style::default(), false));
        assert!(!run.joins(0, 2, red, None, Style::default(), true));
        let solo = Run { solo: true, ..run };
        assert!(
            !solo.joins(0, 2, red, None, Style::default(), false),
            "nothing joins after it either"
        );
    }

    #[test]
    fn runs_join_only_with_the_same_style() {
        let red = Color32::RED;
        let mut run = Run {
            fg: red,
            cells: 2,
            ..Run::default()
        };
        assert!(run.joins(0, 2, red, None, Style::default(), false));
        let bold = Style {
            bold: true,
            ..Style::default()
        };
        assert!(!run.joins(0, 2, red, None, bold, false));
        run.style = bold;
        assert!(run.joins(0, 2, red, None, bold, false));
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
    fn ctrl_click_on_a_link_wins_over_the_mouse_report() {
        let s = Server::new("link-vs-mouse");
        s.session("one", "hello-from-one");
        let mut h = mouse_window(&s);
        let opened = opened_by(&mut h);
        h.state().send(b"https://example.com/in-cat\r".to_vec());
        until("the address", h.state(), |x| {
            x.contains("https://example.com/in-cat")
        });
        h.step();
        let (col, row) = find_cell(&h, "https://");
        let at = cell_center(&h, col + 6, row);
        click_with(&mut h, at, Modifiers::CTRL);
        assert_eq!(*opened.lock().unwrap(), ["https://example.com/in-cat"]);
        // The program saw no click: only its own echo of what was typed is on the screen.
        let screen = h.state().text();
        assert!(!screen.contains("^[[<"), "{screen}");
    }

    /// A terminal of 40x5 that was fed BYTES, with no tmux in between.
    fn fed(bytes: &[u8]) -> Term<Listener> {
        use alacritty_terminal::vte::ansi::Processor;
        let mut term = Term::new(
            Config::default(),
            &Size(40, 5),
            Listener(Arc::new(Shared::default())),
        );
        let mut parser: Processor = Processor::new();
        parser.advance(&mut term, bytes);
        term
    }

    #[test]
    fn the_terminal_font_has_the_emoji_programs_print() {
        // The built-in fonts of egui cover them only with its monochrome emoji feature; without it
        // these are empty boxes on the screen.
        let missing = std::cell::RefCell::new(Vec::new());
        let mut h = egui_kittest::Harness::new_ui(|ui| {
            let font = egui::FontId::monospace(13.0);
            for c in [
                '\u{2764}',
                '\u{1F468}',
                '\u{1F469}',
                '\u{1F467}',
                '\u{1F600}',
                '\u{2705}',
                '\u{1F680}',
                '\u{26A0}',
                'a',
                'é',
                'ñ',
                '─',
                '█',
            ] {
                if !ui.ctx().fonts_mut(|f| f.has_glyph(&font, c)) {
                    missing.borrow_mut().push(format!("U+{:04X}", c as u32));
                }
            }
        });
        h.step();
        assert!(
            missing.borrow().is_empty(),
            "no glyph for {:?}",
            missing.borrow()
        );
    }

    #[test]
    fn invisible_joiners_are_not_drawn_but_are_still_copied() {
        // The family: three people glued by joiners. Drawn as the people only; the font has no glyph for
        // the joiner, or draws it as a figure of its own.
        let family = "\u{1F468}\u{200D}\u{1F469}\u{200D}\u{1F467}";
        assert_eq!(shown(family), "\u{1F468}\u{1F469}\u{1F467}");
        // The heart keeps its glyph; its variation selector is not a thing to draw.
        assert_eq!(shown("\u{2764}\u{FE0F}"), "\u{2764}");
        assert_eq!(shown("\u{2764}\u{FE0E}"), "\u{2764}");
        // Combining accents are drawn (the font puts them over the letter).
        assert_eq!(shown("e\u{301}"), "e\u{301}");
        assert_eq!(shown("abc"), "abc");
        // What is copied keeps everything: cell_text is the source, shown only the drawing.
        let term = fed(family.as_bytes());
        let first = &term.grid()[Point::new(Line(0), Column(0))];
        assert!(cell_text(first).contains('\u{200D}'));
    }

    #[test]
    fn a_cell_keeps_its_combining_marks_and_joiners() {
        // "é" as e + combining acute; a flag (two regional indicators); a family (ZWJ sequence);
        // a heart with the emoji variation selector.
        let term = fed("e\u{301} \u{1F1E7}\u{1F1F7} \u{1F468}\u{200D}\u{1F469}\u{200D}\u{1F467} \u{2764}\u{FE0F}".as_bytes());
        let row: String = (0..term.columns())
            .map(|c| &term.grid()[Point::new(Line(0), Column(c))])
            .filter(|c| {
                !c.flags
                    .intersects(Flags::WIDE_CHAR_SPACER | Flags::LEADING_WIDE_CHAR_SPACER)
            })
            .map(cell_text)
            .collect();
        assert!(row.starts_with("e\u{301} "), "{row:?}");
        assert!(
            row.contains("\u{1F468}\u{200D}\u{1F469}\u{200D}\u{1F467}"),
            "the family stays one: {row:?}"
        );
        assert!(
            row.contains("\u{2764}\u{FE0F}"),
            "the heart keeps its selector: {row:?}"
        );
        // A plain cell is just its character; an empty one is a space.
        let plain = &term.grid()[Point::new(Line(1), Column(0))];
        assert_eq!(cell_text(plain), " ");
    }

    #[test]
    fn the_up_arrow_recalls_the_history_of_a_shell_with_one() {
        use egui_kittest::Harness;
        let s = Server::new("up-arrow");
        // A bash with line editing and history (the plain sh of the other tests has neither).
        s.tmux(&[
            "-f",
            "/dev/null",
            "new-session",
            "-d",
            "-s",
            "one",
            "-x",
            "80",
            "-y",
            "24",
            "PS1='$ ' exec bash --norc --noprofile -i",
        ]);
        let t = Terminal::attach("one", &s.env, (80, 24), None).unwrap();
        until("the prompt", &t, |x| x.contains("$"));
        t.send(b"echo recalled-by-up\r".to_vec());
        until("its output", &t, |x| {
            x.lines().any(|l| l == "recalled-by-up")
        });
        let mut h = Harness::builder()
            .with_size(egui::vec2(640.0, 400.0))
            .build_ui_state(|ui, t: &mut Terminal| _ = t.show(ui, "Terminal"), t);
        h.step();
        // Focus the terminal as a click does, then press Up.
        let at = {
            use egui_kittest::kittest::Queryable;
            h.get_by_label("Terminal").rect().center()
        };
        h.hover_at(at);
        h.step();
        h.drag_at(at);
        h.step();
        h.drop_at(at);
        h.step();
        h.key_press(Key::ArrowUp);
        h.step();
        until("the command back at the prompt", h.state(), |x| {
            // The last prompt line (the last row of the screen is tmux's own status bar).
            x.lines()
                .rfind(|l| l.starts_with("$ "))
                .is_some_and(|l| l == "$ echo recalled-by-up")
        });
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
