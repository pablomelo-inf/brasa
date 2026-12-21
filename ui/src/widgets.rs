//! The pieces the window is drawn from: the dot, the logo, a field, the buttons of a dialog, the folder picker,
//! the badge and the row of a session. Free functions over egui: the state they show is the window's (app.rs).

use crate::app::{Outcome, Wiz, color};
use crate::attention::Reason;
use crate::engine::Action;
use crate::folders;
use crate::i18n::{Lang, Texts};
use crate::tmux::Session;
use crate::wizard::{Assistant, Page};
use eframe::egui::{self, Color32, RichText};
use std::path::PathBuf;

/// An error from tm, in words for the person: "could not run tm" means it is not installed.
pub(crate) fn explain(t: &Texts, e: &str) -> String {
    if e.starts_with("could not run") {
        t.no_tm.to_string()
    } else {
        e.to_string()
    }
}

/// A round mark: the ember dot of the logo, the state of a step. Drawn: the built-in fonts have no "●".
pub(crate) fn dot(ui: &mut egui::Ui, color: Color32, radius: f32) {
    let side = radius * 2.0 + 2.0;
    let (rect, _) = ui.allocate_exact_size(egui::vec2(side, side), egui::Sense::hover());
    ui.painter().circle_filled(rect.center(), radius, color);
}

/// The mark of the icon (ui/icons/brasa.svg): a prompt and an ember on a dark tile. Drawn, so it
/// stays sharp at any size and needs no image decoder. NAME is what screen readers say.
pub(crate) fn logo(ui: &mut egui::Ui, size: f32, name: &str) {
    let (rect, resp) = ui.allocate_exact_size(egui::vec2(size, size), egui::Sense::hover());
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Label, true, name));
    let (p, k) = (ui.painter(), size / 64.0);
    let at = |x: f32, y: f32| rect.min + egui::vec2(x * k, y * k);
    p.rect_filled(rect, 14.0 * k, Color32::from_rgb(0x1a, 0x1b, 0x1f));
    // A thin edge, or the tile disappears into the dark window around it.
    p.rect_stroke(
        rect,
        14.0 * k,
        egui::Stroke::new(1.0, color::MUTED.gamma_multiply(0.5)),
        egui::StrokeKind::Inside,
    );
    let ink = Color32::from_rgb(0xf2, 0xf1, 0xec);
    let chevron = [at(16.0, 22.0), at(28.0, 32.0), at(16.0, 42.0)];
    p.add(egui::Shape::line(
        chevron.to_vec(),
        egui::Stroke::new(5.0 * k, ink),
    ));
    // Round ends and corner, as in the SVG.
    for point in chevron {
        p.circle_filled(point, 2.5 * k, ink);
    }
    p.circle_filled(at(41.0, 41.0), 10.0 * k, color::EMBER.gamma_multiply(0.22));
    p.rect_filled(
        egui::Rect::from_min_size(at(33.0, 38.0), egui::vec2(16.0 * k, 6.0 * k)),
        3.0 * k,
        color::EMBER,
    );
    p.circle_filled(at(46.0, 28.0), 2.0 * k, color::SPARK);
}

/// A menu item with its key shown at the right; off (greyed) when it does not apply.
pub(crate) fn item(ui: &mut egui::Ui, text: &str, key: &str, enabled: bool) -> egui::Response {
    let button = egui::Button::new(text).shortcut_text(key);
    ui.add_enabled(enabled, button)
}

/// What a session's menu can do (the Session menu and the right-click menu of a row share it).
#[derive(Clone, Copy)]
pub(crate) enum SessionChoice {
    Open,
    Rename,
    Detach,
    Kill,
}

