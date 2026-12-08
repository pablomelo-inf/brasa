//! The color emoji font of the system, when there is one.
//!
//! The window carries only black-and-white emoji (egui's built-in font). A program that prints an emoji
//! gets the colored one if the machine has Noto Color Emoji, which egui draws (its `CBDT`, `COLR` and
//! `sbix` color glyphs). Nothing is required: without that file the black-and-white ones stay.

use eframe::egui::{self, FontData, FontDefinitions, FontFamily};
use std::path::Path;
use std::sync::Arc;

/// Where the Noto Color Emoji file lives on the common distributions, best known first.
const PATHS: &[&str] = &[
    "/usr/share/fonts/truetype/noto/NotoColorEmoji.ttf",
    "/usr/share/fonts/noto/NotoColorEmoji.ttf",
    "/usr/share/fonts/google-noto-color-emoji-fonts/Noto-COLRv1.ttf",
    "/usr/share/fonts/google-noto-color-emoji/NotoColorEmoji.ttf",
    "/usr/share/fonts/google-noto/NotoColorEmoji.ttf",
    "/usr/share/fonts/TTF/NotoColorEmoji.ttf",
    "/usr/share/fonts/noto-color-emoji/NotoColorEmoji.ttf",
    "/usr/share/fonts/opentype/noto/NotoColorEmoji.ttf",
];

/// The biggest emoji font taken: the real ones are about 10 to 25 MB.
const MAX_BYTES: u64 = 64 * 1024 * 1024;

/// The name the font gets in egui's definitions.
const NAME: &str = "NotoColorEmoji";

/// The first of PATHS that READ can read.
pub fn find(read: impl Fn(&str) -> Option<Vec<u8>>) -> Option<Vec<u8>> {
    PATHS.iter().find_map(|path| read(path))
}

/// The file at PATH, if it is a regular file of at most MAX bytes (a symlink to one is fine).
pub fn read_limited(path: &Path, max: u64) -> Option<Vec<u8>> {
    let meta = std::fs::metadata(path).ok()?;
    (meta.is_file() && meta.len() <= max)
        .then(|| std::fs::read(path).ok())
        .flatten()
}

/// Puts the font DATA in DEFS as the first alternative for emoji: after the text fonts (so letters
/// and accents stay as they are) and before the black-and-white ones, which remain for what it lacks.
pub fn with_color_emoji(defs: &mut FontDefinitions, data: Vec<u8>) {
    defs.font_data
        .insert(NAME.to_owned(), Arc::new(FontData::from_owned(data)));
    for family in [FontFamily::Monospace, FontFamily::Proportional] {
        let list = defs.families.entry(family).or_default();
        list.retain(|name| name != NAME);
        // After the last text font: the first of the built-in fallbacks (the icons) or the end.
        let at = list
            .iter()
            .position(|name| {
                name == "egui-icons" || name.contains("Emoji") || name.contains("emoji")
            })
            .unwrap_or(list.len());
        list.insert(at, NAME.to_owned());
    }
}

