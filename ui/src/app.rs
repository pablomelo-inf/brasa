//! The brasa window. `BrasaApp::ui` draws it; eframe shows it on screen and the tests drive the same
//! code with egui_kittest, through a fake engine.

use crate::config;
use crate::engine::{Action, Engine};
use crate::i18n::{Lang, Texts, fill};
use crate::logic::{self, Age};
use crate::tmux::Session;
use eframe::egui::{self, Color32, Key, RichText};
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
    New { name: String, dir: String },
    Rename { old: String, to: String },
    Kill(String),
}

/// What the person did in the dialog this frame.
enum Outcome {
    Keep,
    Close,
    Chose(Lang),
    Run(Action),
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
    preview: String,
    last_save: Option<u64>,
    status: Status,
    dialog: Option<Dialog>,
    /// Put the keyboard in the dialog's first field (or the filter) on the next frame.
    focus_dialog: bool,
    focus_filter: bool,
    /// The search in the screen preview: its text, the match in focus, and whether to scroll to it.
    search: String,
    hit: usize,
    scroll_to_hit: bool,
    focus_search: bool,
    /// The session list folded away (the icon in the bar on the left opens it again, as in VS Code).
    list_hidden: bool,
    refreshed: Instant,
    previewed: Instant,
    done_tx: Sender<Result<String, String>>,
    done_rx: Receiver<Result<String, String>>,
    smoke_written: bool,
}

impl BrasaApp {
    pub fn new(engine: Arc<dyn Engine>, opts: Options) -> Self {
        let saved = opts.lang_file.as_deref().and_then(config::read_language);
        let lang = Lang::pick(saved.as_deref(), &opts.locale);
        // Asked until the person picks one of ours (a code saved by something else does not count).
        let dialog = saved
            .as_deref()
            .and_then(Lang::from_code)
            .is_none()
            .then_some(Dialog::Language(lang));
        let (done_tx, done_rx) = channel();
        let now = Instant::now();
        let mut app = BrasaApp {
            engine,
            opts,
            lang,
            sessions: Vec::new(),
            selected: None,
            filter: String::new(),
            preview: String::new(),
            last_save: None,
            status: Status {
                text: lang.texts().hint.to_string(),
                error: false,
            },
            focus_dialog: dialog.is_some(),
            dialog,
            focus_filter: false,
            search: String::new(),
            hit: 0,
            scroll_to_hit: false,
            focus_search: false,
            list_hidden: false,
            refreshed: now,
            previewed: now,
            done_tx,
            done_rx,
            smoke_written: false,
        };
        app.refresh();
        app
    }