/// The session actions as menu items, with their keys; the one chosen, if any. DETACH: only a session in use.
/// A LOOSE terminal can only be closed.
pub(crate) fn session_items(
    ui: &mut egui::Ui,
    t: &Texts,
    has_session: bool,
    in_use: bool,
    loose: bool,
) -> Option<SessionChoice> {
    let mut chosen = None;
    if item(ui, t.m_open, "Enter", has_session && !loose).clicked() {
        chosen = Some(SessionChoice::Open);
    }
    if item(ui, t.m_rename, "R", has_session && !loose).clicked() {
        chosen = Some(SessionChoice::Rename);
    }
    if item(ui, t.m_detach, "D", in_use).clicked() {
        chosen = Some(SessionChoice::Detach);
    }
    ui.separator();
    let kill = if loose { t.loose_close } else { t.m_kill };
    if item(ui, kill, "Del", has_session).clicked() {
        chosen = Some(SessionChoice::Kill);
    }
    chosen
}

pub(crate) fn muted(text: &str) -> RichText {
    RichText::new(text).color(color::MUTED)
}

/// One page of the setup assistant. LANG is the language being picked (first page).
pub(crate) fn assistant_page(ui: &mut egui::Ui, a: &mut Assistant, lang: &mut Lang) -> Wiz {
    let t = lang.texts();
    let mut act = Wiz::Stay;
    ui.horizontal(|ui| {
        logo(ui, 40.0, t.logo);
        ui.label(RichText::new("Brasa").strong().size(24.0));
    });
    ui.add_space(20.0);
    match a.page {
        Page::Welcome => {
            ui.heading(RichText::new(t.wiz_welcome).strong());
            ui.add_space(4.0);
            ui.label(muted(t.wiz_welcome_text));
            ui.add_space(16.0);
            ui.label(RichText::new(t.language).strong());
            for l in Lang::ALL {
                ui.radio_value(lang, l, l.texts().name);
            }
            ui.add_space(20.0);
            ui.horizontal(|ui| {
                if primary(ui, t.next).clicked() {
                    act = Wiz::Next;
                }
                if ui.button(t.not_now).clicked() {
                    act = Wiz::Close;
                }
            });
        }
        Page::Choose => {
            ui.heading(RichText::new(t.wiz_choose).strong());
            ui.add_space(12.0);
            let c = &mut a.choices;
            option(
                ui,
                &mut c.settings,
                t.wiz_settings,
                t.wiz_settings_text,
                true,
            );
            option(ui, &mut c.command, t.wiz_command, t.wiz_command_text, true);
            // Off (and shown off) without the settings: it needs their plugins.
            let mut boot = c.boot && c.settings;
            option(ui, &mut boot, t.wiz_boot, t.wiz_boot_text, c.settings);
            if c.settings {
                c.boot = boot;
            }
            ui.add_space(12.0);
            ui.horizontal(|ui| {
                if primary(ui, t.apply).clicked() {
                    act = Wiz::Apply;
                }
                if ui.button(t.back).clicked() {
                    act = Wiz::Back;
                }
            });
        }
        Page::Run => {
            let p = &a.progress;
            let title = if p.done() { t.wiz_done } else { t.wiz_running };
            ui.heading(RichText::new(title).strong());
            ui.add_space(12.0);
            let running = p.next().map(|(i, _)| i).filter(|_| a.running);
            for (i, step) in p.steps().iter().enumerate() {
                let state = match p.result(i) {
                    Some(Ok(())) => color::LIVE,
                    Some(Err(_)) => color::DANGER,
                    None if running == Some(i) => color::SPARK,
                    None => color::IDLE,
                };
                ui.horizontal(|ui| {
                    dot(ui, state, 5.0);
                    ui.label(step.label(t));
                });
            }
            ui.add_space(12.0);
            if let Some((_, e)) = p.failure() {
                ui.label(RichText::new(explain(t, e)).color(color::DANGER));
                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    if primary(ui, t.retry).clicked() {
                        act = Wiz::Retry;
                    }
                    if ui.button(t.not_now).clicked() {
                        act = Wiz::Close;
                    }
                });
            } else if p.done() {
                ui.label(muted(t.wiz_done_text));
                ui.add_space(12.0);
                if primary(ui, t.open_brasa).clicked() {
                    act = Wiz::Close;
                }
            }
        }
    }
    act
}

