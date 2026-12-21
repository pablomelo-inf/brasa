//! What the window asks of the machine, behind one trait so the interface is tested with a fake.
//! The real one reads tmux directly and runs every action through `tm`, with the session name as one
//! argument (never through a shell).

use crate::attention::Seen;
use crate::picker::Folder;
use crate::terminal::Terminal;
use crate::tmux::{self, Session};
use eframe::egui;
use std::collections::HashMap;
use std::path::Path;
use std::process::{Command, Stdio};
use std::time::{SystemTime, UNIX_EPOCH};

pub trait Engine: Send + Sync + 'static {
    fn sessions(&self) -> Vec<Session>;
    fn preview(&self, name: &str) -> String;
    fn last_save(&self) -> Option<u64>;
    /// What tmux says about each session's windows, for the sessions that wait for the user.
    fn windows(&self) -> HashMap<String, Seen>;
    /// The clock, in seconds since 1970 (behind the trait so tests can move it).
    fn now(&self) -> u64;
    /// A desktop notification (it never blocks and never fails: without a notifier there is none).
    fn notify(&self, title: &str, body: &str);
    /// Whether setup ran here (tm _configured): if not, the window opens on the setup assistant.
    fn configured(&self) -> bool;
    /// A live terminal on SESSION (tmux attach), redrawing CTX; none if it cannot open one.
    fn terminal(&self, session: &str, ctx: &egui::Context) -> Option<Terminal>;
    /// The system's folder dialog, opened in START over the window PARENT; it waits for the person.
    fn pick_folder(&self, start: &Path, title: &str, parent: &str) -> Folder;
    /// A loose terminal: the user's shell in their home folder, redrawing CTX.
    fn shell(&self, ctx: &egui::Context) -> Option<Terminal>;
    /// `tm ARGS`: its last line on success, its error otherwise.
    fn run(&self, args: &[String]) -> Result<String, String>;
}

/// The machine: tmux for reading, tm for every action.
pub struct Tm;

impl Engine for Tm {
    fn sessions(&self) -> Vec<Session> {
        tmux::list()
    }
    fn preview(&self, name: &str) -> String {
        tmux::preview(name)
    }
    fn last_save(&self) -> Option<u64> {
        tmux::last_save()
    }
    fn windows(&self) -> HashMap<String, Seen> {
        tmux::windows()
    }
    fn now(&self) -> u64 {
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0)
    }
    fn notify(&self, title: &str, body: &str) {
        let (title, body) = (title.to_string(), body.to_string());
        // On a thread of its own: waiting for the notifier must not stop the window.
        std::thread::spawn(move || {
            // Arguments, never a shell; "--" so a session name that starts with "-" is not an option.
            let sent = Command::new("notify-send")
                .args([
                    "--app-name=brasa",
                    "--icon=brasa",
                    "--expire-time=8000",
                    "--",
                ])
                .args([&title, &body])
                .stderr(Stdio::null())
                .status()
                .is_ok_and(|s| s.success());
            if !sent {
                // The desktop's own D-Bus service, through gdbus (it comes with GNOME).
                let _ = Command::new("gdbus")
                    .args([
                        "call",
                        "--session",
                        "--dest=org.freedesktop.Notifications",
                        "--object-path=/org/freedesktop/Notifications",
                        "--method=org.freedesktop.Notifications.Notify",
                        "--",
                        "brasa",
                        "0",
                        "brasa",
                        &gvariant_string(&title),
                        &gvariant_string(&body),
                        "[]",
                        "{}",
                        "8000",
                    ])
                    .stdout(Stdio::null())
                    .stderr(Stdio::null())
                    .status();
            }
        });
    }
    fn configured(&self) -> bool {
        tmux::run_tm(&["_configured".to_string()]).is_ok()
    }
    fn terminal(&self, session: &str, ctx: &egui::Context) -> Option<Terminal> {
        Terminal::attach(session, &[], (80, 24), Some(ctx.clone())).ok()
    }
    fn pick_folder(&self, start: &Path, title: &str, parent: &str) -> Folder {
        crate::picker::pick(start, title, parent)
    }
    fn shell(&self, ctx: &egui::Context) -> Option<Terminal> {
        let var = |k: &str| std::env::var(k).ok().filter(|v| !v.is_empty());
        let shell = var("SHELL").unwrap_or_else(|| "/bin/bash".into());
        let home = var("HOME").unwrap_or_else(|| "/".into());
        Terminal::shell(&shell, &home, &[], (80, 24), Some(ctx.clone())).ok()
    }
    fn run(&self, args: &[String]) -> Result<String, String> {
        tmux::run_tm(args)
    }
}

