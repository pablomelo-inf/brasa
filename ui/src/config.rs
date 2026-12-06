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

/// ${XDG_CONFIG_HOME}/brasa/language, or ~/.config/brasa/language; none without either.
pub fn language_path(xdg_config: Option<&str>, home: Option<&str>) -> Option<PathBuf> {
    let base = match xdg_config.filter(|x| x.starts_with('/')) {
        Some(x) => PathBuf::from(x),
        None => PathBuf::from(home.filter(|h| !h.is_empty())?).join(".config"),
    };
    Some(base.join("brasa/language"))
}

pub fn read_language(path: &Path) -> Option<String> {
    parse_language(&std::fs::read_to_string(path).ok()?)
}

/// Writes the code atomically (a temporary file, then a rename), creating the folder.
pub fn write_language(path: &Path, code: &str) -> Result<(), String> {
    if !valid_language(code) {
        return Err(format!("not a language code: {code:?}"));
    }
    let dir = path.parent().ok_or("no folder for the language file")?;
    std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let tmp = dir.join(format!(".language.{}", std::process::id()));
    std::fs::write(&tmp, format!("{code}\n"))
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