/// A checkbox with a line under it saying what it does.
pub(crate) fn option(ui: &mut egui::Ui, value: &mut bool, label: &str, text: &str, enabled: bool) {
    ui.add_enabled(
        enabled,
        egui::Checkbox::new(value, RichText::new(label).strong()),
    );
    ui.indent(label, |ui| ui.label(muted(text).small()));
    ui.add_space(8.0);
}

/// OK (true) runs the action; Cancel (false) closes the dialog.
pub(crate) fn confirm(ok: bool, make: impl FnOnce() -> Action) -> Outcome {
    if ok {
        Outcome::Run(make())
    } else {
        Outcome::Close
    }
}

/// The buttons of a question that ends something: OK in the danger color, and Cancel.
pub(crate) fn danger(
    ui: &mut egui::Ui,
    t: &Texts,
    ok: &str,
    make: impl FnOnce() -> Outcome,
) -> Outcome {
    let mut chosen = None;
    ui.horizontal(|ui| {
        let button = egui::Button::new(RichText::new(ok).color(Color32::WHITE)).fill(color::DANGER);
        if ui.add(button).clicked() {
            chosen = Some(true);
        }
        if ui.button(t.cancel).clicked() {
            chosen = Some(false);
        }
    });
    match chosen {
        Some(true) => make(),
        Some(false) => Outcome::Close,
        None => Outcome::Keep,
    }
}

pub(crate) fn primary(ui: &mut egui::Ui, text: &str) -> egui::Response {
    ui.add(egui::Button::new(RichText::new(text).color(Color32::WHITE).strong()).fill(color::EMBER))
}

