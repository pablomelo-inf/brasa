//! brasa: a window to manage tmux sessions. It draws itself (egui): no WebKit, GTK or other toolkit
//! from the system. Every action runs through `tm` (bin/tm), so the window and the commands never disagree.

mod app;
mod attention;
mod config;
mod engine;
mod folders;
mod fonts;
mod i18n;
mod logic;
mod picker;
mod terminal;
mod tmux;
mod widgets;
mod wizard;

use eframe::egui;
use std::env;
use std::sync::Arc;

/// The locale for messages, as the C library picks it: LC_ALL, then LC_MESSAGES, then LANG.
fn messages_locale(get: impl Fn(&str) -> Option<String>) -> String {
    ["LC_ALL", "LC_MESSAGES", "LANG"]
        .into_iter()
        .filter_map(|k| get(k).filter(|v| !v.is_empty()))
        .next()
        .unwrap_or_default()
}

/// The monospace fonts the system lists (fontconfig); none when `fc-list` is not there.
fn system_fonts() -> Vec<fonts::Font> {
    std::process::Command::new("fc-list")
        .args(fonts::LIST_ARGS)
        .output()
        .ok()
        .filter(|o| o.status.success())
        .map(|o| fonts::scan(&String::from_utf8_lossy(&o.stdout)))
        .unwrap_or_default()
}

fn main() -> eframe::Result {
    if env::args().nth(1).as_deref() == Some("--version") {
        println!("brasa {}", env!("CARGO_PKG_VERSION"));
        return Ok(());
    }
    let var = |k: &str| env::var(k).ok();
    let opts = app::Options {
        lang_file: config::language_path(var("XDG_CONFIG_HOME").as_deref(), var("HOME").as_deref()),
        notify_file: config::config_path(
            var("XDG_CONFIG_HOME").as_deref(),
            var("HOME").as_deref(),
            "notifications",
        ),
        attention_file: config::config_path(
            var("XDG_CONFIG_HOME").as_deref(),
            var("HOME").as_deref(),
            "attention",
        ),
        font_file: config::config_path(
            var("XDG_CONFIG_HOME").as_deref(),
            var("HOME").as_deref(),
            "font",
        ),
        fonts: system_fonts(),
        locale: messages_locale(var),
        home: var("HOME").unwrap_or_default(),
        background: true,
        smoke_file: env::var_os("BRASA_SMOKE_FILE").map(Into::into),
    };
    let opts_fonts = opts.fonts.clone();
    let saved_font = opts.font_file.as_deref().and_then(config::read_name);
    let mut viewport = egui::ViewportBuilder::default()
        .with_title("Brasa")
        // Matches brasa.desktop (StartupWMClass), so the desktop shows the brasa icon for this window.
        .with_app_id("brasa")
        .with_inner_size([1100.0, 700.0])
        .with_min_inner_size([760.0, 480.0])
        .with_active(true);
    if let Ok(icon) = eframe::icon_data::from_png_bytes(include_bytes!("../icons/256x256.png")) {
        viewport = viewport.with_icon(icon);
    }
    let native = eframe::NativeOptions {
        viewport,
        ..Default::default()
    };
    eframe::run_native(
        "brasa",
        native,
        Box::new(|cc| {
            fonts::install(&cc.egui_ctx, &opts_fonts, saved_font.as_deref());
            app::theme(&cc.egui_ctx);
            Ok(Box::new(app::BrasaApp::new(Arc::new(engine::Tm), opts)))
        }),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn messages_locale_follows_lc_all_then_lc_messages_then_lang() {
        let env = |pairs: &'static [(&'static str, &'static str)]| {
            move |k: &str| {
                pairs
                    .iter()
                    .find(|(n, _)| *n == k)
                    .map(|(_, v)| v.to_string())
            }
        };
        assert_eq!(
            messages_locale(env(&[("LANG", "pt_BR.UTF-8")])),
            "pt_BR.UTF-8"
        );
        assert_eq!(
            messages_locale(env(&[("LANG", "pt_BR.UTF-8"), ("LC_MESSAGES", "es_ES")])),
            "es_ES"
        );
        assert_eq!(
            messages_locale(env(&[("LC_ALL", "en_US"), ("LC_MESSAGES", "es_ES")])),
            "en_US"
        );
        // An empty variable does not count, as in the C library.
        assert_eq!(
            messages_locale(env(&[("LC_ALL", ""), ("LANG", "es_AR")])),
            "es_AR"
        );
        assert_eq!(messages_locale(env(&[])), "");
    }
}
