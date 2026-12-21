//! The system's folder dialog, the one other programs use: asked of xdg-desktop-portal over D-Bus, so
//! no toolkit comes into the program.

use raw_window_handle::RawWindowHandle;
use std::collections::HashMap;
use std::ffi::OsString;
use std::os::unix::ffi::{OsStrExt, OsStringExt};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};
use zbus::blocking::{Connection, Proxy};
use zbus::zvariant::{OwnedObjectPath, OwnedValue, Value};

/// What came of asking the desktop for a folder.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Folder {
    Chosen(PathBuf),
    Cancelled,
    /// This desktop has no dialog to offer: the window shows its own list of folders.
    Unavailable,
}

const PORTAL: &str = "org.freedesktop.portal.Desktop";

/// Opens the dialog in START and waits for the person: never on the thread that draws.
pub fn pick(start: &Path, title: &str, parent: &str) -> Folder {
    ask(start, title, parent).unwrap_or_else(|e| {
        eprintln!("brasa: the system's folder dialog: {e}");
        Folder::Unavailable
    })
}

/// How the portal names a window; "" (no parent) where it cannot: on Wayland it takes an exported
/// handle, which the toolkit does not give.
pub fn parent_id(window: RawWindowHandle) -> String {
    match window {
        RawWindowHandle::Xlib(w) => format!("x11:{:x}", w.window),
        RawWindowHandle::Xcb(w) => format!("x11:{:x}", w.window.get()),
        _ => String::new(),
    }
}

fn ask(start: &Path, title: &str, parent: &str) -> zbus::Result<Folder> {
    static ASKED: AtomicU32 = AtomicU32::new(0);
    let bus = Connection::session()?;
    let chooser = Proxy::new(
        &bus,
        PORTAL,
        "/org/freedesktop/portal/desktop",
        "org.freedesktop.portal.FileChooser",
    )?;
    // Folders can be chosen since version 3.
    if chooser.get_property::<u32>("version")? < 3 {
        return Ok(Folder::Unavailable);
    }
    // The answer comes as a signal on a path built from these two: listened to before asking.
    let me = bus
        .unique_name()
        .map(|n| n.trim_start_matches(':').replace('.', "_"));
    let token = format!(
        "brasa{}_{}",
        std::process::id(),
        ASKED.fetch_add(1, Ordering::Relaxed)
    );
    let path = format!(
        "/org/freedesktop/portal/desktop/request/{}/{token}",
        me.unwrap_or_default()
    );
    let request = Proxy::new(&bus, PORTAL, path, "org.freedesktop.portal.Request")?;
    let mut answers = request.receive_signal("Response")?;

    let mut folder = start.as_os_str().as_bytes().to_vec();
    folder.push(0);
    let options: HashMap<&str, Value> = HashMap::from([
        ("handle_token", Value::from(token.as_str())),
        ("directory", Value::from(true)),
        ("current_folder", Value::from(folder)),
    ]);
    let _: OwnedObjectPath = chooser.call("OpenFile", &(parent, title, options))?;
    let Some(answer) = answers.next() else {
        return Ok(Folder::Unavailable);
    };
    let (code, mut results): (u32, HashMap<String, OwnedValue>) = answer.body().deserialize()?;
    let uris: Vec<String> = match results.remove("uris") {
        Some(v) => v.try_into()?,
        None => Vec::new(),
    };
    Ok(read_answer(code, &uris))
}

/// CODE 0 is a choice; anything else, or nothing local in it, leaves things as they were.
fn read_answer(code: u32, uris: &[String]) -> Folder {
    match uris.first().and_then(|u| local_path(u)) {
        Some(path) if code == 0 => Folder::Chosen(path),
        _ => Folder::Cancelled,
    }
}

/// The path of a "file://" address, its %XX bytes decoded.
fn local_path(uri: &str) -> Option<PathBuf> {
    let rest = uri.strip_prefix("file://")?;
    if !rest.starts_with('/') {
        return None;
    }
    let mut bytes = Vec::with_capacity(rest.len());
    let mut left = rest.as_bytes();
    while let Some((&b, tail)) = left.split_first() {
        let hex = (b == b'%')
            .then(|| tail.get(..2))
            .flatten()
            .and_then(|h| std::str::from_utf8(h).ok())
            .and_then(|h| u8::from_str_radix(h, 16).ok());
        match hex {
            Some(decoded) => {
                bytes.push(decoded);
                left = &tail[2..];
            }
            None => {
                bytes.push(b);
                left = tail;
            }
        }
    }
    Some(PathBuf::from(OsString::from_vec(bytes)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_chosen_address_becomes_a_path() {
        let chosen = |uri: &str| read_answer(0, &[uri.to_string()]);
        assert_eq!(
            chosen("file:///home/u/My%20work/a%C3%A7%C3%A3o"),
            Folder::Chosen("/home/u/My work/ação".into())
        );
        assert_eq!(chosen("file:///x/100%"), Folder::Chosen("/x/100%".into()));
        assert_eq!(chosen("sftp://host/x"), Folder::Cancelled);
        assert_eq!(chosen("file://host/x"), Folder::Cancelled);
    }

    #[test]
    fn the_dialog_is_tied_to_an_x11_window() {
        use raw_window_handle::{XcbWindowHandle, XlibWindowHandle};
        let xlib = RawWindowHandle::Xlib(XlibWindowHandle::new(0x2a00007));
        assert_eq!(parent_id(xlib), "x11:2a00007");
        let id = std::num::NonZeroU32::new(255).unwrap();
        let xcb = RawWindowHandle::Xcb(XcbWindowHandle::new(id));
        assert_eq!(parent_id(xcb), "x11:ff");
    }

    #[test]
    fn a_closed_dialog_chooses_nothing() {
        let uri = ["file:///x".to_string()];
        assert_eq!(read_answer(1, &uri), Folder::Cancelled);
        assert_eq!(read_answer(2, &[]), Folder::Cancelled);
        assert_eq!(read_answer(0, &[]), Folder::Cancelled);
    }
}