    fn t(&self) -> &'static Texts {
        self.lang.texts()
    }

    fn shown(&self) -> Vec<&Session> {
        logic::filter(&self.sessions, &self.filter)
    }

    fn current(&self) -> Option<&Session> {
        let name = self.selected.as_deref()?;
        self.sessions.iter().find(|s| s.name == name)
    }

    fn refresh(&mut self) {
        self.sessions = self.engine.sessions();
        self.last_save = self.engine.last_save();
        self.selected = logic::keep_selection(&self.shown(), self.selected.as_deref());
        self.refreshed = Instant::now();
        self.load_preview();
    }

    fn load_preview(&mut self) {
        self.preview = match &self.selected {
            Some(name) => self.engine.preview(name),
            None => String::new(),
        };
        self.previewed = Instant::now();
    }

    fn select(&mut self, name: Option<String>) {
        if name.is_none() || name == self.selected {
            return;
        }
        self.selected = name;
        self.load_preview();
        if let Some(s) = self.current().filter(|s| s.path == "~") {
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
            let (engine, tx, ctx) = (self.engine.clone(), self.done_tx.clone(), ctx.clone());
            std::thread::spawn(move || {
                let _ = tx.send(engine.run(&args));
                ctx.request_repaint();
            });
        } else {
            let result = self.engine.run(&args);
            self.finish(result);
        }
    }

    fn finish(&mut self, result: Result<String, String>) {
        match result {
            Ok(out) => self.say(out, false),
            Err(e) if e.starts_with("could not run") => self.say(self.t().no_tm.to_string(), true),
            Err(e) => self.say(e, true),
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
        });
    }

    fn ask_rename(&mut self) {
        if let Some(s) = self.current() {
            let d = Dialog::Rename {
                old: s.name.clone(),
                to: s.name.clone(),
            };
            self.open_dialog(d);
        }
    }

    fn ask_kill(&mut self) {
        if let Some(s) = self.current() {
            let d = Dialog::Kill(s.name.clone());
            self.open_dialog(d);
        }
    }

    fn open_dialog(&mut self, d: Dialog) {
        self.dialog = Some(d);
        self.focus_dialog = true;
    }

    /// The selected session's action, if one is selected (and, for detach, in use).
    fn on_current(&mut self, make: fn(String) -> Action, ctx: &egui::Context) {
        if let Some(name) = self.selected.clone() {
            self.run(make(name), ctx);
        }
    }

    fn detach(&mut self, ctx: &egui::Context) {
        if self.current().is_some_and(|s| s.attached) {
            self.on_current(Action::Detach, ctx);
        }
    }

    // --- drawing ------------------------------------------------------------------------------

    pub fn ui(&mut self, ui: &mut egui::Ui) {
        let ctx = ui.ctx().clone();
        while let Ok(result) = self.done_rx.try_recv() {
            self.finish(result);
        }
        if self.opts.background {
            if self.refreshed.elapsed() >= REFRESH {
                self.refresh();
            } else if self.previewed.elapsed() >= PREVIEW {
                self.load_preview();
            }
            ctx.request_repaint_after(PREVIEW);
        }
        self.keys(&ctx);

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
            }
        }
        // Only the frame a dialog opens focuses its field; later frames leave the keyboard where it is.
        self.focus_dialog = false;
        self.smoke(&ctx);
    }

    fn keys(&mut self, ctx: &egui::Context) {
        if self.dialog.is_some() {
            return;
        }
        // Ctrl+B folds the list as in editors, even while typing in a field.
        if ctx.input_mut(|i| i.consume_key(egui::Modifiers::COMMAND, Key::B)) {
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
        } else if pressed(Key::F) {
            self.focus_search = true;
        }
    }

    fn top_bar(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        let t = self.t();
        ui.add_space(6.0);
        ui.horizontal(|ui| {
            // The ember dot of the logo, drawn: the built-in fonts have no "●".
            let (dot, _) = ui.allocate_exact_size(egui::vec2(14.0, 14.0), egui::Sense::hover());
            ui.painter().circle_filled(dot.center(), 6.0, color::EMBER);
            ui.label(RichText::new("brasa").strong().size(18.0));
            ui.add_space(12.0);
            let c = logic::counts(&self.sessions);
            ui.label(
                RichText::new(t.count(c.total, t.sessions_one, t.sessions_many))
                    .color(color::MUTED),
            );
            ui.label(RichText::new(fill(t.in_use_n, c.live)).color(color::LIVE));
            ui.label(RichText::new(t.count(c.free, t.free_one, t.free_many)).color(color::MUTED));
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
        if primary(ui, t.new).clicked() {
            self.ask_new();
        }
        ui.add_space(6.0);
        let focus = std::mem::take(&mut self.focus_filter);
        if field(ui, t.filter, &mut self.filter, focus, f32::INFINITY).changed() {
            let keep = logic::keep_selection(&self.shown(), self.selected.as_deref());
            if keep != self.selected {
                self.selected = keep;
                self.load_preview();
            }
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
        egui::ScrollArea::vertical()
            .auto_shrink(false)
            .show(ui, |ui| {
                for s in &shown {
                    let selected = self.selected.as_deref() == Some(s.name.as_str());
                    if session_row(ui, s, selected).clicked() {
                        clicked = Some(s.name.clone());
                    }
                }
            });
        self.select(clicked);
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
                let state = if s.attached { t.in_use } else { t.free };
                let windows = t.count(s.windows as usize, t.windows_one, t.windows_many);
                let info = format!(
                    "{} · {windows} · {} · {state}",
                    s.path,
                    fill(t.active, &s.window)
                );
                ui.label(RichText::new(info).color(color::MUTED).small());
            });
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui
                    .button(RichText::new(t.kill).color(color::DANGER))
                    .clicked()
                {
                    self.ask_kill();
                }
                if ui
                    .add_enabled(s.attached, egui::Button::new(t.detach))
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
        let hits = logic::find(&self.preview, &self.search);
        self.search_bar(ui, hits.len());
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

    /// The search field above the screen, with how many matches it has. Enter goes to the next
    /// match, Shift+Enter to the previous one.
    fn search_bar(&mut self, ui: &mut egui::Ui, count: usize) {
        let t = self.t();
        ui.horizontal(|ui| {
            let focus = std::mem::take(&mut self.focus_search);
            let r = field(ui, t.search, &mut self.search, focus, 260.0);
            if r.changed() {
                self.hit = 0;
                self.scroll_to_hit = true;
            }
            if r.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter)) && count > 0 {
                let back = ui.input(|i| i.modifiers.shift);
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
                Dialog::New { name, dir } => {
                    ui.heading(t.new_title);
                    ui.label(RichText::new(t.new_text).color(color::MUTED));
                    ui.add_space(8.0);
                    field(ui, t.name_field, name, focus, f32::INFINITY);
                    field(ui, t.folder, dir, false, f32::INFINITY);
                    if let Some(o) = buttons(ui, t, t.create, enter) {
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
                    if let Some(o) = buttons(ui, t, t.ok, enter) {
                        if *to == *old {
                            return Outcome::Close;
                        }
                        return confirm(o, || Action::Rename {
                            old: old.clone(),
                            to: to.clone(),
                        });
                    }
                }
                Dialog::Kill(name) => {
                    ui.heading(fill(t.kill_title, &name));
                    ui.label(RichText::new(t.kill_text).color(color::MUTED));
                    ui.add_space(8.0);
                    let mut out = Outcome::Keep;
                    ui.horizontal(|ui| {
                        let kill =
                            egui::Button::new(RichText::new(t.kill_ok).color(Color32::WHITE))
                                .fill(color::DANGER);
                        if ui.add(kill).clicked() {
                            out = Outcome::Run(Action::Kill(name.clone()));
                        }
                        if ui.button(t.cancel).clicked() {
                            out = Outcome::Close;
                        }
                    });
                    return out;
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
        if self.smoke_written {
            return;
        }
        let Some(path) = &self.opts.smoke_file else {
            return;
        };
        let names: String = self
            .shown()
            .iter()
            .map(|s| format!("{}\n", s.name))
            .collect();
        if let Err(e) = std::fs::write(path, names) {
            eprintln!("brasa: {}: {e}", path.display());
        }
        self.smoke_written = true;
        ctx.send_viewport_cmd(egui::ViewportCommand::Close);
    }
}

impl eframe::App for BrasaApp {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        BrasaApp::ui(self, ui);
    }
}

/// OK (true) runs the action; Cancel (false) closes the dialog.
fn confirm(ok: bool, make: impl FnOnce() -> Action) -> Outcome {
    if ok {
        Outcome::Run(make())
    } else {
        Outcome::Close
    }
}

fn primary(ui: &mut egui::Ui, text: &str) -> egui::Response {
    ui.add(egui::Button::new(RichText::new(text).color(Color32::WHITE).strong()).fill(color::EMBER))
}

/// A labelled text field (the label is its accessible name too), focused when FOCUS.
fn field(
    ui: &mut egui::Ui,
    label: &str,
    value: &mut String,
    focus: bool,
    width: f32,
) -> egui::Response {
    let l = ui.label(RichText::new(label).color(color::MUTED).small());
    let r = ui
        .add(egui::TextEdit::singleline(value).desired_width(width))
        .labelled_by(l.id);
    if focus {
        r.request_focus();
    }
    ui.add_space(6.0);
    r
}

/// OK and Cancel: Some(true) for OK (or Enter), Some(false) for Cancel, None while neither.
fn buttons(ui: &mut egui::Ui, t: &Texts, ok: &str, enter: bool) -> Option<bool> {
    let mut out = None;
    ui.horizontal(|ui| {
        if primary(ui, ok).clicked() || enter {
            out = Some(true);
        }
        if ui.button(t.cancel).clicked() {
            out = Some(false);
        }
    });
    out
}

/// The sessions icon of the bar on the left: a list (dots and lines), lit while the list is open,
/// with the ember mark on its left edge as VS Code marks the open view.
fn list_icon(ui: &mut egui::Ui, label: &str, open: bool) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(egui::vec2(44.0, 40.0), egui::Sense::click());
    resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, open, label));
    let p = ui.painter();
    let ink = if open || resp.hovered() {
        color::ASH
    } else {
        color::MUTED
    };
    if open {
        let mark = egui::Rect::from_min_size(rect.min, egui::vec2(2.0, rect.height()));
        p.rect_filled(mark, 0.0, color::EMBER);
    }
    let c = rect.center();
    for dy in [-6.0, 0.0, 6.0] {
        p.circle_filled(egui::pos2(c.x - 7.0, c.y + dy), 1.6, ink);
        p.line_segment(
            [
                egui::pos2(c.x - 3.0, c.y + dy),
                egui::pos2(c.x + 9.0, c.y + dy),
            ],
            egui::Stroke::new(1.6, ink),
        );
    }
    resp
}