/// Gives CTX the system's color emoji font, if the machine has it.
pub fn install(ctx: &egui::Context) {
    let Some(data) = find(|path| read_limited(Path::new(path), MAX_BYTES)) else {
        return;
    };
    let mut defs = FontDefinitions::default();
    with_color_emoji(&mut defs, data);
    ctx.set_fonts(defs);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_first_readable_path_wins() {
        let mut asked = Vec::new();
        let got = {
            let asked = std::cell::RefCell::new(&mut asked);
            find(|path| {
                asked.borrow_mut().push(path.to_string());
                (path == PATHS[2]).then(|| b"font".to_vec())
            })
        };
        assert_eq!(got, Some(b"font".to_vec()));
        assert_eq!(asked, PATHS[..3], "it stops at the first one found");
        assert_eq!(find(|_| None), None, "no font, no change");
    }

    #[test]
    fn only_regular_files_up_to_the_limit_are_read() {
        let dir = std::env::temp_dir().join(format!("brasa-fonts-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("f.ttf");
        std::fs::write(&file, [7u8; 100]).unwrap();
        assert_eq!(read_limited(&file, 100).map(|d| d.len()), Some(100));
        assert_eq!(read_limited(&file, 99), None, "too big");
        assert_eq!(read_limited(&dir, 1000), None, "a folder is not a font");
        assert_eq!(read_limited(&dir.join("none.ttf"), 1000), None);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_color_font_comes_after_the_text_fonts_and_before_the_black_and_white_ones() {
        let mut defs = FontDefinitions::default();
        with_color_emoji(&mut defs, vec![0; 8]);
        assert!(defs.font_data.contains_key(NAME));
        for family in [FontFamily::Monospace, FontFamily::Proportional] {
            let list = &defs.families[&family];
            let at = |name: &str| list.iter().position(|n| n == name);
            let color = at(NAME).expect("it is in the family");
            // The text fonts keep the lead: letters and accents are not taken by the emoji font.
            let text = if family == FontFamily::Monospace {
                "Hack"
            } else {
                "Ubuntu-Light"
            };
            assert!(at(text).unwrap() < color, "{family:?}: {list:?}");
            assert!(
                at("egui-icons").is_none_or(|i| color < i),
                "{family:?}: {list:?}"
            );
            assert!(
                at("NotoEmoji-Regular").is_none_or(|i| color < i),
                "{family:?}: {list:?}"
            );
            assert_eq!(list.iter().filter(|n| *n == NAME).count(), 1);
        }
        // Twice does not duplicate.
        with_color_emoji(&mut defs, vec![0; 8]);
        assert_eq!(
            defs.families[&FontFamily::Monospace]
                .iter()
                .filter(|n| *n == NAME)
                .count(),
            1
        );
    }

    #[test]
    fn with_the_system_font_a_color_emoji_has_a_glyph() {
        // U+1F642 is not in egui's black-and-white font: only the color one has it. Where the machine has
        // no color emoji font (CI), there is nothing to check.
        let Some(data) = find(|path| read_limited(Path::new(path), MAX_BYTES)) else {
            eprintln!("no color emoji font here: skipped");
            return;
        };
        let missing = std::cell::Cell::new(true);
        let mut h = egui_kittest::Harness::new_ui(|ui| {
            let font = egui::FontId::monospace(13.0);
            missing.set(!ui.ctx().fonts_mut(|f| f.has_glyph(&font, '\u{1F642}')));
        });
        let mut defs = FontDefinitions::default();
        with_color_emoji(&mut defs, data);
        h.ctx.set_fonts(defs);
        h.step();
        h.step();
        assert!(!missing.get(), "the color font gives the glyph");
    }

    #[test]
    fn with_the_system_font_the_emoji_is_drawn_in_color() {
        // A glyph that has a glyph but draws nothing (no PNG decoder for the font's bitmaps) is a blank
        // gap on the screen: the layout must say the emoji is a color glyph.
        let Some(data) = find(|path| read_limited(Path::new(path), MAX_BYTES)) else {
            eprintln!("no color emoji font here: skipped");
            return;
        };
        let colored = std::cell::Cell::new(None);
        let ready = std::cell::Cell::new(false);
        let mut h = egui_kittest::Harness::new_ui(|ui| {
            // The fonts are set between frames: draw only once they are in.
            if !ready.get() {
                return;
            }
            let font = egui::FontId::monospace(13.0);
            let galley = ui.ctx().fonts_mut(|f| {
                f.layout_no_wrap("\u{1F642}".to_owned(), font, egui::Color32::WHITE)
            });
            colored.set(
                galley
                    .rows
                    .first()
                    .and_then(|r| r.glyphs.first())
                    .map(|g| g.is_color),
            );
        });
        let mut defs = FontDefinitions::default();
        with_color_emoji(&mut defs, data);
        h.ctx.set_fonts(defs);
        h.step();
        ready.set(true);
        for _ in 0..3 {
            h.step();
        }
        assert_eq!(
            colored.get(),
            Some(true),
            "the emoji is drawn as a color glyph"
        );
    }
}
