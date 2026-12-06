//! What the window asks of the machine, behind one trait so the interface is tested with a fake.
//! The real one reads tmux directly and runs every action through `tm`, with the session name as one
//! argument (never through a shell).

use crate::terminal::Terminal;
use crate::tmux::{self, Session};
use eframe::egui;

pub trait Engine: Send + Sync + 'static {
    fn sessions(&self) -> Vec<Session>;
    fn preview(&self, name: &str) -> String;
    fn last_save(&self) -> Option<u64>;
    /// Whether setup ran here (tm _configured): if not, the window opens on the setup assistant.
    fn configured(&self) -> bool;
    /// A live terminal on SESSION (tmux attach), redrawing CTX; none if it cannot open one.
    fn terminal(&self, session: &str, ctx: &egui::Context) -> Option<Terminal>;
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
    fn configured(&self) -> bool {
        tmux::run_tm(&["_configured".to_string()]).is_ok()
    }
    fn terminal(&self, session: &str, ctx: &egui::Context) -> Option<Terminal> {
        Terminal::attach(session, &[], (80, 24), Some(ctx.clone())).ok()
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
                let dir = expand(dir, home);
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

/// "~" and "~/x" are the user's home, as in a shell; anything else stays as typed.
fn expand(dir: &str, home: &str) -> String {
    let dir = dir.trim();
    if dir == "~" {
        home.to_string()
    } else if let Some(rest) = dir.strip_prefix("~/") {
        format!("{home}/{rest}")
    } else {
        dir.to_string()
    }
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
}