/// A labelled text field (the label is its accessible name too), focused when FOCUS.
pub(crate) fn field(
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

/// What the person did in the folder picker this frame.
pub(crate) enum Picked {
    Stay,
    /// Open this folder in the picker.
    Go(PathBuf),
    /// Use this folder for the session.
    Use(PathBuf),
}

/// The folder picker: where it is, a way up and home, the folders inside (a click goes in), and a button to
/// take the one it shows. Inline in the dialog, with nothing but egui, so it is the same on every desktop.
pub(crate) fn folder_browser(
    ui: &mut egui::Ui,
    t: &Texts,
    listing: &folders::Listing,
    home: &str,
) -> Picked {
    let at = listing.at.as_path();
    let mut out = Picked::Stay;
    egui::Frame::new()
        .fill(color::SCREEN)
        .corner_radius(6.0)
        .inner_margin(8.0)
        .show(ui, |ui| {
            ui.label(
                RichText::new(folders::shorten(at, home))
                    .monospace()
                    .color(color::MUTED)
                    .small(),
            );
            ui.horizontal(|ui| {
                if ui
                    .add_enabled(at.parent().is_some(), egui::Button::new(t.folder_up))
                    .clicked()
                    && let Some(up) = at.parent()
                {
                    out = Picked::Go(up.to_path_buf());
                }
                if ui.button(t.folder_home).clicked() {
                    out = Picked::Go(home.into());
                }
            });
            if listing.names.is_empty() {
                ui.label(RichText::new(t.no_folders).color(color::MUTED));
            }
            // Only the rows in view are drawn: a folder can hold thousands.
            let row = ui.spacing().interact_size.y;
            egui::ScrollArea::vertical().max_height(160.0).show_rows(
                ui,
                row,
                listing.names.len(),
                |ui, rows| {
                    for n in &listing.names[rows] {
                        if ui.selectable_label(false, n).clicked() {
                            out = Picked::Go(at.join(n));
                        }
                    }
                },
            );
        });
    ui.add_space(4.0);
    if primary(ui, t.use_folder).clicked() {
        out = Picked::Use(at.to_path_buf());
    }
    out
}

/// OK and Cancel: Some(true) for OK (or Enter), Some(false) for Cancel, None while neither. OK and Enter
/// do nothing while not READY.
pub(crate) fn buttons(
    ui: &mut egui::Ui,
    t: &Texts,
    ok: &str,
    enter: bool,
    ready: bool,
) -> Option<bool> {
    let mut out = None;
    ui.horizontal(|ui| {
        let clicked = ui.add_enabled_ui(ready, |ui| primary(ui, ok).clicked());
        if clicked.inner || (ready && enter) {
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
pub(crate) fn list_icon(ui: &mut egui::Ui, label: &str, open: bool) -> egui::Response {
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

/// The badge's word for why a session waits.
pub(crate) fn reason_text(t: &Texts, r: Reason) -> &'static str {
    match r {
        Reason::Asking => t.why_asking,
        Reason::Bell => t.why_bell,
        Reason::Done => t.why_done,
        Reason::Quiet => t.why_quiet,
    }
}

/// Side of the round badge of a session that waits, in points.
pub(crate) const BADGE: f32 = 14.0;

/// The badge of a session that waits: an ember disc with one dark mark for why (a question mark, a bell,
/// a tick, three dots). The word is its accessible name and shows when the pointer rests on it: the mark
/// alone, or the colour, would not tell everyone.
pub(crate) fn attention_badge(
    ui: &egui::Ui,
    id: egui::Id,
    c: egui::Pos2,
    reason: Reason,
    why: &str,
) {
    let rect = egui::Rect::from_center_size(c, egui::vec2(BADGE, BADGE));
    let resp = ui.interact(rect, id, egui::Sense::hover());
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Image, true, why));
    let p = ui.painter();
    p.circle_filled(c, BADGE / 2.0, color::EMBER);
    let ink = egui::Stroke::new(1.4, color::COAL);
    let at = |dx: f32, dy: f32| egui::pos2(c.x + dx, c.y + dy);
    match reason {
        Reason::Asking => {
            p.text(
                c,
                egui::Align2::CENTER_CENTER,
                "?",
                egui::FontId::proportional(11.0),
                color::COAL,
            );
        }
        Reason::Bell => {
            p.add(egui::Shape::convex_polygon(
                vec![
                    at(-1.2, -3.4),
                    at(1.2, -3.4),
                    at(2.8, 1.4),
                    at(3.6, 2.2),
                    at(-3.6, 2.2),
                    at(-2.8, 1.4),
                ],
                color::COAL,
                egui::Stroke::NONE,
            ));
            p.circle_filled(at(0.0, 3.8), 0.9, color::COAL);
        }
        Reason::Done => {
            p.line_segment([at(-2.8, 0.2), at(-0.9, 2.2)], ink);
            p.line_segment([at(-0.9, 2.2), at(2.9, -2.2)], ink);
        }
        Reason::Quiet => {
            for dx in [-3.0, 0.0, 3.0] {
                p.circle_filled(at(dx, 0.0), 1.0, color::COAL);
            }
        }
    }
    resp.on_hover_text(why);
}

/// One session in the list: the dot (in use / free), the name, the folder and, when it waits for the user,
/// the badge saying why. Its accessible name is the session name, so it is found by name (and read by
/// screen readers).
pub(crate) fn session_row(
    ui: &mut egui::Ui,
    s: &Session,
    selected: bool,
    waiting: Option<(Reason, &str)>,
) -> egui::Response {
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
    if let Some((reason, why)) = waiting {
        // A session that waits for the user: the ember edge, and the badge saying why.
        p.rect_filled(
            egui::Rect::from_min_size(rect.min, egui::vec2(3.0, rect.height())),
            0.0,
            color::EMBER,
        );
        let c = egui::pos2(rect.right() - 12.0 - BADGE / 2.0, rect.center().y);
        attention_badge(ui, resp.id.with("badge"), c, reason, why);
    }
    let p = ui.painter();
    let state = if s.attached() {
        color::LIVE
    } else {
        color::IDLE
    };
    p.circle_filled(egui::pos2(rect.left() + 16.0, rect.center().y), 4.5, state);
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
    resp
}
