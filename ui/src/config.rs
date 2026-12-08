//! The user's choices that outlive the window, in ${XDG_CONFIG_HOME:-~/.config}/brasa/.
//! For now only the language: the first-run question and the menu at the top write it,
//! and the installer will write the same file.

use std::path::{Path, PathBuf};

/// A language code as the window uses it: two lowercase letters ("pt", "en"). Anything else is refused,
/// so the file can only ever hold a code. Which codes have a translation is up to the page.
pub fn valid_language(code: &str) -> bool {
    code.len() == 2 && code.bytes().all(|b| b.is_ascii_lowercase())
}

/// The saved language, if the file holds a valid code (surrounding blanks allowed).
pub fn parse_language(content: &str) -> Option<String> {
    let code = content.trim();
    valid_language(code).then(|| code.to_string())
}

/// ${XDG_CONFIG_HOME}/brasa/NAME, or ~/.config/brasa/NAME; none without either.
pub fn config_path(xdg_config: Option<&str>, home: Option<&str>, name: &str) -> Option<PathBuf> {
    let base = match xdg_config.filter(|x| x.starts_with('/')) {
        Some(x) => PathBuf::from(x),
        None => PathBuf::from(home.filter(|h| !h.is_empty())?).join(".config"),
    };
    Some(base.join("brasa").join(name))
}

/// The file with the saved language.
pub fn language_path(xdg_config: Option<&str>, home: Option<&str>) -> Option<PathBuf> {
    config_path(xdg_config, home, "language")
}

pub fn read_language(path: &Path) -> Option<String> {
    parse_language(&std::fs::read_to_string(path).ok()?)
}

/// Writes the code atomically, creating the folder.
pub fn write_language(path: &Path, code: &str) -> Result<(), String> {
    if !valid_language(code) {
        return Err(format!("not a language code: {code:?}"));
    }
    write_atomic(path, &format!("{code}\n"))
}

/// "on" or "off", as a switch file holds it; anything else is no answer.
pub fn parse_switch(content: &str) -> Option<bool> {
    match content.trim() {
        "on" => Some(true),
        "off" => Some(false),
        _ => None,
    }
}

/// The switch saved in PATH; none when there is no file or it holds something else (the default holds).
pub fn read_switch(path: &Path) -> Option<bool> {
    parse_switch(&std::fs::read_to_string(path).ok()?)
}

pub fn write_switch(path: &Path, on: bool) -> Result<(), String> {
    write_atomic(path, if on { "on\n" } else { "off\n" })
}

/// The name saved in PATH (a font family): one valid line; none when there is no file or it holds anything else.
pub fn read_name(path: &Path) -> Option<String> {
    let text = std::fs::read_to_string(path).ok()?;
    let name = text.trim_end_matches('\n');
    crate::fonts::valid_name(name).then(|| name.to_owned())
}

/// Saves NAME in PATH, or removes the file when there is none (back to the default).
pub fn write_name(path: &Path, name: Option<&str>) -> Result<(), String> {
    match name {
        Some(n) if crate::fonts::valid_name(n) => write_atomic(path, &format!("{n}\n")),
        Some(n) => Err(format!("not a font name: {n:?}")),
        None => match std::fs::remove_file(path) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => {
                Err(format!("{}: {e}", path.display()))
            }
            _ => Ok(()),
        },
    }
}

