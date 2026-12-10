//! The folders of the folder picker in the new-session dialog, with no drawing in it: where it starts,
//! what a folder holds, how a path is written back into the field.

use std::path::{Path, PathBuf};

/// "~" and "~/x" are the user's home, as in a shell; anything else stays as typed.
pub fn expand(dir: &str, home: &str) -> String {
    let dir = dir.trim();
    if dir == "~" {
        home.to_string()
    } else if let Some(rest) = dir.strip_prefix("~/") {
        format!("{home}/{rest}")
    } else {
        dir.to_string()
    }
}

/// Where the picker opens: the folder typed in the field (a "~" is the home), or the nearest one above it that
/// exists, or the home, or "/".
pub fn start(typed: &str, home: &str) -> PathBuf {
    let mut at = PathBuf::from(expand(typed, home));
    if typed.trim().is_empty() {
        at = PathBuf::from(home);
    }
    // A typed path that is not a folder (yet): the nearest one above it.
    while !at.is_dir() {
        if !at.pop() || at.as_os_str().is_empty() {
            break;
        }
    }
    if at.is_dir() {
        at
    } else if Path::new(home).is_dir() {
        PathBuf::from(home)
    } else {
        PathBuf::from("/")
    }
}

/// The names of the folders inside DIR, the ones that do not start with a dot, in alphabetical order
/// (upper and lower case together). A link to a folder counts; a file does not; a folder that cannot be read is empty.
pub fn subfolders(dir: &Path) -> Vec<String> {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut names: Vec<String> = entries
        .filter_map(Result::ok)
        // metadata() follows a link, so a link to a folder is a folder.
        .filter(|e| e.path().metadata().is_ok_and(|m| m.is_dir()))
        .filter_map(|e| e.file_name().into_string().ok())
        .filter(|n| !n.starts_with('.'))
        .collect();
    names.sort_by_key(|n| n.to_lowercase());
    names
}

/// A folder as the picker shows it: read once when the picker opens or moves, not on every frame (a big folder,
/// or one on a slow disk, would stall each one).
pub struct Listing {
    pub at: PathBuf,
    pub names: Vec<String>,
}

impl Listing {
    pub fn read(at: PathBuf) -> Self {
        let names = subfolders(&at);
        Self { at, names }
    }
}

/// PATH as it is written in the field: under the home it starts with "~", elsewhere it stays whole.
pub fn shorten(path: &Path, home: &str) -> String {
    match path.strip_prefix(home) {
        Ok(rest) if rest.as_os_str().is_empty() => "~".to_string(),
        Ok(rest) => format!("~/{}", rest.display()),
        Err(_) => path.display().to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A throwaway tree: alpha/, Beta/inner/, gamma/ (a link to alpha), note.txt, .hidden/.
    fn tree(name: &str) -> PathBuf {
        let root =
            std::env::temp_dir().join(format!("brasa-folders-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(root.join("alpha")).unwrap();
        std::fs::create_dir_all(root.join("Beta/inner")).unwrap();
        std::fs::create_dir_all(root.join(".hidden")).unwrap();
        std::fs::write(root.join("note.txt"), "x").unwrap();
        std::os::unix::fs::symlink(root.join("alpha"), root.join("gamma")).unwrap();
        root
    }

    #[test]
    fn it_lists_the_visible_folders_in_alphabetical_order() {
        let root = tree("list");
        assert_eq!(subfolders(&root), ["alpha", "Beta", "gamma"]);
        assert_eq!(subfolders(&root.join("Beta")), ["inner"]);
        assert!(subfolders(&root.join("alpha")).is_empty());
    }

    #[test]
    fn a_folder_that_is_not_there_is_empty() {
        assert!(subfolders(Path::new("/nonexistent/brasa")).is_empty());
    }

    #[test]
    fn it_starts_where_the_field_points_or_the_nearest_folder_above() {
        let root = tree("start");
        let home = root.to_str().unwrap();
        assert_eq!(start("~", home), root);
        assert_eq!(start("~/Beta", home), root.join("Beta"));
        assert_eq!(
            start(root.join("alpha").to_str().unwrap(), "/x"),
            root.join("alpha")
        );
        assert_eq!(start("~/Beta/nope/deeper", home), root.join("Beta"));
        assert_eq!(start("", home), root);
        assert_eq!(start("/nonexistent/x", "/nonexistent"), PathBuf::from("/"));
    }

    #[test]
    fn a_path_under_the_home_is_written_with_a_tilde() {
        assert_eq!(shorten(Path::new("/home/u"), "/home/u"), "~");
        assert_eq!(
            shorten(Path::new("/home/u/code/api"), "/home/u"),
            "~/code/api"
        );
        assert_eq!(shorten(Path::new("/srv/data"), "/home/u"), "/srv/data");
        assert_eq!(
            shorten(Path::new("/home/user2/x"), "/home/u"),
            "/home/user2/x"
        );
    }
}