/// One session in the list: the dot (in use / free), the name, the folder and the windows.
/// Its accessible name is the session name, so it is found by name (and read by screen readers).
fn session_row(ui: &mut egui::Ui, s: &Session, selected: bool) -> egui::Response {
    let (rect, resp) =
        ui.allocate_exact_size(egui::vec2(ui.available_width(), 46.0), egui::Sense::click());
    resp.widget_info(|| {
        egui::WidgetInfo::selected(egui::Role::ListBoxOption, true, selected, &s.name)
    });
    let p = ui.painter();
    if selected {
        p.rect_filled(rect, 6.0, color::SELECTED);
        p.rect_filled(
            egui::Rect::from_min_size(rect.min, egui::vec2(3.0, rect.height())),
            0.0,
            color::EMBER,
        );
    } else if resp.hovered() {
        p.rect_filled(rect, 6.0, color::RAISED);
    }
    let dot = if s.attached {
        color::LIVE
    } else {
        Color32::from_rgb(0x55, 0x58, 0x62)
    };
    p.circle_filled(egui::pos2(rect.left() + 16.0, rect.center().y), 4.5, dot);
    let x = rect.left() + 30.0;
    let name = egui::FontId::proportional(14.0);
    let small = egui::FontId::proportional(12.0);
    p.text(
        egui::pos2(x, rect.top() + 7.0),
        egui::Align2::LEFT_TOP,
        &s.name,
        name,
        color::ASH,
    );
    let path_color = if s.path == "~" {
        color::SPARK
    } else {
        color::MUTED
    };
    p.text(
        egui::pos2(x, rect.top() + 26.0),
        egui::Align2::LEFT_TOP,
        &s.path,
        small.clone(),
        path_color,
    );
    p.text(
        egui::pos2(rect.right() - 10.0, rect.center().y),
        egui::Align2::RIGHT_CENTER,
        s.windows.to_string(),
        small,
        color::MUTED,
    );
    resp
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::{Key, Modifiers};
    use egui_kittest::Harness;
    use egui_kittest::kittest::Queryable;
    use std::sync::Mutex;

    struct Fake {
        sessions: Vec<Session>,
        calls: Mutex<Vec<Vec<String>>>,
        reply: Mutex<Result<String, String>>,
    }

    impl Engine for Fake {
        fn sessions(&self) -> Vec<Session> {
            self.sessions.clone()
        }
        fn preview(&self, name: &str) -> String {
            format!("screen of {name}")
        }
        fn last_save(&self) -> Option<u64> {
            None
        }
        fn run(&self, args: &[String]) -> Result<String, String> {
            self.calls.lock().unwrap().push(args.to_vec());
            self.reply.lock().unwrap().clone()
        }
    }

    fn session(name: &str, attached: bool) -> Session {
        Session {
            name: name.into(),
            windows: 1,
            attached,
            window: "bash".into(),
            path: format!("~/{name}"),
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
        })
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
        let app = BrasaApp::new(
            engine,
            Options {
                lang_file: Some(lang_file),
                locale: "en_US.UTF-8".into(),
                home: "/home/u".into(),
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
    fn detach_is_off_for_a_free_session() {
        let f = fake(&["api", "book"]);
        let mut h = english("detach-off", f.clone());
        h.get_by_label("book").click();
        h.run();
        h.get_by_label("Detach").click();
        h.run();
        assert!(calls(&f).is_empty());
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
                "tm was not found. Install brasa with: make setup (in the repository folder)."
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

    #[test]
    fn smoke_file_gets_the_names_drawn() {
        let dir = lang_file("smoke", Some("en"));
        let out = dir.with_file_name("drawn");
        let _h = window(fake(&["api", "book"]), dir, Some(out.clone()));
        assert_eq!(std::fs::read_to_string(out).unwrap(), "api\nbook\n");
    }
}