/// A temporary file, then a rename: a file is never seen half written. Creates the folder.
fn write_atomic(path: &Path, content: &str) -> Result<(), String> {
    let dir = path.parent().ok_or("no folder for the file")?;
    std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let tmp = dir.join(format!(".brasa.{}", std::process::id()));
    std::fs::write(&tmp, content)
        .and_then(|()| std::fs::rename(&tmp, path))
        .map_err(|e| {
            let _ = std::fs::remove_file(&tmp);
            format!("{}: {e}", path.display())
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_switch_is_on_or_off_and_nothing_else() {
        assert_eq!(parse_switch("on\n"), Some(true));
        assert_eq!(parse_switch(" off "), Some(false));
        for bad in ["", "yes", "1", "ON", "on off", "../"] {
            assert_eq!(parse_switch(bad), None, "{bad:?}");
        }
    }

    #[test]
    fn a_name_is_kept_and_removed_with_its_file() {
        let dir = std::env::temp_dir().join(format!("brasa-name-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let file = dir.join("font");
        assert_eq!(read_name(&file), None);
        write_name(&file, Some("Ubuntu Mono")).unwrap();
        assert_eq!(read_name(&file).as_deref(), Some("Ubuntu Mono"));
        assert!(write_name(&file, Some("a\nb")).is_err(), "one line only");
        assert_eq!(
            read_name(&file).as_deref(),
            Some("Ubuntu Mono"),
            "untouched"
        );
        write_name(&file, None).unwrap();
        assert_eq!(read_name(&file), None);
        write_name(&file, None).unwrap();
        std::fs::write(&file, "bad\x01name\n").unwrap();
        assert_eq!(read_name(&file), None, "a control character is no name");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_switch_is_kept_in_its_file() {
        let dir = std::env::temp_dir().join(format!("brasa-switch-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let file = dir.join("brasa/notifications");
        assert_eq!(read_switch(&file), None, "no file yet");
        write_switch(&file, false).unwrap();
        assert_eq!(read_switch(&file), Some(false));
        write_switch(&file, true).unwrap();
        assert_eq!(read_switch(&file), Some(true));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_config_file_is_under_brasa() {
        let p = config_path(Some("/x/conf"), Some("/h"), "attention");
        assert_eq!(p, Some(PathBuf::from("/x/conf/brasa/attention")));
        let p = config_path(None, Some("/h"), "notifications");
        assert_eq!(p, Some(PathBuf::from("/h/.config/brasa/notifications")));
        assert_eq!(config_path(None, None, "attention"), None);
    }

    #[test]
    fn only_two_lowercase_letters_are_a_language() {
        for ok in ["pt", "en", "es", "de"] {
            assert!(valid_language(ok), "{ok}");
        }
        for bad in ["", "p", "pt-BR", "PT", "ptx", "../", "p\n", "1a", "é"] {
            assert!(!valid_language(bad), "{bad:?}");
        }
    }

    #[test]
    fn parses_the_saved_code() {
        assert_eq!(parse_language("pt\n").as_deref(), Some("pt"));
        assert_eq!(parse_language("  es  ").as_deref(), Some("es"));
        assert_eq!(parse_language(""), None);
        assert_eq!(parse_language("pt\nrm -rf /"), None);
        assert_eq!(parse_language("../../etc"), None);
    }

    #[test]
    fn the_file_follows_xdg_then_home() {
        assert_eq!(
            language_path(Some("/x/cfg"), Some("/home/u")),
            Some(PathBuf::from("/x/cfg/brasa/language"))
        );
        assert_eq!(
            language_path(Some(""), Some("/home/u")),
            Some(PathBuf::from("/home/u/.config/brasa/language"))
        );
        assert_eq!(
            language_path(None, Some("/home/u")),
            Some(PathBuf::from("/home/u/.config/brasa/language"))
        );
        assert_eq!(language_path(None, Some("")), None);
        assert_eq!(language_path(None, None), None);
        // A relative XDG_CONFIG_HOME is invalid by the spec: ignored.
        assert_eq!(
            language_path(Some("rel"), Some("/home/u")),
            Some(PathBuf::from("/home/u/.config/brasa/language"))
        );
    }

    #[test]
    fn writes_then_reads_back_and_refuses_a_bad_code() {
        let dir = std::env::temp_dir().join(format!("brasa-config-test-{}", std::process::id()));
        let path = dir.join("brasa/language");
        assert_eq!(read_language(&path), None);
        write_language(&path, "es").unwrap();
        assert_eq!(read_language(&path).as_deref(), Some("es"));
        write_language(&path, "pt").unwrap();
        assert_eq!(read_language(&path).as_deref(), Some("pt"));
        assert!(write_language(&path, "../x").is_err());
        assert_eq!(read_language(&path).as_deref(), Some("pt"));
        // No temporary file left behind.
        let left: Vec<_> = std::fs::read_dir(path.parent().unwrap()).unwrap().collect();
        assert_eq!(left.len(), 1);
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
