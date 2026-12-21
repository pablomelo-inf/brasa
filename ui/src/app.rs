//! The brasa window. `BrasaApp::ui` draws it; eframe shows it on screen and the tests drive the same
//! code with egui_kittest, through a fake engine.

use crate::attention::{self, Config as AttentionConfig, Seen, Track};
use crate::config;
use crate::engine::{Action, Engine};
use crate::folders;
use crate::i18n::{Lang, Texts, fill};
use crate::logic::{self, Age};
use crate::picker::Folder;
use crate::terminal::{Search, Terminal};
use crate::tmux::Session;
use crate::widgets::*;
use crate::wizard::{Assistant, Page, Progress};
use eframe::egui::{self, Color32, Key, RichText};
use raw_window_handle::HasWindowHandle;
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

/// How often the list and the preview are read again, in the real window.
const REFRESH: Duration = Duration::from_secs(2);
const PREVIEW: Duration = Duration::from_secs(1);

/// The brasa palette: carvão, brasa, faísca, cinza, plus the panels' shades.
pub mod color {
    use eframe::egui::Color32;
    pub const COAL: Color32 = Color32::from_rgb(0x1a, 0x1b, 0x1f);
    pub const PANEL: Color32 = Color32::from_rgb(0x21, 0x22, 0x27);
    pub const RAISED: Color32 = Color32::from_rgb(0x2a, 0x2c, 0x32);
    pub const SELECTED: Color32 = Color32::from_rgb(0x34, 0x28, 0x1f);
    pub const SCREEN: Color32 = Color32::from_rgb(0x12, 0x13, 0x17);
    pub const EMBER: Color32 = Color32::from_rgb(0xf7, 0x67, 0x07);
    pub const SPARK: Color32 = Color32::from_rgb(0xfa, 0xb0, 0x05);
    pub const ASH: Color32 = Color32::from_rgb(0xf2, 0xf1, 0xec);
    pub const MUTED: Color32 = Color32::from_rgb(0x9a, 0x9b, 0xa3);
    pub const LIVE: Color32 = Color32::from_rgb(0x7e, 0xc9, 0x8f);
    pub const DANGER: Color32 = Color32::from_rgb(0xe5, 0x53, 0x4b);
    pub const IDLE: Color32 = Color32::from_rgb(0x55, 0x58, 0x62);
    pub const MATCH: Color32 = Color32::from_rgb(0x6b, 0x45, 0x1c);
}

/// The brasa look for the whole window (dark, ember accents). Set once by main().
pub fn theme(ctx: &egui::Context) {
    let mut v = egui::Visuals::dark();
    v.panel_fill = color::PANEL;
    v.window_fill = color::PANEL;
    v.extreme_bg_color = color::COAL;
    v.override_text_color = Some(color::ASH);
    v.selection.bg_fill = color::EMBER;
    v.hyperlink_color = color::SPARK;
    v.widgets.inactive.weak_bg_fill = color::RAISED;
    v.widgets.hovered.weak_bg_fill = Color32::from_rgb(0x34, 0x36, 0x3e);
    ctx.set_visuals(v);
}

pub struct Options {
    /// Where the language choice is kept; none: asked every time, not saved.
    pub lang_file: Option<PathBuf>,
    /// The user's attention settings (quiet time, extra questions); none: the defaults.
    pub attention_file: Option<PathBuf>,
    /// Where the desktop-notifications switch is kept ("on"/"off"); none: on, not saved.
    pub notify_file: Option<PathBuf>,
    /// Where the terminal font (a family name) is kept; none: the default, not saved.
    pub font_file: Option<PathBuf>,
    /// The monospace fonts of the system, to pick the terminal's from.
    pub fonts: Vec<crate::fonts::Font>,
    /// The system locale (LANG), for the language until the user picks one.
    pub locale: String,
    /// Expands "~" in the folder of a new session.
    pub home: String,
    /// Run actions on a thread and keep refreshing (the real window); off in tests, which step frames.
    pub background: bool,
    /// Test hook: write the names drawn on the first frame here, then close.
    pub smoke_file: Option<PathBuf>,
}

/// The question on top of the window, if any.
enum Dialog {
    Language(Lang),
    /// BROWSING: the folder the picker shows, while it is open.
    New {
        name: String,
        dir: String,
        browsing: Option<folders::Listing>,
    },
    Rename {
        old: String,
        to: String,
    },
    Kill(String),
    /// A loose terminal with a program running.
    CloseLoose(String),
    /// The window is closing while a loose terminal runs something.
    Quit,
    About,
}

/// What the person did in the dialog this frame.
pub(crate) enum Outcome {
    Keep,
    Close,
    Chose(Lang),
    Run(Action),
    /// Ask the desktop for a folder, starting at the one typed.
    PickFolder(String),
    CloseLoose(String),
    Quit,
}

struct Status {
    text: String,
    error: bool,
}

pub struct BrasaApp {
    engine: Arc<dyn Engine>,
    opts: Options,
    lang: Lang,
    sessions: Vec<Session>,
    selected: Option<String>,
    filter: String,
    /// The state the counts in the top bar narrow the list to (with the text filter).
    show: logic::Show,
    preview: String,
    last_save: Option<u64>,
    /// What the window remembers of each session between polls: which ones wait for the user.
    tracks: HashMap<String, Track>,
    attention: AttentionConfig,
    /// The order of the list (the rules', held still while the mouse is over it).
    list_order: Vec<String>,
    list_hovered: bool,
    /// The window has the keyboard focus: the selected session is then being looked at.
    focused: bool,
    /// How many wait, as the window title last said.
    titled: usize,
    /// Tell the desktop when a session waits and the window is behind.
    notify: bool,
    /// The family picked for the terminal; none: the default.
    font: Option<String>,
    status: Status,
    dialog: Option<Dialog>,
    /// Put the keyboard in the dialog's first field (or the filter) on the next frame.
    focus_dialog: bool,
    focus_filter: bool,
    /// The system's folder dialog, while it is open: its answer comes here.
    picking: Option<Receiver<Folder>>,
    /// This window, as the portal names it ("x11:ID"), so its dialog stays on top of it; empty if unknown.
    window: String,
    /// This desktop has none: the button shows the window's own list of folders.
    own_browser: bool,
    /// The search in the screen preview: its text, the match in focus, and whether to scroll to it.
    search: String,
    hit: usize,
    scroll_to_hit: bool,
    focus_search: bool,
    /// The session list folded away (the icon in the bar on the left opens it again, as in VS Code).
    list_hidden: bool,
    /// The terminal on the right: one tmux client that follows the selection. Its widget's id (to
    /// know when it has the keyboard) and when it was last opened (a session that will not attach
    /// is not retried every frame).
    /// A tmux client for each session opened in the window, by name: it stays "in use" until detached.
    terminals: HashMap<String, Terminal>,
    /// The session whose terminal is on the screen.
    on_screen: Option<String>,
    /// Detached on purpose: not attached again until it is chosen again.
    released: HashSet<String>,
    terminal_id: Option<egui::Id>,
    /// Loose terminals opened so far, to number the next one.
    loose_opened: u32,
    /// The person agreed to close the window with programs running in loose terminals.
    quitting: bool,
    /// When each session was last attached, to try again at most once a second.
    attached_at: HashMap<String, Instant>,
    refreshed: Instant,
    previewed: Instant,
    done_tx: Sender<Result<String, String>>,
    done_rx: Receiver<Result<String, String>>,
    /// The setup assistant, open on a machine not set up yet; its steps report back on step_tx.
    assistant: Option<Assistant>,
    step_tx: Sender<(usize, Result<String, String>)>,
    step_rx: Receiver<(usize, Result<String, String>)>,
    smoke_written: bool,
    /// Frames drawn so far (only the first two count: see ui()).
    frames: u8,
}

/// What the person did in the assistant this frame.
pub(crate) enum Wiz {
    Stay,
    Next,
    Back,
    Apply,
    Retry,
    Close,
}

impl BrasaApp {
    pub fn new(engine: Arc<dyn Engine>, opts: Options) -> Self {
        let saved = opts.lang_file.as_deref().and_then(config::read_language);
        let lang = Lang::pick(saved.as_deref(), &opts.locale);
        let assistant = (!engine.configured()).then(Assistant::default);
        // Asked until the person picks one of ours (a code saved by something else does not count),
        // unless the assistant is open: its first page asks it.
        let dialog = saved
            .as_deref()
            .and_then(Lang::from_code)
            .is_none()
            .then_some(Dialog::Language(lang))
            .filter(|_| assistant.is_none());
        let (done_tx, done_rx) = channel();
        let (step_tx, step_rx) = channel();
        let now = Instant::now();
        let notify = opts
            .notify_file
            .as_deref()
            .and_then(config::read_switch)
            .unwrap_or(true);
        let font = opts.font_file.as_deref().and_then(config::read_name);
        let attention = opts
            .attention_file
            .as_ref()
            .and_then(|f| std::fs::read_to_string(f).ok())
            .map(|text| attention::parse_config(&text))
            .unwrap_or_default();
        let mut app = BrasaApp {
            engine,
            opts,
            lang,
            sessions: Vec::new(),
            selected: None,
            filter: String::new(),
            show: logic::Show::default(),
            preview: String::new(),
            last_save: None,
            tracks: HashMap::new(),
            attention,
            list_order: Vec::new(),
            list_hovered: false,
            focused: true,
            titled: 0,
            notify,
            font,
            status: Status {
                text: lang.texts().hint.to_string(),
                error: false,
            },
            focus_dialog: dialog.is_some(),
            dialog,
            focus_filter: false,
            picking: None,
            window: String::new(),
            own_browser: false,
            search: String::new(),
            hit: 0,
            scroll_to_hit: false,
            focus_search: false,
            list_hidden: false,
            terminals: HashMap::new(),
            on_screen: None,
            released: HashSet::new(),
            terminal_id: None,
            loose_opened: 0,
            quitting: false,
            attached_at: HashMap::new(),
            refreshed: now,
            previewed: now,
            done_tx,
            done_rx,
            assistant,
            step_tx,
            step_rx,
            smoke_written: false,
            frames: 0,
        };
        app.refresh();
        app
    }

