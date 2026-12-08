//! The fonts of the terminal: the one the user picks, symbols for the prompts that need them, and the color
//! emoji font of the system, when there is one.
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

/// A monospace font of the system: its family name and the file that holds it.
#[derive(Clone, Debug, PartialEq)]
pub struct Font {
    pub family: String,
    pub file: String,
}

/// What `fc-list` prints for [`LIST_ARGS`]: one font per line, "family<TAB>style<TAB>file".
pub const LIST_ARGS: [&str; 3] = [
    ":spacing=mono",
    "-f",
    "%{family[0]}\t%{style[0]}\t%{file}\n",
];

/// The monospace families in OUTPUT (fc-list), one each, by name. Only plain TrueType and OpenType files
/// (a collection needs an index egui does not take), the regular style when there is one, and never the
/// emoji font, which is not for text.
pub fn scan(output: &str) -> Vec<Font> {
    let mut best: std::collections::BTreeMap<String, (bool, String)> = Default::default();
    for line in output.lines() {
        let mut parts = line.splitn(3, '\t');
        let (Some(family), Some(style), Some(file)) = (parts.next(), parts.next(), parts.next())
        else {
            continue;
        };
        let lower = file.to_ascii_lowercase();
        if family.is_empty()
            || !valid_name(family)
            || family.contains("Emoji")
            || !(lower.ends_with(".ttf") || lower.ends_with(".otf"))
        {
            continue;
        }
        let regular = matches!(
            style.split(',').next(),
            None | Some("" | "Regular" | "Book" | "Medium")
        );
        match best.get(family) {
            Some((true, _)) => {}
            Some((false, _)) | None => {
                best.insert(family.to_owned(), (regular, file.to_owned()));
            }
        }
    }
    best.into_iter()
        .map(|(family, (_, file))| Font { family, file })
        .collect()
}

/// A family name that is safe to keep in a file and show: short, one line, no control characters.
pub fn valid_name(name: &str) -> bool {
    !name.is_empty() && name.len() <= 100 && !name.chars().any(char::is_control)
}

/// The font named NAME among FONTS.
pub fn pick<'a>(fonts: &'a [Font], name: &str) -> Option<&'a Font> {
    fonts.iter().find(|f| f.family == name)
}

/// The first font of FONTS that carries the prompt symbols: a Nerd Font or a "Symbols" family.
pub fn symbols(fonts: &[Font]) -> Option<&Font> {
    fonts
        .iter()
        .find(|f| f.family.contains("Nerd Font") || f.family.contains("Symbols"))
}

/// Puts the font DATA in DEFS first for the terminal's monospace text, ahead of the built-in ones, which
/// stay behind for what it lacks.
pub fn with_text_font(defs: &mut FontDefinitions, data: Vec<u8>) {
    const TEXT: &str = "BrasaText";
    defs.font_data
        .insert(TEXT.to_owned(), Arc::new(FontData::from_owned(data)));
    let list = defs.families.entry(FontFamily::Monospace).or_default();
    list.retain(|n| n != TEXT);
    list.insert(0, TEXT.to_owned());
}

/// Puts the symbols font DATA in DEFS right after the text fonts.
pub fn with_symbols(defs: &mut FontDefinitions, data: Vec<u8>) {
    const SYMBOLS: &str = "BrasaSymbols";
    defs.font_data
        .insert(SYMBOLS.to_owned(), Arc::new(FontData::from_owned(data)));
    let list = defs.families.entry(FontFamily::Monospace).or_default();
    list.retain(|n| n != SYMBOLS);
    let at = list
        .iter()
        .position(|n| n == "egui-icons" || n.contains("moji"))
        .unwrap_or(list.len());
    list.insert(at, SYMBOLS.to_owned());
}