/// Everything the window can do, each as one `tm` command.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Action {
    Create {
        name: String,
        dir: String,
    },
    Rename {
        old: String,
        to: String,
    },
    Kill(String),
    Detach(String),
    /// Opens the session in a terminal window (tm open knows GNOME Terminal, Konsole, kitty...).
    Open(String),
    Save,
}

impl Action {
    /// The arguments for `tm`. HOME expands "~" in a folder, as a shell would.
    pub fn args(&self, home: &str) -> Result<Vec<String>, String> {
        let on = |command: &[&str], name: &str| -> Result<Vec<String>, String> {
            let mut args: Vec<String> = command.iter().map(|s| s.to_string()).collect();
            args.push(need("The session", name)?);
            Ok(args)
        };
        match self {
            Action::Create { name, dir } => {
                let mut args = vec!["create".to_string(), need("The name", name)?];
                let dir = crate::folders::expand(dir, home);
                if !dir.is_empty() {
                    args.push(dir);
                }
                Ok(args)
            }
            Action::Rename { old, to } => {
                let mut args = on(&["rename"], old)?;
                args.push(need("The new name", to)?);
                Ok(args)
            }
            Action::Kill(name) => on(&["kill"], name),
            Action::Detach(name) => on(&["detach"], name),
            Action::Open(name) => on(&["open", "--"], name),
            Action::Save => Ok(vec!["save".to_string()]),
        }
    }
}

fn need(what: &str, value: &str) -> Result<String, String> {
    if value.trim().is_empty() {
        Err(format!("{what} is empty"))
    } else {
        Ok(value.to_string())
    }
}

/// TEXT as a GVariant string literal, which gdbus reads its arguments as: in single quotes, with the
/// backslash and the quote escaped, so a session name cannot end the string and add to the call.
fn gvariant_string(text: &str) -> String {
    let mut out = String::from("'");
    for c in text.chars() {
        match c {
            '\\' | '\'' => {
                out.push('\\');
                out.push(c);
            }
            '\n' => out.push_str("\\n"),
            c if c.is_control() => {}
            c => out.push(c),
        }
    }
    out.push('\'');
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(a: Action) -> Vec<String> {
        a.args("/home/u").unwrap()
    }

    #[test]
    fn create_expands_home_and_skips_an_empty_folder() {
        let c = |dir: &str| Action::Create {
            name: "api".into(),
            dir: dir.into(),
        };
        assert_eq!(args(c("~/work/api")), ["create", "api", "/home/u/work/api"]);
        assert_eq!(args(c("~")), ["create", "api", "/home/u"]);
        assert_eq!(args(c("  ")), ["create", "api"]);
        assert_eq!(args(c("/srv/x")), ["create", "api", "/srv/x"]);
        // "~user" is not expanded: tm gets it as typed.
        assert_eq!(args(c("~other/x")), ["create", "api", "~other/x"]);
    }

    #[test]
    fn a_name_is_one_argument_whatever_it_holds() {
        assert_eq!(args(Action::Kill("a b".into())), ["kill", "a b"]);
        assert_eq!(args(Action::Detach("$(x)".into())), ["detach", "$(x)"]);
        // open takes options, so "--" keeps a name like "-x" from being read as one.
        assert_eq!(args(Action::Open("-x".into())), ["open", "--", "-x"]);
        assert_eq!(
            args(Action::Rename {
                old: "a".into(),
                to: "b c".into()
            }),
            ["rename", "a", "b c"]
        );
        assert_eq!(args(Action::Save), ["save"]);
    }

    #[test]
    fn empty_names_are_refused() {
        for a in [
            Action::Create {
                name: " ".into(),
                dir: String::new(),
            },
            Action::Kill(String::new()),
            Action::Open(String::new()),
            Action::Rename {
                old: "a".into(),
                to: "".into(),
            },
            Action::Rename {
                old: "".into(),
                to: "b".into(),
            },
        ] {
            assert!(a.args("/h").is_err(), "{a:?}");
        }
    }

    #[test]
    fn a_text_cannot_break_out_of_its_gvariant_quotes() {
        assert_eq!(gvariant_string("book: bell"), "'book: bell'");
        assert_eq!(gvariant_string("it's"), "'it\\'s'");
        assert_eq!(gvariant_string("a\\b"), "'a\\\\b'");
        assert_eq!(gvariant_string("two\nlines"), "'two\\nlines'");
        assert_eq!(
            gvariant_string("x\u{7}y"),
            "'xy'",
            "control characters are dropped"
        );
        assert_eq!(gvariant_string("'; evil ['"), "'\\'; evil [\\''");
    }
}