    fn t(&self) -> &'static Texts {
        self.lang.texts()
    }

    /// The sessions the list shows: those that match the text filter and the state picked in the top bar, in
    /// the list's order.
    /// The list as shown: the selected session stays in it even when it left the state filtered by
    /// (opening it makes it "in use").
    fn shown(&self) -> Vec<&Session> {
        self.listed(self.selected.as_deref())
    }

    fn listed(&self, keep: Option<&str>) -> Vec<&Session> {
        let f = self.filter.to_lowercase();
        self.list_order
            .iter()
            .filter_map(|n| self.sessions.iter().find(|s| &s.name == n))
            .filter(|s| {
                logic::matches(s, &f)
                    && (keep == Some(s.name.as_str()) || self.show.includes(s, self.waits(&s.name)))
            })
            .collect()
    }

    /// Whether the session NAME waits for the user.
    fn waits(&self, name: &str) -> bool {
        self.tracks.get(name).is_some_and(|t| t.attention.is_some())
    }

    /// The selection moves to a listed session when the one selected is not listed any more.
    fn reselect(&mut self) {
        let keep = logic::keep_selection(&self.listed(None), self.selected.as_deref());
        if keep != self.selected {
            self.selected = keep;
            self.load_preview();
        }
    }

    /// Puts what waits for the user first (the mouse over the list holds the order still).
    fn reorder(&mut self) {
        let wanted = attention::order(&self.sessions, &self.tracks);
        self.list_order = attention::stable_order(&self.list_order, &wanted, self.list_hovered);
    }

    /// One look at every session: which wait for the user. The one on screen, in the focused window, does not.
    fn watch(&mut self) {
        let seen = self.engine.windows();
        let now = self.engine.now();
        let looking = if self.focused {
            self.selected.clone()
        } else {
            None
        };
        let mut tracks = std::mem::take(&mut self.tracks);
        tracks.retain(|name, _| self.sessions.iter().any(|s| &s.name == name));
        for s in &self.sessions {
            let Some(now_seen) = seen.get(&s.name) else {
                continue;
            };
            let rang = self.terminals.get(&s.name).is_some_and(|t| t.take_rang());
            let now_seen = &Seen {
                bell: now_seen.bell || rang,
                ..now_seen.clone()
            };
            let t = attention::step(
                tracks.remove(&s.name),
                now_seen,
                looking.as_deref() == Some(s.name.as_str()),
                now,
                &self.attention,
                || self.engine.preview(&s.name),
            );
            tracks.insert(s.name.clone(), t);
        }
        self.tracks = tracks;
        let news = attention::notifications(&mut self.tracks, self.focused);
        if self.notify && !news.is_empty() {
            let t = self.t();
            let body = match news.as_slice() {
                [(name, reason)] => format!("{name}: {}", reason_text(t, *reason)),
                many => t.count(many.len(), t.need_attention_one, t.need_attention_many),
            };
            self.engine.notify("Brasa", &body);
        }
        self.reorder();
    }

    /// Picks the terminal font (none: the default), keeps the choice and applies it.
    fn choose_font(&mut self, name: Option<String>, ctx: &egui::Context) {
        if let Some(file) = &self.opts.font_file
            && let Err(e) = config::write_name(file, name.as_deref())
        {
            self.say(e, true);
        }
        crate::fonts::install(ctx, &self.opts.fonts, name.as_deref());
        self.font = name;
    }

    fn toggle_notifications(&mut self) {
        self.notify = !self.notify;
        if let Some(file) = &self.opts.notify_file
            && let Err(e) = config::write_switch(file, self.notify)
        {
            self.say(e, true);
        }
    }

    fn current(&self) -> Option<&Session> {
        let name = self.selected.as_deref()?;
        self.sessions.iter().find(|s| s.name == name)
    }

    fn refresh(&mut self) {
        self.sessions = self.engine.sessions();
        self.sessions.extend(self.loose_rows());
        self.sync_terminals();
        self.last_save = self.engine.last_save();
        self.watch();
        self.selected = logic::keep_selection(&self.shown(), self.selected.as_deref());
        self.refreshed = Instant::now();
        self.load_preview();
    }

    /// The loose terminals still running, as rows of the list.
    fn loose_rows(&self) -> Vec<Session> {
        let mut loose: Vec<(&String, &Terminal)> = self
            .terminals
            .iter()
            .filter(|(_, t)| t.is_loose() && !t.exited())
            .collect();
        // In the order they were opened ("terminal:2" before "terminal:10"): the map has none.
        loose.sort_by_key(|(name, _)| (name.len(), name.as_str()));
        loose
            .into_iter()
            .map(|(name, t)| {
                let folder = t.folder().map(|f| f.display().to_string());
                Session {
                    name: name.clone(),
                    windows: 1,
                    clients: 0,
                    window: String::new(),
                    path: crate::tmux::tilde(&folder.unwrap_or_default(), &self.opts.home),
                    loose: true,
                }
            })
            .collect()
    }

    /// A new terminal without tmux, selected and listed with the sessions.
    fn open_loose(&mut self, ctx: &egui::Context) {
        let Some(t) = self.engine.shell(ctx) else {
            let text = self.t().loose_failed.to_string();
            return self.say(text, true);
        };
        self.loose_opened += 1;
        // tmux never has ":" in a session name, so this cannot be one of them.
        let name = format!("terminal:{}", self.loose_opened);
        self.terminals.insert(name.clone(), t);
        // Nothing may hide the row just opened.
        self.filter.clear();
        self.show = logic::Show::All;
        self.selected = Some(name);
        self.refresh();
    }

    fn close_loose(&mut self, name: &str) {
        self.terminals.remove(name);
        self.refresh();
    }

    fn busy_loose(&self) -> bool {
        self.terminals
            .values()
            .any(|t| t.is_loose() && !t.exited() && t.busy())
    }

    /// Closing the window ends the loose terminals: with a program running in one, it asks first.
    fn confirm_quit(&mut self, ctx: &egui::Context) {
        let asked = ctx.input(|i| i.viewport().close_requested());
        if asked && !self.quitting && self.busy_loose() {
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            self.open_dialog(Dialog::Quit);
        }
    }

    /// The selected session's terminal, while it runs.
    fn live(&mut self) -> Option<&mut Terminal> {
        let selected = self.selected.as_deref()?;
        self.terminals.get_mut(selected).filter(|t| !t.exited())
    }

    /// Follows the clients tmux moved (a rename, or a switch from inside a terminal) and lets go of
    /// the sessions that are gone.
    fn sync_terminals(&mut self) {
        let tmux_client = |t: &&Terminal| !t.exited() && !t.is_loose();
        let sessions_of = match self.terminals.values().find(tmux_client) {
            Some(t) => t.client_sessions(),
            None => HashMap::new(),
        };
        let moved: Vec<(String, String)> = self
            .terminals
            .iter()
            // A loose terminal stays loose, even with a tmux client typed into its shell's place.
            .filter(|(_, t)| !t.is_loose())
            .filter_map(|(name, t)| {
                let now = sessions_of.get(&t.pid())?;
                (now != name).then(|| (name.clone(), now.clone()))
            })
            .collect();
        for (old, new) in moved {
            let Some(mut t) = self.terminals.remove(&old) else {
                continue;
            };
            let followed = self.on_screen.as_deref() == Some(old.as_str());
            if followed {
                self.selected = Some(new.clone());
                self.on_screen = Some(new.clone());
            } else if self.terminals.contains_key(&new) {
                continue; // that session has its client already
            }
            t.moved_to(new.clone());
            self.released.remove(&new);
            self.terminals.insert(new, t);
        }
        let sessions = &self.sessions;
        let exists = |name: &String| sessions.iter().any(|s| &s.name == name);
        self.terminals.retain(|name, _| exists(name));
        self.released.retain(exists);
    }

    /// Shows the selected session's terminal, opening one the first time. The others stay attached, so
    /// their sessions stay "in use"; one whose tmux attach ended (detached) is not opened again.
    fn follow_selection(&mut self, ctx: &egui::Context) {
        let ended: Vec<String> = self
            .terminals
            .iter()
            .filter(|(_, t)| t.exited())
            .map(|(name, _)| name.clone())
            .collect();
        let mut gone = false;
        for name in ended {
            match self.terminals.remove(&name) {
                // Its shell ended: the row goes with it.
                Some(t) if t.is_loose() => gone = true,
                _ => {
                    self.released.insert(name);
                }
            }
        }
        if gone {
            self.refresh();
        }
        if self.on_screen != self.selected {
            if let Some(t) = self
                .on_screen
                .as_ref()
                .and_then(|n| self.terminals.get_mut(n))
            {
                let _ = t.search(&Search::Stop);
                t.hide();
            }
            self.search.clear();
            self.on_screen = self.selected.clone();
        }
        let Some(name) = self.selected.clone() else {
            return;
        };
        if let Some(t) = self.terminals.get_mut(&name) {
            t.unhide();
            return;
        }
        let tried = self.attached_at.get(&name);
        if self.released.contains(&name)
            || tried.is_some_and(|at| at.elapsed() < Duration::from_secs(1))
        {
            return;
        }
        self.attached_at.insert(name.clone(), Instant::now());
        if let Some(t) = self.engine.terminal(&name, ctx) {
            self.terminals.insert(name, t);
            self.refresh();
        }
    }

    fn load_preview(&mut self) {
        // The terminal shows the session itself; the text copy is only for when there is none.
        if self.live().is_some() {
            return;
        }
        self.preview = match &self.selected {
            Some(name) => self.engine.preview(name),
            None => String::new(),
        };
        self.previewed = Instant::now();
    }

    fn select(&mut self, name: Option<String>) {
        // Choosing a session, even the selected one, opens it again after a detach.
        if let Some(n) = &name {
            self.released.remove(n);
        }
        if name.is_none() || name == self.selected {
            return;
        }
        if let Some(t) = name.as_ref().and_then(|n| self.tracks.get_mut(n)) {
            attention::acknowledge(t);
        }
        self.selected = name;
        self.load_preview();
        if let Some(s) = self.current().filter(|s| s.path == "~" && !s.loose) {
            let warn = fill(self.t().home_warn, &s.name);
            self.say(warn, false);
        }
    }

    fn say(&mut self, text: String, error: bool) {
        self.status = Status { text, error };
    }

    fn choose_language(&mut self, lang: Lang) {
        self.lang = lang;
        self.say(self.t().hint.to_string(), false);
        if let Some(file) = &self.opts.lang_file
            && let Err(e) = config::write_language(file, lang.code())
        {
            self.say(e, true);
        }
    }

    /// Runs the action through tm: on a thread in the real window (tm save can take a second), right
    /// away in tests. The result lands in the status line and the list is read again.
    fn run(&mut self, action: Action, ctx: &egui::Context) {
        let args = match action.args(&self.opts.home) {
            Ok(args) => args,
            Err(e) => return self.say(e, true),
        };
        if self.opts.background {
            self.in_background(args, self.done_tx.clone(), |r| r, ctx);
        } else {
            let result = self.engine.run(&args);
            self.finish(result);
        }
    }

    /// `tm ARGS` on a thread; its result, through WRAP, is sent on TX and the window repainted.
    fn in_background<T: Send + 'static>(
        &self,
        args: Vec<String>,
        tx: Sender<T>,
        wrap: impl FnOnce(Result<String, String>) -> T + Send + 'static,
        ctx: &egui::Context,
    ) {
        let (engine, ctx) = (self.engine.clone(), ctx.clone());
        std::thread::spawn(move || {
            let _ = tx.send(wrap(engine.run(&args)));
            ctx.request_repaint();
        });
    }

    fn finish(&mut self, result: Result<String, String>) {
        match result {
            Ok(out) => self.say(out, false),
            Err(e) => self.say(explain(self.t(), &e), true),
        }
        self.refresh();
    }

    fn saved_label(&self) -> String {
        let t = self.t();
        let Some(saved) = self.last_save else {
            return t.never_saved.to_string();
        };
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(saved);
        let ago = match logic::age(saved, now) {
            Age::JustNow => t.just_now.to_string(),
            Age::Minutes(n) => fill(t.minutes_ago, n),
            Age::Hours(n) => fill(t.hours_ago, n),
            Age::Days(n) => fill(t.days_ago, n),
        };
        fill(t.saved, ago)
    }

    // --- actions shared by the buttons and the keys ----------------------------------------------

    fn ask_new(&mut self) {
        self.open_dialog(Dialog::New {
            name: String::new(),
            dir: "~".into(),
            browsing: None,
        });
    }

    /// A session action chosen in a menu, on the selected session.
    fn session_choice(&mut self, choice: SessionChoice, ctx: &egui::Context) {
        match choice {
            SessionChoice::Open => self.on_current(Action::Open, ctx),
            SessionChoice::Rename => self.ask_rename(),
            SessionChoice::Detach => self.detach(ctx),
            SessionChoice::Kill => self.ask_kill(),
        }
    }

    fn ask_rename(&mut self) {
        if let Some(s) = self.current().filter(|s| !s.loose) {
            let d = Dialog::Rename {
                old: s.name.clone(),
                to: s.name.clone(),
            };
            self.open_dialog(d);
        }
    }

    fn ask_kill(&mut self) {
        let Some(s) = self.current() else {
            return;
        };
        let name = s.name.clone();
        if !s.loose {
            self.open_dialog(Dialog::Kill(name));
        } else if self.terminals.get(&name).is_some_and(Terminal::busy) {
            self.open_dialog(Dialog::CloseLoose(name));
        } else {
            self.close_loose(&name);
        }
    }

    /// Opens the system's folder dialog: on a thread in the real window (it waits for the person),
    /// right away in tests.
    fn pick_folder(&mut self, typed: &str, ctx: &egui::Context) {
        let start = folders::start(typed, &self.opts.home);
        let title = self.t().folder;
        let (tx, rx) = channel();
        self.picking = Some(rx);
        let (engine, ctx) = (self.engine.clone(), ctx.clone());
        let parent = self.window.clone();
        let ask = move || {
            let _ = tx.send(engine.pick_folder(&start, title, &parent));
        };
        if self.opts.background {
            std::thread::spawn(move || {
                ask();
                ctx.request_repaint();
            });
        } else {
            ask();
            self.take_folder();
        }
    }

    /// The folder dialog's answer goes to the new-session dialog, if it is still the one open.
    fn take_folder(&mut self) {
        let Some(answer) = self.picking.as_ref().and_then(|rx| rx.try_recv().ok()) else {
            return;
        };
        self.picking = None;
        let Some(Dialog::New { dir, browsing, .. }) = &mut self.dialog else {
            return;
        };
        match answer {
            Folder::Chosen(path) => *dir = folders::shorten(&path, &self.opts.home),
            Folder::Cancelled => {}
            Folder::Unavailable => {
                self.own_browser = true;
                let start = folders::start(dir, &self.opts.home);
                *browsing = Some(folders::Listing::read(start));
            }
        }
    }

    fn open_dialog(&mut self, d: Dialog) {
        // An answer still on its way was for the dialog before.
        self.picking = None;
        self.dialog = Some(d);
        self.focus_dialog = true;
    }

    /// The selected session's action, if one is selected (and, for detach, in use).
    fn on_current(&mut self, make: fn(String) -> Action, ctx: &egui::Context) {
        if let Some(name) = self.current().filter(|s| !s.loose).map(|s| s.name.clone()) {
            self.run(make(name), ctx);
        }
    }

    /// Ends every client of the selected session, the window's included: it is free until chosen again.
    fn detach(&mut self, ctx: &egui::Context) {
        let Some(name) = self
            .current()
            .filter(|s| s.attached())
            .map(|s| s.name.clone())
        else {
            return;
        };
        self.terminals.remove(&name);
        self.released.insert(name);
        self.on_current(Action::Detach, ctx);
    }

    // --- drawing ------------------------------------------------------------------------------

    pub fn ui(&mut self, ui: &mut egui::Ui) {
        let ctx = ui.ctx().clone();
        // The selected session is looked at only while the window has the keyboard.
        self.focused = ctx.input(|i| i.focused);
        self.reorder();
        // The title carries how many wait, so the taskbar shows it with the window in the background.
        let waiting = attention::count(&self.tracks);
        if waiting != self.titled {
            self.titled = waiting;
            let title = if waiting > 0 {
                format!("({waiting}) Brasa")
            } else {
                "Brasa".to_string()
            };
            ctx.send_viewport_cmd(egui::ViewportCommand::Title(title));
        }
        // Opened from a terminal, GNOME puts a new window behind it and ignores a focus request it
        // saw no click for. It does keep a window that was "always on top" for a frame raised.
        match self.frames {
            0 => {
                ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
                ctx.send_viewport_cmd(egui::ViewportCommand::WindowLevel(
                    egui::WindowLevel::AlwaysOnTop,
                ));
            }
            1 => ctx.send_viewport_cmd(egui::ViewportCommand::WindowLevel(
                egui::WindowLevel::Normal,
            )),
            _ => {}
        }
        self.frames = self.frames.saturating_add(1);
        while let Ok(result) = self.done_rx.try_recv() {
            self.finish(result);
        }
        self.take_folder();
        if self.assistant.is_some() {
            self.assistant_frame(ui, &ctx);
            self.smoke(&ctx);
            return;
        }
        if self.opts.background {
            if self.refreshed.elapsed() >= REFRESH {
                self.refresh();
            } else if self.previewed.elapsed() >= PREVIEW {
                self.load_preview();
            }
            ctx.request_repaint_after(PREVIEW);
        }
        self.confirm_quit(&ctx);
        self.keys(&ctx);
        self.follow_selection(&ctx);

        egui::Panel::top("menus").show(ui, |ui| self.menu_bar(ui, &ctx));
        egui::Panel::top("top").show(ui, |ui| self.top_bar(ui, &ctx));
        egui::Panel::bottom("status").show(ui, |ui| self.status_line(ui));
        egui::Panel::left("bar")
            .resizable(false)
            .exact_size(44.0)
            .frame(egui::Frame::new().fill(color::COAL))
            .show(ui, |ui| self.activity_bar(ui));
        if !self.list_hidden {
            egui::Panel::left("sessions")
                .resizable(true)
                .default_size(320.0)
                .min_size(240.0)
                .show(ui, |ui| self.session_list(ui));
        }
        egui::CentralPanel::default().show(ui, |ui| self.detail(ui, &ctx));

        if let Some(mut d) = self.dialog.take() {
            let outcome = self.dialog_ui(&ctx, &mut d);
            match outcome {
                Outcome::Keep => {
                    // In the language question the texts follow the language being picked.
                    if let Dialog::Language(l) = d {
                        self.lang = l;
                    }
                    self.dialog = Some(d);
                }
                Outcome::Close => {}
                Outcome::Chose(l) => self.choose_language(l),
                Outcome::Run(action) => self.run(action, &ctx),
                Outcome::PickFolder(typed) => {
                    self.dialog = Some(d);
                    self.pick_folder(&typed, &ctx);
                }
                Outcome::CloseLoose(name) => self.close_loose(&name),
                Outcome::Quit => {
                    self.quitting = true;
                    ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                }
            }
        }
        // Only the frame a dialog opens focuses its field; later frames leave the keyboard where it is.
        self.focus_dialog = false;
        self.smoke(&ctx);
    }

    // --- the setup assistant ------------------------------------------------------------------

    fn assistant_frame(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        let Some(mut a) = self.assistant.take() else {
            return;
        };
        while let Ok((i, result)) = self.step_rx.try_recv() {
            a.progress.record(i, result.map(|_| ()));
            a.running = false;
        }
        self.advance(&mut a, ctx);
        let mut lang = self.lang;
        let mut act = Wiz::Stay;
        egui::CentralPanel::default().show(ui, |ui| {
            let width = 540f32.min(ui.available_width());
            ui.add_space(48.0);
            ui.horizontal(|ui| {
                ui.add_space((ui.available_width() - width) / 2.0);
                ui.vertical(|ui| {
                    ui.set_width(width);
                    act = assistant_page(ui, &mut a, &mut lang);
                });
            });
        });
        // On the first page the texts follow the language being picked.
        self.lang = lang;
        match act {
            Wiz::Stay => {}
            Wiz::Next => {
                self.choose_language(lang);
                a.page = Page::Choose;
            }
            Wiz::Back => a.page = Page::Welcome,
            Wiz::Apply => {
                a.progress = Progress::new(a.choices.plan());
                a.page = Page::Run;
                self.advance(&mut a, ctx);
            }
            Wiz::Retry => {
                a.progress.retry();
                self.advance(&mut a, ctx);
            }
            Wiz::Close => {
                if a.page == Page::Welcome {
                    self.choose_language(lang);
                }
                self.refresh();
                return;
            }
        }
        self.assistant = Some(a);
    }

    /// Runs the assistant's next step: one at a time on a thread in the real window (tm plugins
    /// downloads), all at once in tests. The first failure stops it until "Try again".
    fn advance(&self, a: &mut Assistant, ctx: &egui::Context) {
        if a.page != Page::Run || a.running {
            return;
        }
        if self.opts.background {
            if let Some((i, step)) = a.progress.next() {
                a.running = true;
                self.in_background(step.args(), self.step_tx.clone(), move |r| (i, r), ctx);
            }
        } else {
            while let Some((i, step)) = a.progress.next() {
                a.progress
                    .record(i, self.engine.run(&step.args()).map(|_| ()));
            }
        }
    }

    fn keys(&mut self, ctx: &egui::Context) {
        if self.dialog.is_some() {
            return;
        }
        // Ctrl+B folds the list as in editors, even while typing in a field; in the terminal it is
        // tmux's own prefix, so it goes there.
        let in_terminal = self
            .terminal_id
            .is_some_and(|id| ctx.memory(|m| m.has_focus(id)));
        if !in_terminal && ctx.input_mut(|i| i.consume_key(egui::Modifiers::COMMAND, Key::B)) {
            self.list_hidden = !self.list_hidden;
        }
        if ctx.egui_wants_keyboard_input() {
            return;
        }
        let pressed = |k: Key| ctx.input(|i| i.key_pressed(k));
        let step = if pressed(Key::ArrowDown) || pressed(Key::J) {
            1
        } else if pressed(Key::ArrowUp) || pressed(Key::K) {
            -1
        } else if pressed(Key::Home) {
            isize::MIN
        } else if pressed(Key::End) {
            isize::MAX
        } else {
            0
        };
        if step != 0 {
            let to = logic::move_selection(&self.shown(), self.selected.as_deref(), step);
            self.select(to);
        }
        if pressed(Key::Enter) {
            self.on_current(Action::Open, ctx);
        } else if pressed(Key::N) {
            self.ask_new();
        } else if pressed(Key::T) {
            self.open_loose(ctx);
        } else if pressed(Key::R) {
            self.ask_rename();
        } else if pressed(Key::Delete) || pressed(Key::X) {
            self.ask_kill();
        } else if pressed(Key::D) {
            self.detach(ctx);
        } else if pressed(Key::S) {
            self.run(Action::Save, ctx);
        } else if pressed(Key::Slash) {
            self.list_hidden = false;
            self.focus_filter = true;
        } else if pressed(Key::F) && !self.current().is_some_and(|s| s.loose) {
            self.focus_search = true;
        }
    }

    /// File, Edit, Session, View, Help: every item is something a button or a key already does.
    fn menu_bar(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        let t = self.t();
        let (has_session, in_use) = (
            self.current().is_some(),
            self.current().is_some_and(|s| s.attached()),
        );
        let loose = self.current().is_some_and(|s| s.loose);
        let selection = self.live().is_some_and(|t| t.selection_text().is_some());
        let terminal = self.live().is_some();
        egui::MenuBar::new().ui(ui, |ui| {
            ui.menu_button(t.menu_file, |ui| {
                if item(ui, t.m_new, "N", true).clicked() {
                    self.ask_new();
                }
                if item(ui, t.m_loose, "T", true).clicked() {
                    self.open_loose(ctx);
                }
                if item(ui, t.m_save, "S", true).clicked() {
                    self.run(Action::Save, ctx);
                }
                ui.separator();
                // "On" is the filled look of a selected button (the fonts have no check mark).
                if ui
                    .add(egui::Button::selectable(self.notify, t.m_notifications))
                    .clicked()
                {
                    self.toggle_notifications();
                }
                ui.separator();
                if item(ui, t.quit, "", true).clicked() {
                    ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                }
            });
            ui.menu_button(t.menu_edit, |ui| {
                if item(ui, t.copy, "Ctrl+Shift+C", selection).clicked()
                    && let Some(text) = self.live().and_then(|t| t.selection_text())
                {
                    ctx.copy_text(text);
                }
                if item(ui, t.paste, "Ctrl+Shift+V", terminal).clicked() {
                    // The terminal takes the pasted text only while it has the keyboard.
                    if let Some(id) = self.terminal_id {
                        ctx.memory_mut(|m| m.request_focus(id));
                    }
                    ctx.send_viewport_cmd(egui::ViewportCommand::RequestPaste);
                }
                ui.separator();
                if item(ui, t.find_screen, "F", !loose).clicked() {
                    self.focus_search = true;
                }
            });
            ui.menu_button(t.menu_session, |ui| {
                if let Some(choice) = session_items(ui, t, has_session, in_use, loose) {
                    self.session_choice(choice, ctx);
                }
            });
            ui.menu_button(t.menu_view, |ui| {
                // Shown as selected while the list is open, like a checked item.
                let list =
                    egui::Button::selectable(!self.list_hidden, t.m_list).shortcut_text("Ctrl+B");
                if ui.add(list).clicked() {
                    self.list_hidden = !self.list_hidden;
                }
                if !self.opts.fonts.is_empty() {
                    let mut chosen = None;
                    ui.menu_button(t.m_font, |ui| {
                        if ui
                            .selectable_label(self.font.is_none(), t.font_default)
                            .clicked()
                        {
                            chosen = Some(None);
                        }
                        for f in &self.opts.fonts {
                            let on = self.font.as_deref() == Some(f.family.as_str());
                            if ui.selectable_label(on, &f.family).clicked() {
                                chosen = Some(Some(f.family.clone()));
                            }
                        }
                    });
                    if let Some(name) = chosen {
                        self.choose_font(name, ctx);
                        ui.close();
                    }
                }
            });
            ui.menu_button(t.menu_help, |ui| {
                if item(ui, t.about, "", true).clicked() {
                    self.open_dialog(Dialog::About);
                }
            });
        });
    }

    /// A count in the top bar that is also a button: it narrows the list to that state, and a second click
    /// on it lists all again.
    fn count_button(&mut self, ui: &mut egui::Ui, state: logic::Show, text: RichText) {
        let button = egui::Button::selectable(self.show == state, text).frame_when_inactive(false);
        if ui.add(button).clicked() {
            self.show = self.show.toggled(state);
            self.reselect();
        }
    }

    fn top_bar(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        let t = self.t();
        ui.add_space(6.0);
        ui.horizontal(|ui| {
            logo(ui, 34.0, t.logo);
            ui.label(RichText::new("Brasa").strong().size(18.0));
            ui.add_space(12.0);
            let c = logic::counts(&self.sessions);
            ui.label(
                RichText::new(t.count(c.total, t.sessions_one, t.sessions_many))
                    .color(color::MUTED),
            );
            let waiting = attention::count(&self.tracks);
            if waiting == 0 && self.show == logic::Show::Attention {
                // No count left to click to get the list back.
                self.show = logic::Show::All;
                self.reselect();
            }
            let in_use = RichText::new(fill(t.in_use_n, c.live)).color(color::LIVE);
            self.count_button(ui, logic::Show::InUse, in_use);
            let free = RichText::new(t.count(c.free, t.free_one, t.free_many)).color(color::MUTED);
            self.count_button(ui, logic::Show::Free, free);
            if waiting > 0 {
                let text = t.count(waiting, t.need_attention_one, t.need_attention_many);
                let text = RichText::new(text).color(color::EMBER).strong();
                self.count_button(ui, logic::Show::Attention, text);
            }
            ui.label(RichText::new(self.saved_label()).color(color::MUTED));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui.button(t.save).clicked() {
                    self.run(Action::Save, ctx);
                }
                let mut lang = self.lang;
                egui::ComboBox::from_label(t.language)
                    .selected_text(t.name)
                    .show_ui(ui, |ui| {
                        for l in Lang::ALL {
                            ui.selectable_value(&mut lang, l, l.texts().name);
                        }
                    });
                if lang != self.lang {
                    self.choose_language(lang);
                }
            });
        });
        ui.add_space(6.0);
    }

    fn status_line(&self, ui: &mut egui::Ui) {
        let c = if self.status.error {
            color::DANGER
        } else {
            color::SPARK
        };
        ui.add_space(4.0);
        ui.label(RichText::new(&self.status.text).color(c));
        ui.add_space(4.0);
    }

    /// The thin bar on the left that never folds: its icon opens and closes the session list.
    fn activity_bar(&mut self, ui: &mut egui::Ui) {
        let t = self.t();
        ui.add_space(6.0);
        let open = !self.list_hidden;
        if list_icon(ui, t.list, open)
            .on_hover_text(format!("{} (Ctrl+B)", t.list))
            .clicked()
        {
            self.list_hidden = open;
        }
    }

    fn session_list(&mut self, ui: &mut egui::Ui) {
        let t = self.t();
        ui.add_space(8.0);
        ui.horizontal(|ui| {
            if primary(ui, t.new).clicked() {
                self.ask_new();
            }
            if ui.button(t.loose).clicked() {
                self.open_loose(&ui.ctx().clone());
            }
        });
        ui.add_space(6.0);
        let focus = std::mem::take(&mut self.focus_filter);
        if field(ui, t.filter, &mut self.filter, focus, f32::INFINITY).changed() {
            self.reselect();
        }
        let shown: Vec<Session> = self.shown().into_iter().cloned().collect();
        if shown.is_empty() {
            let text = if self.sessions.is_empty() {
                t.none
            } else {
                t.no_match
            };
            ui.label(RichText::new(text).color(color::MUTED));
            return;
        }
        let mut clicked = None;
        let mut chosen = None;
        egui::ScrollArea::vertical()
            .auto_shrink(false)
            .show(ui, |ui| {
                for s in &shown {
                    let selected = self.selected.as_deref() == Some(s.name.as_str());
                    let why = self
                        .tracks
                        .get(&s.name)
                        .and_then(|t| t.attention)
                        .map(|a| a.reason);
                    let row = session_row(ui, s, selected, why.map(|r| (r, reason_text(t, r))));
                    // A right click selects the row, as a left one does, and opens its menu.
                    if row.clicked() || row.secondary_clicked() {
                        clicked = Some(s.name.clone());
                    }
                    row.context_menu(|ui| {
                        if let Some(choice) = session_items(ui, t, true, s.attached(), s.loose) {
                            chosen = Some((s.name.clone(), choice));
                        }
                    });
                }
            });
        self.list_hovered = ui.rect_contains_pointer(ui.max_rect());
        self.select(clicked);
        if let Some((name, choice)) = chosen {
            // The menu belongs to the row it opened on, which may not be the selected one.
            self.select(Some(name));
            self.session_choice(choice, &ui.ctx().clone());
        }
    }

    fn detail(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        let t = self.t();
        ui.add_space(8.0);
        let Some(s) = self.current().cloned() else {
            return;
        };
        ui.horizontal_wrapped(|ui| {
            ui.vertical(|ui| {
                ui.heading(RichText::new(&s.name).strong());
                let info = if s.loose {
                    format!("{} · {}", s.path, t.loose_info)
                } else {
                    let state = if s.attached() { t.in_use } else { t.free };
                    let windows = t.count(s.windows as usize, t.windows_one, t.windows_many);
                    let active = fill(t.active, &s.window);
                    format!("{} · {windows} · {active} · {state}", s.path)
                };
                ui.label(RichText::new(info).color(color::MUTED).small());
            });
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let kill = if s.loose { t.loose_close } else { t.kill };
                if ui
                    .button(RichText::new(kill).color(color::DANGER))
                    .clicked()
                {
                    self.ask_kill();
                }
                if s.loose {
                    return;
                }
                if ui
                    .add_enabled(s.attached(), egui::Button::new(t.detach))
                    .clicked()
                {
                    self.detach(ctx);
                }
                if ui.button(t.rename).clicked() {
                    self.ask_rename();
                }
                let open =
                    egui::Button::new(RichText::new(t.attach).color(Color32::WHITE).strong())
                        .fill(color::EMBER);
                if ui.add(open).clicked() {
                    self.on_current(Action::Open, ctx);
                }
            });
        });
        ui.add_space(8.0);
        if self.live().is_some() {
            if !s.loose {
                self.search_bar(ui, None);
            }
            let label = self.t().terminal;
            let mut id = None;
            if let Some(term) = self.live() {
                egui::Frame::new()
                    .fill(color::SCREEN)
                    .corner_radius(6.0)
                    .inner_margin(8.0)
                    .show(ui, |ui| id = Some(term.show(ui, label).id));
            }
            self.terminal_id = id;
            return;
        }
        let hits = logic::find(&self.preview, &self.search);
        self.search_bar(ui, Some(hits.len()));
        if self.hit >= hits.len() {
            self.hit = 0;
        }
        egui::Frame::new()
            .fill(color::SCREEN)
            .corner_radius(6.0)
            .inner_margin(12.0)
            .show(ui, |ui| {
                egui::ScrollArea::both()
                    .auto_shrink(false)
                    // Follows new output, unless the person is looking for something in it.
                    .stick_to_bottom(self.search.is_empty())
                    .show(ui, |ui| self.screen(ui, &hits));
            });
    }

    /// The search field above the screen. Enter goes to the next match, Shift+Enter to the previous
    /// one. In the terminal tmux searches the whole history (COUNT none); in the text copy, the
    /// matches are counted here.
    fn search_bar(&mut self, ui: &mut egui::Ui, count: Option<usize>) {
        let t = self.t();
        ui.horizontal(|ui| {
            let focus = std::mem::take(&mut self.focus_search);
            let r = field(ui, t.search, &mut self.search, focus, 260.0);
            let enter = r.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter));
            let back = ui.input(|i| i.modifiers.shift);
            let Some(count) = count else {
                let how = if r.changed() {
                    Some(Search::Find(self.search.clone()))
                } else if enter && !self.search.is_empty() {
                    r.request_focus();
                    Some(if back { Search::Previous } else { Search::Next })
                } else {
                    None
                };
                if let Some(how) = how
                    && let Some(Err(e)) = self.live().map(|term| term.search(&how))
                {
                    self.say(e, true);
                }
                return;
            };
            if r.changed() {
                self.hit = 0;
                self.scroll_to_hit = true;
            }
            if enter && count > 0 {
                self.hit = logic::cycle(self.hit, count, if back { -1 } else { 1 });
                self.scroll_to_hit = true;
                r.request_focus();
            }
            if !self.search.is_empty() {
                let (text, c) = if count == 0 {
                    (t.no_matches.to_string(), color::DANGER)
                } else {
                    (t.count(count, t.matches_one, t.matches_many), color::MUTED)
                };
                ui.label(RichText::new(text).color(c));
            }
        });
        ui.add_space(4.0);
    }

    /// The selected session's screen, its matches marked (the one in focus brighter).
    fn screen(&mut self, ui: &mut egui::Ui, hits: &[std::ops::Range<usize>]) {
        use egui::text::{CCursor, LayoutJob, TextFormat};
        let plain = TextFormat {
            font_id: egui::FontId::monospace(13.0),
            color: Color32::from_rgb(0xd6, 0xd7, 0xdc),
            ..Default::default()
        };
        let mut job = LayoutJob::default();
        let mut at = 0;
        for (i, r) in hits.iter().enumerate() {
            job.append(&self.preview[at..r.start], 0.0, plain.clone());
            let (background, color) = if i == self.hit {
                (color::SPARK, color::COAL)
            } else {
                (color::MATCH, color::ASH)
            };
            let mark = TextFormat {
                background,
                color,
                ..plain.clone()
            };
            job.append(&self.preview[r.clone()], 0.0, mark);
            at = r.end;
        }
        job.append(&self.preview[at..], 0.0, plain);
        let galley = ui.ctx().fonts_mut(|f| f.layout_job(job));
        let shown = ui.add(egui::Label::new(galley.clone()));
        if let Some(r) = hits.get(self.hit).filter(|_| self.scroll_to_hit) {
            let char_at = self.preview[..r.start].chars().count();
            let rect = galley.pos_from_cursor(CCursor::new(char_at));
            ui.scroll_to_rect(
                rect.translate(shown.rect.min.to_vec2()),
                Some(egui::Align::Center),
            );
            self.scroll_to_hit = false;
        }
    }

    fn dialog_ui(&self, ctx: &egui::Context, d: &mut Dialog) -> Outcome {
        let focus = self.focus_dialog;
        let response = egui::Modal::new(egui::Id::unique("brasa-dialog")).show(ctx, |ui| {
            ui.set_width(420.0);
            let t = self.t();
            let enter = ui.input(|i| i.key_pressed(Key::Enter));
            match d {
                Dialog::Language(lang) => {
                    let t = lang.texts();
                    ui.heading(t.choose_lang);
                    ui.label(RichText::new(t.choose_text).color(color::MUTED));
                    ui.add_space(8.0);
                    for l in Lang::ALL {
                        ui.radio_value(lang, l, l.texts().name);
                    }
                    ui.add_space(8.0);
                    let ok = primary(ui, t.ok);
                    if ok.clicked() || enter {
                        return Outcome::Chose(*lang);
                    }
                }
                Dialog::New {
                    name,
                    dir,
                    browsing,
                } => {
                    ui.heading(t.new_title);
                    ui.label(RichText::new(t.new_text).color(color::MUTED));
                    ui.add_space(8.0);
                    field(ui, t.name_field, name, focus, f32::INFINITY);
                    field(ui, t.folder, dir, false, f32::INFINITY);
                    // Nobody remembers a path: the folder can be found by walking through them.
                    let idle = self.picking.is_none();
                    if ui.add_enabled(idle, egui::Button::new(t.browse)).clicked() {
                        if !self.own_browser {
                            return Outcome::PickFolder(dir.clone());
                        }
                        *browsing = match browsing {
                            Some(_) => None,
                            None => {
                                Some(folders::Listing::read(folders::start(dir, &self.opts.home)))
                            }
                        };
                    }
                    if let Some(listing) = browsing.as_ref() {
                        match folder_browser(ui, t, listing, &self.opts.home) {
                            Picked::Go(to) => *browsing = Some(folders::Listing::read(to)),
                            Picked::Use(chosen) => {
                                *dir = folders::shorten(&chosen, &self.opts.home);
                                *browsing = None;
                            }
                            Picked::Stay => {}
                        }
                    }
                    ui.add_space(6.0);
                    // The folder is still being chosen: creating now would use the old one.
                    let ready = self.picking.is_none();
                    if let Some(o) = buttons(ui, t, t.create, enter, ready) {
                        return confirm(o, || Action::Create {
                            name: name.clone(),
                            dir: dir.clone(),
                        });
                    }
                }
                Dialog::Rename { old, to } => {
                    ui.heading(fill(t.rename_title, &old));
                    ui.label(RichText::new(t.rename_text).color(color::MUTED));
                    ui.add_space(8.0);
                    field(ui, t.name_field, to, focus, f32::INFINITY);
                    if let Some(o) = buttons(ui, t, t.ok, enter, true) {
                        if *to == *old {
                            return Outcome::Close;
                        }
                        return confirm(o, || Action::Rename {
                            old: old.clone(),
                            to: to.clone(),
                        });
                    }
                }
                Dialog::About => {
                    ui.horizontal(|ui| {
                        logo(ui, 48.0, t.logo);
                        ui.vertical(|ui| {
                            ui.heading(format!("Brasa {}", env!("CARGO_PKG_VERSION")));
                            ui.label(RichText::new(t.about_text).color(color::MUTED));
                        });
                    });
                    ui.add_space(8.0);
                    if primary(ui, t.ok).clicked() || enter {
                        return Outcome::Close;
                    }
                }
                Dialog::Kill(name) => {
                    ui.heading(fill(t.kill_title, &name));
                    ui.label(RichText::new(t.kill_text).color(color::MUTED));
                    ui.add_space(8.0);
                    return danger(ui, t, t.kill_ok, || {
                        Outcome::Run(Action::Kill(name.clone()))
                    });
                }
                Dialog::CloseLoose(name) => {
                    ui.heading(fill(t.loose_title, name.as_str()));
                    ui.label(RichText::new(t.loose_text).color(color::MUTED));
                    ui.add_space(8.0);
                    return danger(ui, t, t.loose_ok, || Outcome::CloseLoose(name.clone()));
                }
                Dialog::Quit => {
                    ui.heading(t.quit_title);
                    ui.label(RichText::new(t.quit_text).color(color::MUTED));
                    ui.add_space(8.0);
                    return danger(ui, t, t.quit_ok, || Outcome::Quit);
                }
            }
            Outcome::Keep
        });
        if response.should_close() && matches!(response.inner, Outcome::Keep) {
            // Escape or a click outside: the language question still needs an answer.
            return if let Dialog::Language(l) = d {
                Outcome::Chose(*l)
            } else {
                Outcome::Close
            };
        }
        response.inner
    }

    /// Test hook (BRASA_SMOKE_FILE): after the first frame, write the names drawn and close.
    fn smoke(&mut self, ctx: &egui::Context) {
        if self.smoke_written || self.opts.smoke_file.is_none() {
            return;
        }
        let mut drawn: String = self
            .shown()
            .iter()
            .map(|s| format!("{}\n", s.name))
            .collect();
        // With a terminal, also what it shows, once it shows something (up to 10 s).
        if !self.terminals.is_empty() {
            let waited = self
                .attached_at
                .values()
                .any(|at| at.elapsed() > Duration::from_secs(10));
            let screen = self.live().map(|t| t.text()).unwrap_or_default();
            if screen.trim().is_empty() && !waited {
                return;
            }
            drawn.push_str(&format!("--- terminal\n{screen}\n"));
        }
        let Some(path) = &self.opts.smoke_file else {
            return;
        };
        if let Err(e) = std::fs::write(path, drawn) {
            eprintln!("brasa: {}: {e}", path.display());
        }
        self.smoke_written = true;
        ctx.send_viewport_cmd(egui::ViewportCommand::Close);
    }
}