/// The definitions for the window: the CHOSEN font (a family of FONTS) in the terminal, symbols when the
/// machine has them, then the color emoji.
pub fn definitions(fonts: &[Font], chosen: Option<&str>) -> FontDefinitions {
    let read = |f: &Font| read_limited(Path::new(&f.file), MAX_BYTES);
    let mut defs = FontDefinitions::default();
    if let Some(data) = chosen.and_then(|n| pick(fonts, n)).and_then(read) {
        with_text_font(&mut defs, data);
    }
    if let Some(data) = symbols(fonts).and_then(read) {
        with_symbols(&mut defs, data);
    }
    if let Some(data) = find(|path| read_limited(Path::new(path), MAX_BYTES)) {
        with_color_emoji(&mut defs, data);
    }
    defs
}

/// Gives CTX the fonts for CHOSEN (see [`definitions`]).
pub fn install(ctx: &egui::Context, fonts: &[Font], chosen: Option<&str>) {
    ctx.set_fonts(definitions(fonts, chosen));
}

#[cfg(test)]
mod tests {
    use super::*;

    const LISTING: &str = "DejaVu Sans Mono\tBold\t/f/DejaVuSansMono-Bold.ttf\n\
DejaVu Sans Mono\tBook\t/f/DejaVuSansMono.ttf\n\
Noto Color Emoji\tRegular\t/f/NotoColorEmoji.ttf\n\
Courier 10 Pitch\tRegular\t/f/c.pcf.gz\n\
Some Collection\tRegular\t/f/c.ttc\n\
Hack Nerd Font\tRegular\t/f/HackNerd.otf\n\
bad line without tabs\n\
Ubuntu Mono\tItalic\t/f/UbuntuMono-I.ttf\n";

    #[test]
    fn the_scan_lists_one_regular_text_font_per_family() {
        let found = scan(LISTING);
        let names: Vec<_> = found.iter().map(|f| f.family.as_str()).collect();
        assert_eq!(names, ["DejaVu Sans Mono", "Hack Nerd Font", "Ubuntu Mono"]);
        assert_eq!(found[0].file, "/f/DejaVuSansMono.ttf", "Book beats Bold");
        assert_eq!(
            found[2].file, "/f/UbuntuMono-I.ttf",
            "no regular: the only one"
        );
        assert!(scan("").is_empty());
    }

    #[test]
    fn a_name_must_be_short_and_one_line() {
        assert!(valid_name("Ubuntu Mono"));
        assert!(!valid_name(""));
        assert!(!valid_name("a\nb"));
        assert!(!valid_name(&"x".repeat(101)));
    }

    #[test]
    fn symbols_come_from_a_nerd_font_when_there_is_one() {
        let found = scan(LISTING);
        assert_eq!(
            symbols(&found).map(|f| f.family.as_str()),
            Some("Hack Nerd Font")
        );
        assert_eq!(symbols(&found[..1]), None);
        assert_eq!(
            pick(&found, "Ubuntu Mono").map(|f| f.file.as_str()),
            Some("/f/UbuntuMono-I.ttf")
        );
        assert_eq!(pick(&found, "Nope"), None);
    }

    #[test]
    fn the_chosen_font_leads_the_terminal_and_symbols_follow() {
        let mut defs = FontDefinitions::default();
        with_symbols(&mut defs, vec![0; 4]);
        with_text_font(&mut defs, vec![0; 4]);
        let list = &defs.families[&FontFamily::Monospace];
        assert_eq!(list[0], "BrasaText");
        let at = |n: &str| list.iter().position(|x| x == n).unwrap();
        assert!(at("Hack") < at("BrasaSymbols"), "{list:?}");
        assert!(at("BrasaSymbols") < at("egui-icons"), "{list:?}");
        with_text_font(&mut defs, vec![1; 4]);
        assert_eq!(
            defs.families[&FontFamily::Monospace]
                .iter()
                .filter(|n| *n == "BrasaText")
                .count(),
            1
        );
    }

    #[test]
    fn an_unknown_or_unreadable_choice_changes_nothing() {
        let fonts = vec![Font {
            family: "Gone".into(),
            file: "/nonexistent/x.ttf".into(),
        }];
        let plain = definitions(&[], None);
        for chosen in [None, Some("Gone"), Some("Other")] {
            let d = definitions(&fonts, chosen);
            assert!(!d.font_data.contains_key("BrasaText"), "{chosen:?}");
        }
        assert!(!plain.font_data.contains_key("BrasaText"));
    }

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