impl eframe::App for BrasaApp {
    fn ui(&mut self, ui: &mut egui::Ui, frame: &mut eframe::Frame) {
        if self.window.is_empty()
            && let Ok(handle) = frame.window_handle()
        {
            self.window = crate::picker::parent_id(handle.as_raw());
        }
        BrasaApp::ui(self, ui);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::attention::Seen;
    use egui::{Key, Modifiers};
    use egui_kittest::Harness;
    use egui_kittest::kittest::Queryable;
    use std::sync::Mutex;

    struct Fake {
        sessions: Vec<Session>,
        calls: Mutex<Vec<Vec<String>>>,
        reply: Mutex<Result<String, String>>,
        configured: bool,
        /// A tm command that fails, with its error.
        fail_on: Mutex<Option<(&'static str, &'static str)>>,
        /// What tmux says about each session's windows, and the clock.
        windows: Mutex<HashMap<String, Seen>>,
        now: Mutex<u64>,
        /// The desktop notifications shown: (title, body).
        notices: Mutex<Vec<(String, String)>>,
        /// A tmux server of the test: the window's terminals attach to it and it counts the clients.
        server: Mutex<Option<Vec<(String, String)>>>,
        /// What the system's folder dialog answers, and the folders it was opened in.
        pick: Mutex<Folder>,
        asked: Mutex<Vec<std::path::PathBuf>>,
        parents: Mutex<Vec<String>>,
    }

    impl Engine for Fake {
        fn sessions(&self) -> Vec<Session> {
            let mut sessions = self.sessions.clone();
            if let Some(env) = self.server.lock().unwrap().as_ref() {
                let clients = clients(env);
                for s in &mut sessions {
                    s.clients = clients.iter().filter(|c| **c == s.name).count() as u32;
                }
            }
            sessions
        }
        fn preview(&self, name: &str) -> String {
            format!("screen of {name}")
        }
        fn last_save(&self) -> Option<u64> {
            None
        }
        fn configured(&self) -> bool {
            self.configured
        }
        fn windows(&self) -> HashMap<String, Seen> {
            self.windows.lock().unwrap().clone()
        }
        fn now(&self) -> u64 {
            *self.now.lock().unwrap()
        }
        fn notify(&self, title: &str, body: &str) {
            self.notices
                .lock()
                .unwrap()
                .push((title.into(), body.into()));
        }
        fn terminal(&self, session: &str, _: &egui::Context) -> Option<Terminal> {
            let server = self.server.lock().unwrap();
            Terminal::attach(session, server.as_ref()?, (80, 24), None).ok()
        }
        fn pick_folder(&self, start: &std::path::Path, _: &str, parent: &str) -> Folder {
            self.parents.lock().unwrap().push(parent.to_string());
            self.asked.lock().unwrap().push(start.to_path_buf());
            self.pick.lock().unwrap().clone()
        }
        fn shell(&self, _: &egui::Context) -> Option<Terminal> {
            Terminal::shell("/bin/sh", "/tmp", &[], (80, 24), None).ok()
        }
        fn run(&self, args: &[String]) -> Result<String, String> {
            self.calls.lock().unwrap().push(args.to_vec());
            if let Some((command, error)) = *self.fail_on.lock().unwrap()
                && args.first().map(String::as_str) == Some(command)
            {
                return Err(error.into());
            }
            self.reply.lock().unwrap().clone()
        }
    }

    fn session(name: &str, attached: bool) -> Session {
        Session {
            name: name.into(),
            windows: 1,
            clients: attached as u32,
            window: "bash".into(),
            path: format!("~/{name}"),
            loose: false,
        }
    }

    fn fake(names: &[&str]) -> Arc<Fake> {
        Arc::new(Fake {
            sessions: names
                .iter()
                .enumerate()
                .map(|(i, n)| session(n, i == 0))
                .collect(),
            calls: Mutex::new(Vec::new()),
            reply: Mutex::new(Ok("done".into())),
            configured: true,
            fail_on: Mutex::new(None),
            windows: Mutex::new(HashMap::new()),
            now: Mutex::new(1000),
            notices: Mutex::new(Vec::new()),
            server: Default::default(),
            pick: Mutex::new(Folder::Unavailable),
            asked: Default::default(),
            parents: Default::default(),
        })
    }

    /// A machine where setup has not run yet (brasa installed from a package, say).
    fn unconfigured(names: &[&str]) -> Arc<Fake> {
        let mut f = Arc::try_unwrap(fake(names)).ok().unwrap();
        f.configured = false;
        Arc::new(f)
    }

    fn click(h: &mut Harness<'static, BrasaApp>, label: &str) {
        h.get_by_label(label).click();
        h.run();
    }

    /// A throwaway folder per test, with the language file in it (holding SAVED, if given).
    fn lang_file(test: &str, saved: Option<&str>) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("brasa-app-{test}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("language");
        if let Some(code) = saved {
            std::fs::write(&file, format!("{code}\n")).unwrap();
        }
        file
    }

    fn window(
        engine: Arc<Fake>,
        lang_file: PathBuf,
        smoke_file: Option<PathBuf>,
    ) -> Harness<'static, BrasaApp> {
        window_with_fonts(engine, lang_file, smoke_file, Vec::new())
    }

    fn window_with_fonts(
        engine: Arc<Fake>,
        lang_file: PathBuf,
        smoke_file: Option<PathBuf>,
        fonts: Vec<crate::fonts::Font>,
    ) -> Harness<'static, BrasaApp> {
        window_at(engine, lang_file, smoke_file, fonts, "/home/u")
    }

    /// The window with HOME as the home folder (the folder picker reads it).
    fn window_at(
        engine: Arc<Fake>,
        lang_file: PathBuf,
        smoke_file: Option<PathBuf>,
        fonts: Vec<crate::fonts::Font>,
        home: &str,
    ) -> Harness<'static, BrasaApp> {
        let app = BrasaApp::new(
            engine,
            Options {
                attention_file: lang_file.parent().map(|d| d.join("attention")),
                notify_file: lang_file.parent().map(|d| d.join("notifications")),
                font_file: lang_file.parent().map(|d| d.join("font")),
                fonts,
                lang_file: Some(lang_file),
                locale: "en_US.UTF-8".into(),
                home: home.into(),
                background: false,
                smoke_file,
            },
        );
        let mut h = Harness::builder()
            .with_size(egui::vec2(1000.0, 650.0))
            .build_ui_state(|ui, app: &mut BrasaApp| app.ui(ui), app);
        h.run();
        h
    }

    fn english(test: &str, engine: Arc<Fake>) -> Harness<'static, BrasaApp> {
        window(engine, lang_file(test, Some("en")), None)
    }

    fn calls(f: &Fake) -> Vec<Vec<String>> {
        f.calls.lock().unwrap().clone()
    }

    /// What tmux says about NAME's windows now.
    fn see(f: &Fake, name: &str, activity: u64, bell: bool) {
        f.windows.lock().unwrap().insert(
            name.into(),
            Seen {
                activity,
                bell,
                command: "bash".into(),
            },
        );
    }

    /// The clock moves to NOW and the window polls tmux, as it does every two seconds.
    fn tick(h: &mut Harness<'static, BrasaApp>, f: &Fake, now: u64) {
        *f.now.lock().unwrap() = now;
        h.state_mut().refresh();
        h.run();
    }

    fn listed(h: &Harness<'static, BrasaApp>) -> Vec<String> {
        h.state().shown().iter().map(|s| s.name.clone()).collect()
    }

    /// Three sessions seen once (the window opens), none waiting.
    fn watched(test: &str) -> (Arc<Fake>, Harness<'static, BrasaApp>) {
        let f = fake(&["a", "b", "c"]);
        for n in ["a", "b", "c"] {
            see(&f, n, 100, false);
        }
        let h = english(test, f.clone());
        (f, h)
    }

    #[test]
    fn clicking_a_count_in_the_header_lists_only_those_sessions() {
        // "a" is in use; "b" and "c" are free.
        let (_, mut h) = watched("count-filter");
        click(&mut h, "2 free");
        assert_eq!(listed(&h), ["b", "c"]);
        h.get_by_label("1 in use");
        h.get_by_label("3 sessions");
        click(&mut h, "1 in use");
        assert_eq!(listed(&h), ["a"], "another count replaces the first");
        click(&mut h, "1 in use");
        assert_eq!(
            listed(&h),
            ["a", "b", "c"],
            "the same count again lists them all"
        );
    }

    #[test]
    fn the_count_of_sessions_that_wait_lists_them() {
        let (f, mut h) = watched("count-filter-wait");
        see(&f, "c", 1001, true);
        tick(&mut h, &f, 1002);
        click(&mut h, "1 needs attention");
        assert_eq!(listed(&h), ["c"]);
    }

    #[test]
    fn the_list_goes_back_to_all_when_nothing_waits_any_more() {
        let (f, mut h) = watched("count-filter-wait-ends");
        see(&f, "c", 1001, true);
        tick(&mut h, &f, 1002);
        click(&mut h, "1 needs attention");
        // The list is only "c" now, so it is the one on screen, and what is on screen does not wait.
        tick(&mut h, &f, 1003);
        assert!(h.query_by_label_contains("attention").is_none());
        assert_eq!(
            listed(&h),
            ["a", "b", "c"],
            "no count left to click to get them back"
        );
    }

    #[test]
    fn a_count_and_the_text_filter_both_apply() {
        let (_, mut h) = watched("count-and-text");
        click(&mut h, "2 free");
        h.state_mut().filter = "c".into();
        h.run();
        assert_eq!(listed(&h), ["c"]);
        h.state_mut().filter = "a".into();
        h.run();
        assert!(listed(&h).is_empty(), "\"a\" is in use, not free");
    }

    #[test]
    fn the_selection_moves_to_a_session_that_is_still_listed() {
        let (_, mut h) = watched("count-selection");
        assert_eq!(h.state().selected.as_deref(), Some("a"));
        click(&mut h, "2 free");
        assert_eq!(h.state().selected.as_deref(), Some("b"));
    }

    #[test]
    fn a_session_that_printed_and_went_quiet_comes_to_the_top() {
        let (f, mut h) = watched("attention-top");
        assert_eq!(listed(&h), ["a", "b", "c"]);
        assert!(h.query_by_label_contains("need attention").is_none());
        see(&f, "c", 1005, false);
        tick(&mut h, &f, 1006);
        assert_eq!(listed(&h), ["a", "b", "c"], "it just printed");
        tick(&mut h, &f, 1020);
        assert_eq!(listed(&h), ["c", "a", "b"]);
        h.get_by_label_contains("1 needs attention");
    }

    #[test]
    fn the_name_in_the_window_starts_with_a_capital() {
        let (_, h) = watched("capital-name");
        h.get_by_label("Brasa");
        assert!(h.query_by_label("brasa").is_none());
    }

    #[test]
    fn a_session_that_waits_has_a_badge_named_for_why() {
        let (f, mut h) = watched("attention-badge");
        assert!(h.query_by_label("quiet").is_none());
        assert!(h.query_by_label("bell").is_none());
        see(&f, "c", 1005, false);
        tick(&mut h, &f, 1006);
        tick(&mut h, &f, 1020);
        h.get_by_label("quiet");
        see(&f, "b", 1021, true);
        tick(&mut h, &f, 1022);
        h.get_by_label("bell");
    }

    #[test]
    fn a_bell_comes_to_the_top_and_the_header_counts_them() {
        let (f, mut h) = watched("attention-bell");
        see(&f, "b", 1001, true);
        see(&f, "c", 1001, true);
        tick(&mut h, &f, 1002);
        assert_eq!(listed(&h)[2], "a", "the two that rang first");
        h.get_by_label_contains("2 need attention");
    }

    #[test]
    fn clicking_a_session_that_waits_ends_its_wait() {
        let (f, mut h) = watched("attention-click");
        see(&f, "b", 1001, true);
        tick(&mut h, &f, 1002);
        h.get_by_label_contains("1 needs attention");
        h.get_by_label("b").click();
        h.run();
        assert!(h.query_by_label_contains("need attention").is_none());
    }

    #[test]
    fn the_session_on_screen_never_waits() {
        // "a" is the selected one, in the focused window: the person is looking at it.
        let (f, mut h) = watched("attention-looking");
        see(&f, "a", 1005, true);
        tick(&mut h, &f, 1006);
        tick(&mut h, &f, 1060);
        assert!(h.query_by_label_contains("need attention").is_none());
        assert_eq!(listed(&h), ["a", "b", "c"]);
    }

    #[test]
    fn the_users_quiet_time_is_read_from_the_attention_file() {
        let lang = lang_file("attention-config", Some("en"));
        std::fs::write(lang.parent().unwrap().join("attention"), "quiet=30\n").unwrap();
        let f = fake(&["a", "b"]);
        for n in ["a", "b"] {
            see(&f, n, 100, false);
        }
        let mut h = window(f.clone(), lang, None);
        see(&f, "b", 1005, false);
        tick(&mut h, &f, 1006);
        tick(&mut h, &f, 1025);
        assert!(
            h.query_by_label_contains("need attention").is_none(),
            "20 s of 30"
        );
        tick(&mut h, &f, 1040);
        h.get_by_label_contains("1 needs attention");
    }

    fn notices(f: &Fake) -> Vec<(String, String)> {
        f.notices.lock().unwrap().clone()
    }

    /// The window loses the keyboard focus (another window in front).
    fn behind(h: &mut Harness<'static, BrasaApp>) {
        h.event(egui::Event::WindowFocused(false));
        h.input_mut().focused = false;
        h.run();
    }

    #[test]
    fn a_wait_notifies_the_desktop_when_the_window_is_behind() {
        let (f, mut h) = watched("notify-behind");
        behind(&mut h);
        see(&f, "b", 1001, true);
        tick(&mut h, &f, 1002);
        assert_eq!(notices(&f), [("Brasa".to_string(), "b: bell".to_string())]);
        tick(&mut h, &f, 1004);
        assert_eq!(notices(&f).len(), 1, "once per wait");
    }

    #[test]
    fn nothing_notifies_while_the_window_is_in_front() {
        let (f, mut h) = watched("notify-front");
        see(&f, "b", 1001, true);
        tick(&mut h, &f, 1002);
        h.get_by_label_contains("1 needs attention");
        assert!(notices(&f).is_empty());
    }

    #[test]
    fn several_waits_at_once_are_one_notification() {
        let (f, mut h) = watched("notify-many");
        behind(&mut h);
        see(&f, "b", 1001, true);
        see(&f, "c", 1001, true);
        tick(&mut h, &f, 1002);
        assert_eq!(
            notices(&f),
            [("Brasa".to_string(), "2 need attention".to_string())]
        );
    }

    #[test]
    fn the_terminal_font_is_picked_in_the_view_menu_and_kept() {
        let lang = lang_file("font-menu", Some("en"));
        let file = lang.parent().unwrap().join("font");
        let font = |n: &str| crate::fonts::Font {
            family: n.into(),
            file: "/nonexistent/f.ttf".into(),
        };
        let fonts = vec![font("Alpha Mono"), font("Beta Mono")];
        let mut h = window_with_fonts(fake(&["a"]), lang.clone(), None, fonts.clone());
        click(&mut h, "View");
        h.get_by_label_contains("Terminal font").click();
        h.run();
        h.get_by_label_contains("Alpha Mono");
        h.get_by_label_contains("Default");
        h.get_by_label_contains("Beta Mono").click();
        h.run();
        assert_eq!(std::fs::read_to_string(&file).unwrap().trim(), "Beta Mono");
        assert_eq!(h.state().font.as_deref(), Some("Beta Mono"));
        // A new window starts with it, and Default goes back (no file).
        let mut h = window_with_fonts(fake(&["a"]), lang, None, fonts);
        assert_eq!(h.state().font.as_deref(), Some("Beta Mono"));
        click(&mut h, "View");
        h.get_by_label_contains("Terminal font").click();
        h.run();
        h.get_by_label_contains("Default").click();
        h.run();
        assert!(!file.exists());
        assert_eq!(h.state().font, None);
    }

    #[test]
    fn without_fonts_listed_the_view_menu_has_no_font_entry() {
        let mut h = english("font-none", fake(&["a"]));
        click(&mut h, "View");
        assert!(h.query_by_label_contains("Terminal font").is_none());
    }

    #[test]
    fn notifications_are_turned_off_in_the_file_menu_and_stay_off() {
        let lang = lang_file("notify-off", Some("en"));
        let f = fake(&["a", "b"]);
        for n in ["a", "b"] {
            see(&f, n, 100, false);
        }
        let mut h = window(f.clone(), lang.clone(), None);
        menu(&mut h, "File", "Notifications");
        let saved = std::fs::read_to_string(lang.parent().unwrap().join("notifications")).unwrap();
        assert_eq!(saved.trim(), "off");
        behind(&mut h);
        see(&f, "b", 1001, true);
        tick(&mut h, &f, 1002);
        h.get_by_label_contains("1 needs attention");
        assert!(notices(&f).is_empty(), "the list still shows it");
        // A new window reads the choice back.
        let g = fake(&["a", "b"]);
        for n in ["a", "b"] {
            see(&g, n, 100, false);
        }
        let mut h = window(g.clone(), lang, None);
        behind(&mut h);
        see(&g, "b", 1001, true);
        tick(&mut h, &g, 1002);
        assert!(notices(&g).is_empty());
        // And on again.
        menu(&mut h, "File", "Notifications");
        see(&g, "a", 1003, true);
        tick(&mut h, &g, 1004);
        assert_eq!(notices(&g).len(), 1);
    }

    #[test]
    fn the_attention_texts_in_portuguese() {
        let f = fake(&["a", "b"]);
        for n in ["a", "b"] {
            see(&f, n, 100, false);
        }
        let mut h = window(f.clone(), lang_file("attention-pt", Some("pt")), None);
        see(&f, "b", 1001, true);
        tick(&mut h, &f, 1002);
        h.get_by_label_contains("1 precisa de atenção");
    }

    #[test]
    fn lists_the_sessions_and_previews_the_selected_one() {
        let f = fake(&["api", "book"]);
        let mut h = english("list", f.clone());
        assert!(h.query_by_label("screen of api").is_some());
        h.get_by_label("book").click();
        h.run();
        assert!(h.query_by_label("screen of book").is_some());
        assert!(h.query_by_label("screen of api").is_none());
    }

    #[test]
    fn no_sessions_says_how_to_create_one() {
        let h = english("empty", fake(&[]));
        assert!(
            h.query_by_label("No sessions yet. Create one with New (n).")
                .is_some()
        );
    }

    #[test]
    fn first_run_asks_the_language_and_keeps_the_choice() {
        let file = lang_file("first-run", None);
        let mut h = window(fake(&["api"]), file.clone(), None);
        assert!(h.query_by_label("Choose the language").is_some());
        h.get_by_label("Português").click();
        h.run();
        h.get_by_label("OK").click();
        h.run();
        assert_eq!(std::fs::read_to_string(&file).unwrap(), "pt\n");
        assert!(h.query_by_label("Escolha o idioma").is_none());
        assert!(h.query_by_label("+ Nova").is_some());
    }

    #[test]
    fn a_saved_language_is_not_asked_again() {
        let h = window(fake(&["api"]), lang_file("saved", Some("es")), None);
        assert!(h.query_by_label("Elige el idioma").is_none());
        assert!(h.query_by_label("+ Nueva").is_some());
    }

    #[test]
    fn new_session_runs_tm_create_in_the_folder_typed() {
        let f = fake(&["api"]);
        let mut h = english("new", f.clone());
        h.get_by_label("+ New").click();
        h.run();
        let name = h.get_by_label("Name");
        name.focus();
        name.type_text("api2");
        h.run();
        h.get_by_label("Create").click();
        h.run();
        assert_eq!(calls(&f), [["create", "api2", "/home/u"]]);
    }

    #[test]
    fn the_folder_comes_from_the_systems_dialog() {
        let f = fake(&["a"]);
        *f.pick.lock().unwrap() = Folder::Chosen("/home/u/work".into());
        let mut h = english("system-folder", f.clone());
        h.key_press(Key::N);
        h.run();
        click(&mut h, "Browse…");
        h.run();
        assert_eq!(f.asked.lock().unwrap().len(), 1);
        let Some(Dialog::New { dir, browsing, .. }) = &h.state().dialog else {
            panic!("the dialog stays open");
        };
        assert_eq!(dir, "~/work");
        assert!(browsing.is_none(), "no list of our own");
    }

    #[test]
    fn the_systems_dialog_is_told_which_window_asks() {
        let f = fake(&["a"]);
        let mut h = english("system-folder-parent", f.clone());
        h.state_mut().window = "x11:2a".into();
        h.key_press(Key::N);
        h.run();
        click(&mut h, "Browse…");
        assert_eq!(*f.parents.lock().unwrap(), ["x11:2a"]);
    }

    #[test]
    fn a_cancelled_system_dialog_changes_nothing() {
        let f = fake(&["a"]);
        *f.pick.lock().unwrap() = Folder::Cancelled;
        let mut h = english("system-folder-cancel", f.clone());
        h.key_press(Key::N);
        h.run();
        click(&mut h, "Browse…");
        h.run();
        let Some(Dialog::New { dir, browsing, .. }) = &h.state().dialog else {
            panic!("the dialog stays open");
        };
        assert_eq!((dir.as_str(), browsing.is_none()), ("~", true));
    }

    #[test]
    fn nothing_is_created_while_the_systems_dialog_is_open() {
        let f = fake(&["a"]);
        let mut h = english("system-folder-busy", f.clone());
        h.key_press(Key::N);
        h.run();
        if let Some(Dialog::New { name, .. }) = &mut h.state_mut().dialog {
            *name = "work".into();
        }
        // The dialog is open: nothing has answered yet.
        let (_answer, rx) = channel();
        h.state_mut().picking = Some(rx);
        h.run();
        h.key_press(Key::Enter);
        h.run();
        h.get_by_label("Create").click();
        h.run();
        assert!(calls(&f).is_empty(), "the folder is still being chosen");
        assert!(h.state().dialog.is_some());
    }

    #[test]
    fn the_folder_can_be_picked_by_browsing() {
        let folders = ["alpha", "beta/inner", ".hidden"].map(String::from);
        let (home, mut h, f) = picker_over("pick", &folders, &["note.txt"]);
        h.get_by_label("alpha");
        h.get_by_label("beta");
        assert!(
            h.query_by_label("note.txt").is_none(),
            "files are not folders"
        );
        assert!(h.query_by_label(".hidden").is_none());
        h.get_by_label("beta").click();
        h.run();
        h.get_by_label("inner");
        assert!(h.query_by_label("alpha").is_none(), "now inside beta");
        h.get_by_label("Up").click();
        h.run();
        h.get_by_label("alpha");
        h.get_by_label("beta").click();
        h.run();
        h.get_by_label("Use this folder").click();
        h.run();
        let name = h.get_by_label("Name");
        name.focus();
        name.type_text("api2");
        h.run();
        h.get_by_label("Create").click();
        h.run();
        let dir = home.join("beta").display().to_string();
        assert_eq!(calls(&f), [["create", "api2", dir.as_str()]]);
    }

    /// The window with a home folder holding the folders NAMES and the FILES, the new-session dialog open on Browse.
    fn picker_over(
        test: &str,
        names: &[String],
        files: &[&str],
    ) -> (PathBuf, Harness<'static, BrasaApp>, Arc<Fake>) {
        let home = std::env::temp_dir().join(format!("brasa-{test}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&home);
        for n in names {
            std::fs::create_dir_all(home.join(n)).unwrap();
        }
        for f in files {
            std::fs::write(home.join(f), "x").unwrap();
        }
        let f = fake(&["api"]);
        let mut h = window_at(
            f.clone(),
            lang_file(test, Some("en")),
            None,
            Vec::new(),
            home.to_str().unwrap(),
        );
        h.get_by_label("+ New").click();
        h.run();
        h.get_by_label("Browse…").click();
        // The desktop is asked first; its answer ("no dialog") brings the list a frame later.
        h.run_steps(8);
        h.run();
        (home, h, f)
    }

    #[test]
    fn the_picker_reads_the_folder_when_it_moves_not_on_every_frame() {
        // A folder with many entries, or on a slow disk, would stall every frame if it were read each time.
        let (home, mut h, _) = picker_over("pick-once", &["one".to_string()], &[]);
        h.get_by_label("one");
        std::fs::create_dir(home.join("late")).unwrap();
        h.run();
        h.run();
        assert!(
            h.query_by_label("late").is_none(),
            "not read again by a frame"
        );
        h.get_by_label("Home").click();
        h.run();
        h.get_by_label("late");
    }

    #[test]
    fn a_folder_with_thousands_of_entries_draws_only_the_ones_in_view() {
        let names: Vec<String> = (0..3000).map(|i| format!("d{i:04}")).collect();
        let (_, h, _) = picker_over("pick-many", &names, &[]);
        h.get_by_label("d0000");
        assert!(
            h.query_by_label("d2999").is_none(),
            "the last one is far below the view"
        );
    }

    #[test]
    fn kill_asks_first_and_runs_only_when_confirmed() {
        let f = fake(&["api", "book"]);
        let mut h = english("kill", f.clone());
        h.get_by_label("book").click();
        h.run();
        h.get_by_label("Kill").click();
        h.run();
        assert!(h.query_by_label("Kill \"book\"?").is_some());
        assert!(calls(&f).is_empty());
        h.get_by_label("Cancel").click();
        h.run();
        assert!(calls(&f).is_empty());
        h.get_by_label("Kill").click();
        h.run();
        h.get_by_label("Kill it").click();
        h.run();
        assert_eq!(calls(&f), [["kill", "book"]]);
    }

    #[test]
    fn rename_replaces_the_name() {
        let f = fake(&["api"]);
        let mut h = english("rename", f.clone());
        h.get_by_label("Rename").click();
        h.run();
        let name = h.get_by_label("Name");
        name.focus();
        h.key_press_modifiers(Modifiers::COMMAND, Key::A);
        h.get_by_label("Name").type_text("web");
        h.run();
        h.get_by_label("OK").click();
        h.run();
        assert_eq!(calls(&f), [["rename", "api", "web"]]);
    }

    #[test]
    fn open_detach_and_save_run_tm() {
        let f = fake(&["api"]);
        let mut h = english("buttons", f.clone());
        for label in ["Open in terminal", "Detach", "Save now"] {
            h.get_by_label(label).click();
            h.run();
        }
        assert_eq!(
            calls(&f),
            [
                vec!["open", "--", "api"],
                vec!["detach", "api"],
                vec!["save"]
            ]
        );
    }

    #[test]
    fn right_click_on_a_session_opens_its_menu_and_selects_it() {
        let f = fake(&["api", "book"]);
        let mut h = english("context-open", f.clone());
        assert!(h.query_by_label("screen of api").is_some());
        h.get_by_label("book").click_secondary();
        h.run();
        for item in [
            "Open in a terminal window",
            "Rename session",
            "Detach clients",
            "Kill session",
        ] {
            assert!(h.query_by_label_contains(item).is_some(), "{item}");
        }
        assert!(h.query_by_label("screen of book").is_some(), "selected");
    }

    #[test]
    fn the_context_menu_acts_on_the_row_clicked_not_the_one_selected_before() {
        let f = fake(&["api", "book"]);
        let mut h = english("context-kill", f.clone());
        h.get_by_label("book").click_secondary();
        h.run();
        h.get_by_label_contains("Kill session").click();
        h.run();
        assert!(h.query_by_label("Kill \"book\"?").is_some());
        assert!(calls(&f).is_empty(), "it asks first");
    }

    #[test]
    fn the_context_menu_opens_and_detaches_the_session() {
        let f = fake(&["api", "book"]);
        let mut h = english("context-actions", f.clone());
        // "api" is in use: it can be detached. It is selected from the start, so its name is also the
        // title of the detail pane: the row is the list box option.
        h.get_by_role_and_label(egui::Role::ListBoxOption, "api")
            .click_secondary();
        h.run();
        h.get_by_label_contains("Open in a terminal window").click();
        h.run();
        h.get_by_role_and_label(egui::Role::ListBoxOption, "api")
            .click_secondary();
        h.run();
        h.get_by_label_contains("Detach clients").click();
        h.run();
        assert_eq!(
            calls(&f),
            [vec!["open", "--", "api"], vec!["detach", "api"]]
        );
    }

    #[test]
    fn the_context_menu_renames_and_detach_is_off_for_a_free_session() {
        let f = fake(&["api", "book"]);
        let mut h = english("context-free", f.clone());
        h.get_by_label("book").click_secondary();
        h.run();
        h.get_by_label_contains("Detach clients").click();
        h.run();
        assert!(calls(&f).is_empty(), "book is free: nothing to detach");
        h.get_by_role_and_label(egui::Role::ListBoxOption, "book")
            .click_secondary();
        h.run();
        h.get_by_label_contains("Rename session").click();
        h.run();
        assert!(h.query_by_label("Name").is_some(), "the rename box opened");
    }

    #[test]
    fn detach_is_off_for_a_free_session() {
        let f = fake(&["api", "book"]);
        let mut h = english("detach-off", f.clone());
        h.get_by_label("book").click();
        h.run();
        h.get_by_label("Detach").click();
        h.run();
        assert!(calls(&f).is_empty());
    }

    /// The session of each client of the test's tmux server, sorted.
    fn clients(env: &[(String, String)]) -> Vec<String> {
        let out = std::process::Command::new("tmux")
            .args(["list-clients", "-F", "#{session_name}"])
            .envs(env.iter().cloned())
            .env_remove("TMUX")
            .output()
            .unwrap();
        let mut names: Vec<String> = String::from_utf8_lossy(&out.stdout)
            .lines()
            .map(Into::into)
            .collect();
        names.sort();
        names
    }

    /// The window on a real tmux server with the sessions "api" (selected) and "book".
    fn attached(
        test: &str,
    ) -> (
        crate::terminal::tests::Server,
        Arc<Fake>,
        Harness<'static, BrasaApp>,
    ) {
        let server = crate::terminal::tests::Server::new(test);
        server.session("api", "hello");
        server.session("book", "hello");
        let f = fake(&["api", "book"]);
        *f.server.lock().unwrap() = Some(server.env.clone());
        let mut h = english(test, f.clone());
        settle(&mut h, &server, &["api"]);
        (server, f, h)
    }

    /// Frames and refreshes until the server's clients are on WANT (up to 5 s).
    fn settle(
        h: &mut Harness<'static, BrasaApp>,
        server: &crate::terminal::tests::Server,
        want: &[&str],
    ) {
        let start = std::time::Instant::now();
        loop {
            h.run_steps(2);
            h.state_mut().refresh();
            let now = clients(&server.env);
            if now == want {
                h.run_steps(2);
                return;
            }
            assert!(
                start.elapsed().as_secs() < 5,
                "clients {now:?}, want {want:?}"
            );
            std::thread::sleep(Duration::from_millis(50));
        }
    }

    /// Time for the window to attach again, if it wrongly wants to.
    fn wait(h: &mut Harness<'static, BrasaApp>) {
        std::thread::sleep(Duration::from_millis(1200));
        h.run_steps(2);
        h.state_mut().refresh();
        std::thread::sleep(Duration::from_millis(300));
        h.run_steps(2);
    }

    #[test]
    fn choosing_another_session_keeps_the_previous_one_in_use() {
        let (server, _, mut h) = attached("tabs");
        h.get_by_label("1 in use");
        click(&mut h, "book");
        settle(&mut h, &server, &["api", "book"]);
        h.get_by_label("2 in use");
    }

    #[test]
    fn detach_frees_the_session_until_it_is_chosen_again() {
        let (server, f, mut h) = attached("tabs-detach");
        h.get_by_label("Detach").click();
        h.run();
        settle(&mut h, &server, &[]);
        wait(&mut h);
        assert!(clients(&server.env).is_empty(), "no attach on its own");
        assert_eq!(calls(&f), [["detach", "api"]]);
        click(&mut h, "book");
        settle(&mut h, &server, &["book"]);
        click(&mut h, "api");
        settle(&mut h, &server, &["api", "book"]);
    }

    // Ctrl+b d inside the window is a detach too.
    #[test]
    fn a_detach_from_inside_the_terminal_is_not_undone() {
        let (server, _, mut h) = attached("tabs-inside");
        server.tmux(&["detach-client", "-s", "=api"]);
        settle(&mut h, &server, &[]);
        wait(&mut h);
        assert!(clients(&server.env).is_empty(), "no attach on its own");
    }

    #[test]
    fn the_selection_follows_a_client_moved_from_inside_the_terminal() {
        let (server, _, mut h) = attached("tabs-moved");
        server.tmux(&["switch-client", "-t", "=book"]);
        settle(&mut h, &server, &["book"]);
        assert_eq!(h.state().selected.as_deref(), Some("book"));
    }

    // tmux keeps no bell flag for a session with a client: the window hears it itself.
    #[test]
    fn a_bell_in_a_session_off_the_screen_flags_it() {
        let (server, f, mut h) = attached("tabs-bell");
        see(&f, "api", 100, false);
        see(&f, "book", 100, false);
        click(&mut h, "book");
        settle(&mut h, &server, &["api", "book"]);
        server.tmux(&["send-keys", "-t", "=api:", "printf '\\a'", "Enter"]);
        let start = std::time::Instant::now();
        while h.state().tracks["api"].attention.is_none() {
            assert!(start.elapsed().as_secs() < 5, "the bell was lost");
            std::thread::sleep(Duration::from_millis(50));
            h.run_steps(1);
            h.state_mut().refresh();
        }
    }

    // Opening makes it "in use", which the "free" list leaves out: without keeping the selected one
    // listed, the selection would jump on and open every session in turn.
    #[test]
    fn a_session_opened_from_the_free_list_stays_there_while_selected() {
        let (server, _, mut h) = attached("tabs-free");
        click(&mut h, "1 free");
        settle(&mut h, &server, &["api", "book"]);
        wait(&mut h);
        assert_eq!(h.state().selected.as_deref(), Some("book"));
        assert_eq!(listed(&h), ["book"]);
    }

    #[test]
    fn errors_from_tm_show_in_the_status_line() {
        let f = fake(&["api"]);
        *f.reply.lock().unwrap() = Err("No session 'x'.".into());
        let mut h = english("error", f.clone());
        h.get_by_label("Save now").click();
        h.run();
        assert!(h.query_by_label("No session 'x'.").is_some());
    }

    #[test]
    fn tm_missing_says_how_to_install_it() {
        let f = fake(&["api"]);
        *f.reply.lock().unwrap() = Err("could not run tm: No such file or directory".into());
        let mut h = english("no-tm", f.clone());
        h.get_by_label("Save now").click();
        h.run();
        assert!(
            h.query_by_label(
                "tm was not found. Install Brasa with: make setup (in the repository folder)."
            )
            .is_some()
        );
    }

    #[test]
    fn the_filter_narrows_the_list() {
        let mut h = english("filter", fake(&["api", "book"]));
        let filter = h.get_by_label("Filter sessions");
        filter.focus();
        filter.type_text("bo");
        h.run();
        assert!(h.query_by_label("api").is_none());
        assert!(h.query_by_label("screen of book").is_some());
    }

    #[test]
    fn keys_move_the_selection_and_open_it() {
        let f = fake(&["api", "book"]);
        let mut h = english("keys", f.clone());
        h.key_press(Key::ArrowDown);
        h.run();
        assert!(h.query_by_label("screen of book").is_some());
        h.key_press(Key::Enter);
        h.run();
        assert_eq!(calls(&f), [["open", "--", "book"]]);
    }

    #[test]
    fn the_screen_search_counts_the_matches() {
        let mut h = english("search", fake(&["api", "book"]));
        let search = h.get_by_label("Search the screen");
        search.focus();
        search.type_text("E");
        h.run();
        // "screen of api": two e's.
        assert!(h.query_by_label("2 matches").is_some());
        h.get_by_label("Search the screen").type_text("zz");
        h.run();
        assert!(h.query_by_label("No match").is_some());
    }

    #[test]
    fn f_puts_the_keyboard_in_the_screen_search() {
        let mut h = english("search-key", fake(&["api"]));
        h.key_press(Key::F);
        h.run();
        h.event(egui::Event::Text("api".into()));
        h.run();
        assert!(h.query_by_label("1 match").is_some());
    }

    #[test]
    fn the_sessions_icon_folds_and_unfolds_the_list() {
        let mut h = english("fold", fake(&["api", "book"]));
        h.get_by_label("Sessions").click();
        h.run();
        assert!(h.query_by_label("book").is_none());
        assert!(h.query_by_label("screen of api").is_some());
        // The icon stays where it was, to open the list again.
        h.get_by_label("Sessions").click();
        h.run();
        assert!(h.query_by_label("book").is_some());
    }

    #[test]
    fn ctrl_b_folds_the_list_as_in_editors() {
        let mut h = english("fold-key", fake(&["api", "book"]));
        h.key_press_modifiers(Modifiers::COMMAND, Key::B);
        h.run();
        assert!(h.query_by_label("book").is_none());
        h.key_press_modifiers(Modifiers::COMMAND, Key::B);
        h.run();
        assert!(h.query_by_label("book").is_some());
    }

    /// Opens the menu TITLE and clicks ITEM in it (an item's name ends with its key).
    fn menu(h: &mut Harness<'static, BrasaApp>, title: &str, item: &str) {
        click(h, title);
        h.get_by_label_contains(item).click();
        h.run();
    }

    #[test]
    fn the_menu_bar_has_the_usual_menus() {
        let h = english("menus", fake(&["api"]));
        for title in ["File", "Edit", "Session", "View", "Help"] {
            assert!(h.query_by_label(title).is_some(), "{title}");
        }
    }

    #[test]
    fn the_menus_in_portuguese() {
        let h = window(fake(&["api"]), lang_file("menus-pt", Some("pt")), None);
        for title in ["Arquivo", "Editar", "Sessão", "Exibir", "Ajuda"] {
            assert!(h.query_by_label(title).is_some(), "{title}");
        }
    }

    #[test]
    fn the_file_menu_makes_and_saves_sessions() {
        let f = fake(&["api"]);
        let mut h = english("file-menu", f.clone());
        menu(&mut h, "File", "New session…");
        assert!(h.query_by_label("Name").is_some());
        h.get_by_label("Cancel").click();
        h.run();
        menu(&mut h, "File", "Save all sessions");
        assert_eq!(calls(&f), [["save"]]);
    }

    #[test]
    fn the_session_menu_acts_on_the_selected_session() {
        let f = fake(&["api", "book"]);
        let mut h = english("session-menu", f.clone());
        menu(&mut h, "Session", "Open in a terminal window");
        menu(&mut h, "Session", "Rename session…");
        assert!(h.query_by_label("Rename \"api\"").is_some());
        h.get_by_label("Cancel").click();
        h.run();
        menu(&mut h, "Session", "Kill session…");
        assert!(h.query_by_label("Kill \"api\"?").is_some());
        h.get_by_label("Cancel").click();
        h.run();
        menu(&mut h, "Session", "Detach clients");
        // Asking is not doing: only the open and the detach ran.
        assert_eq!(
            calls(&f),
            [vec!["open", "--", "api"], vec!["detach", "api"]]
        );
    }

    #[test]
    fn the_view_menu_folds_the_list_and_finds_on_the_screen() {
        let mut h = english("view-menu", fake(&["api", "book"]));
        menu(&mut h, "View", "Session list");
        assert!(h.query_by_label("book").is_none());
        menu(&mut h, "View", "Session list");
        assert!(h.query_by_label("book").is_some());
        menu(&mut h, "Edit", "Find on screen");
        h.event(egui::Event::Text("api".into()));
        h.run();
        assert!(h.query_by_label("1 match").is_some());
    }

    #[test]
    fn help_tells_what_brasa_is_and_its_version() {
        let mut h = english("about", fake(&["api"]));
        menu(&mut h, "Help", "About Brasa");
        assert!(
            h.query_by_label(concat!("Brasa ", env!("CARGO_PKG_VERSION")))
                .is_some()
        );
        h.get_by_label("OK").click();
        h.run();
        assert!(
            h.query_by_label(concat!("Brasa ", env!("CARGO_PKG_VERSION")))
                .is_none()
        );
    }

    #[test]
    fn quit_closes_the_window() {
        let mut h = english("quit", fake(&["api"]));
        click(&mut h, "File");
        h.get_by_label_contains("Quit").click();
        h.step();
        let closing = h
            .output()
            .viewport_output
            .values()
            .any(|v| v.commands.contains(&egui::ViewportCommand::Close));
        assert!(closing);
    }

    #[test]
    fn the_logo_is_the_icon_not_a_dot() {
        let h = english("logo", fake(&["api"]));
        assert!(h.query_by_label("Brasa logo").is_some());
        let h = window(unconfigured(&["api"]), lang_file("logo-wiz", None), None);
        assert!(h.query_by_label("Brasa logo").is_some());
    }

    #[test]
    fn the_assistant_greets_a_machine_not_set_up() {
        let h = window(unconfigured(&["api"]), lang_file("wiz-greet", None), None);
        assert!(h.query_by_label("Welcome to Brasa").is_some());
        // The language is picked on its first page, not in a dialog of its own.
        assert!(h.query_by_label("Choose the language").is_none());
    }

    #[test]
    fn no_assistant_once_set_up() {
        let h = english("wiz-none", fake(&["api"]));
        assert!(h.query_by_label("Welcome to Brasa").is_none());
    }

    #[test]
    fn the_assistant_runs_the_chosen_steps_through_tm() {
        let f = unconfigured(&["api"]);
        let mut h = english("wiz-run", f.clone());
        click(&mut h, "Next");
        click(&mut h, "The tm command in the terminal");
        click(&mut h, "Set up");
        assert_eq!(calls(&f), [["conf"], ["plugins"], ["boot"]]);
        assert!(h.query_by_label("All set").is_some());
        click(&mut h, "Open Brasa");
        assert!(h.query_by_label("+ New").is_some());
        assert!(h.query_by_label("All set").is_none());
    }

    #[test]
    fn coming_back_at_boot_needs_the_tmux_settings() {
        let f = unconfigured(&["api"]);
        let mut h = english("wiz-boot", f.clone());
        click(&mut h, "Next");
        click(&mut h, "tmux settings from Brasa");
        click(&mut h, "Set up");
        assert_eq!(calls(&f), [["link"]]);
    }

    #[test]
    fn a_failed_step_shows_why_and_runs_again() {
        let f = unconfigured(&["api"]);
        *f.fail_on.lock().unwrap() = Some(("plugins", "Could not clone TPM."));
        let mut h = english("wiz-fail", f.clone());
        click(&mut h, "Next");
        click(&mut h, "Set up");
        assert_eq!(calls(&f), [["conf"], ["plugins"]]);
        assert!(h.query_by_label("Could not clone TPM.").is_some());
        assert!(h.query_by_label("All set").is_none());
        *f.fail_on.lock().unwrap() = None;
        click(&mut h, "Try again");
        assert_eq!(
            calls(&f),
            [["conf"], ["plugins"], ["plugins"], ["link"], ["boot"]]
        );
        assert!(h.query_by_label("All set").is_some());
    }

    #[test]
    fn the_language_picked_in_the_assistant_is_kept() {
        let file = lang_file("wiz-lang", None);
        let mut h = window(unconfigured(&["api"]), file.clone(), None);
        click(&mut h, "Português");
        click(&mut h, "Próximo");
        assert_eq!(std::fs::read_to_string(&file).unwrap(), "pt\n");
        assert!(h.query_by_label("O que configurar").is_some());
    }

    #[test]
    fn not_now_goes_to_the_sessions_without_running_anything() {
        let f = unconfigured(&["api"]);
        let mut h = english("wiz-skip", f.clone());
        click(&mut h, "Not now");
        assert!(h.query_by_label("+ New").is_some());
        assert!(calls(&f).is_empty());
    }

    #[test]
    fn the_window_asks_to_come_to_the_front_once() {
        // Opened from a terminal, GNOME may put a new window behind the others.
        let lang = lang_file("focus", Some("en"));
        let mut app = BrasaApp::new(
            fake(&["api"]),
            Options {
                attention_file: None,
                notify_file: None,
                font_file: None,
                fonts: Vec::new(),
                lang_file: Some(lang),
                locale: "en_US.UTF-8".into(),
                home: "/home/u".into(),
                background: false,
                smoke_file: None,
            },
        );
        let ctx = egui::Context::default();
        let mut frame = || {
            let mut out = ctx.run_ui(egui::RawInput::default(), |ui| app.ui(ui));
            // No renderer here to take the fonts' textures.
            out.textures_delta.clear();
            out.viewport_output
                .into_values()
                .flat_map(|v| v.commands)
                .collect::<Vec<_>>()
        };
        use egui::{ViewportCommand as C, WindowLevel as L};
        // GNOME ignores a focus request it did not see a click for, but keeps a window raised over
        // the others: above them for a frame, then back to normal, on top.
        let first = frame();
        assert!(first.contains(&C::Focus));
        assert!(first.contains(&C::WindowLevel(L::AlwaysOnTop)));
        assert!(frame().contains(&C::WindowLevel(L::Normal)));
        assert!(frame().is_empty());
    }

    #[test]
    fn smoke_file_gets_the_names_drawn() {
        let dir = lang_file("smoke", Some("en"));
        let out = dir.with_file_name("drawn");
        let _h = window(fake(&["api", "book"]), dir, Some(out.clone()));
        assert_eq!(std::fs::read_to_string(out).unwrap(), "api\nbook\n");
    }

    // --- loose terminals: a shell in the window, without tmux ----------------------------------

    /// Waits for the shell of the selected loose terminal to have (or not have) a program running.
    fn busy_is(h: &mut Harness<'static, BrasaApp>, want: bool) {
        let start = Instant::now();
        while h.state_mut().live().expect("a terminal").busy() != want {
            assert!(start.elapsed() < Duration::from_secs(5), "busy != {want}");
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    fn loose(test: &str) -> (Arc<Fake>, Harness<'static, BrasaApp>) {
        let (f, mut h) = watched(test);
        click(&mut h, "Loose terminal");
        (f, h)
    }

    fn start_program(h: &mut Harness<'static, BrasaApp>) {
        h.state_mut().live().unwrap().send(b"sleep 30\n".to_vec());
        busy_is(h, true);
    }

    #[test]
    fn a_loose_terminal_is_listed_and_shown_but_is_not_a_session() {
        let (f, mut h) = loose("loose-list");
        assert_eq!(h.state().selected.as_deref(), Some("terminal:1"));
        assert!(h.state_mut().live().is_some());
        h.get_by_label("3 sessions");
        h.get_by_label("2 free");
        tick(&mut h, &f, 1002);
        assert!(listed(&h).contains(&"terminal:1".to_string()));
        click(&mut h, "Loose terminal");
        assert_eq!(h.state().selected.as_deref(), Some("terminal:2"));
        assert!(calls(&f).is_empty(), "tm has no part in it");
    }

    #[test]
    fn what_needs_tmux_does_nothing_on_a_loose_terminal() {
        let (f, mut h) = loose("loose-actions");
        for key in [Key::Enter, Key::R, Key::D] {
            h.key_press(key);
            h.run();
        }
        assert!(h.state().dialog.is_none());
        assert!(calls(&f).is_empty());
    }

    #[test]
    fn a_tmux_attach_typed_in_a_loose_terminal_leaves_it_loose() {
        let (server, _, mut h) = attached("loose-attach");
        click(&mut h, "Loose terminal");
        // exec: the tmux client takes the shell's own process.
        let socket = &server.env[0];
        let command = format!(
            "exec env -u TMUX {}='{}' tmux attach -t =book\n",
            socket.0, socket.1
        );
        h.state_mut().live().unwrap().send(command.into_bytes());
        settle(&mut h, &server, &["api", "book"]);
        assert!(listed(&h).contains(&"terminal:1".to_string()));
        assert_eq!(h.state().selected.as_deref(), Some("terminal:1"));
    }

    #[test]
    fn the_search_key_leaves_nothing_pending_on_a_loose_terminal() {
        let (_, mut h) = loose("loose-find");
        h.key_press(Key::F);
        h.run();
        assert!(!h.state().focus_search);
    }

    #[test]
    fn loose_terminals_keep_the_order_they_were_opened_in() {
        let (f, mut h) = loose("loose-order");
        for _ in 0..11 {
            h.state_mut().open_loose(&egui::Context::default());
        }
        let want: Vec<String> = (1..=12).map(|i| format!("terminal:{i}")).collect();
        for now in [1002, 1004, 1006] {
            *f.now.lock().unwrap() = now;
            // The mouse away from the list: over it, the window holds the order still by itself.
            h.state_mut().list_hovered = false;
            h.state_mut().refresh();
            let rows: Vec<String> = listed(&h)
                .into_iter()
                .filter(|n| n.starts_with("terminal:"))
                .collect();
            assert_eq!(rows, want);
        }
    }

    #[test]
    fn closing_an_idle_loose_terminal_does_not_ask() {
        let (f, mut h) = loose("loose-close");
        h.key_press(Key::Delete);
        h.run();
        assert!(h.state().dialog.is_none());
        assert_eq!(listed(&h), ["a", "b", "c"]);
        assert!(calls(&f).is_empty());
    }

    #[test]
    fn closing_a_loose_terminal_with_a_program_running_asks_first() {
        let (_, mut h) = loose("loose-busy");
        start_program(&mut h);
        h.key_press(Key::Delete);
        h.run();
        click(&mut h, "Cancel");
        assert!(listed(&h).contains(&"terminal:1".to_string()));
        h.key_press(Key::Delete);
        h.run();
        click(&mut h, "Close it");
        assert_eq!(listed(&h), ["a", "b", "c"]);
    }

    #[test]
    fn a_loose_terminal_whose_shell_ended_leaves_the_list() {
        let (_, mut h) = loose("loose-exit");
        h.state_mut().live().unwrap().send(b"exit\n".to_vec());
        let start = Instant::now();
        while listed(&h).contains(&"terminal:1".to_string()) {
            assert!(start.elapsed() < Duration::from_secs(5), "still listed");
            std::thread::sleep(Duration::from_millis(20));
            h.run();
        }
        assert_eq!(h.state().selected.as_deref(), Some("a"));
    }

    fn ask_to_close_the_window(h: &mut Harness<'static, BrasaApp>) {
        h.input_mut()
            .viewports
            .get_mut(&egui::ViewportId::ROOT)
            .unwrap()
            .events
            .push(egui::ViewportEvent::Close);
        h.step();
        h.input_mut()
            .viewports
            .get_mut(&egui::ViewportId::ROOT)
            .unwrap()
            .events
            .clear();
        h.run();
    }

    #[test]
    fn closing_the_window_asks_while_a_loose_terminal_runs_something() {
        let (_, mut h) = loose("loose-quit");
        ask_to_close_the_window(&mut h);
        assert!(
            h.state().dialog.is_none(),
            "an idle shell is not asked about"
        );
        start_program(&mut h);
        ask_to_close_the_window(&mut h);
        h.get_by_label("Close the window");
        click(&mut h, "Cancel");
        assert!(h.state().dialog.is_none());
    }
}
