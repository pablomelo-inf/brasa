//! Interface state and what each key does. No terminal or tmux here, so it is all unit-tested.

use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

use crate::tmux::Session;

/// What the main loop must do after a key.
#[derive(Debug, PartialEq, Eq)]
pub enum Action {
    None,
    Quit,
    /// Leave the interface and attach (inside tmux: switch to it).
    Attach(String),
    /// Run `tm ARGS`, show its answer, reload the list.
    Run(Vec<String>),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Prompt {
    NewName,
    NewDir { name: String },
    Rename { old: String },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Mode {
    Normal,
    Filter,
    Input { prompt: Prompt, buf: String },
    ConfirmKill(String),
}

pub struct App {
    pub sessions: Vec<Session>,
    pub filter: String,
    /// Index into `visible()`.
    pub selected: usize,
    pub mode: Mode,
    pub status: String,
    pub preview: String,
    /// Folder suggested for new sessions.
    pub cwd: String,
}

impl App {
    pub fn new(cwd: String) -> Self {
        App {
            sessions: Vec::new(),
            filter: String::new(),
            selected: 0,
            mode: Mode::Normal,
            status: String::new(),
            preview: String::new(),
            cwd,
        }
    }

    pub fn visible(&self) -> Vec<&Session> {
        let f = self.filter.to_lowercase();
        self.sessions
            .iter()
            .filter(|s| f.is_empty() || s.name.to_lowercase().contains(&f))
            .collect()
    }

    pub fn current(&self) -> Option<&Session> {
        self.visible().get(self.selected).copied()
    }

    /// New list from tmux; the selection stays on the same session when it still exists.
    pub fn set_sessions(&mut self, sessions: Vec<Session>) {
        let keep = self.current().map(|s| s.name.clone());
        self.sessions = sessions;
        if let Some(name) = keep
            && let Some(i) = self.visible().iter().position(|s| s.name == name)
        {
            self.selected = i;
        }
        self.clamp();
    }

    fn clamp(&mut self) {
        let n = self.visible().len();
        self.selected = if n == 0 { 0 } else { self.selected.min(n - 1) };
    }

    fn select_by(&mut self, delta: isize) {
        let n = self.visible().len();
        if n > 0 {
            self.selected = (self.selected as isize + delta).clamp(0, n as isize - 1) as usize;
        }
    }

    pub fn on_key(&mut self, key: KeyEvent) -> Action {
        if key.modifiers.contains(KeyModifiers::CONTROL) && key.code == KeyCode::Char('c') {
            return Action::Quit;
        }
        match self.mode.clone() {
            Mode::Normal => self.key_normal(key),
            Mode::Filter => self.key_filter(key),
            Mode::Input { prompt, buf } => self.key_input(key, prompt, buf),
            Mode::ConfirmKill(name) => {
                self.mode = Mode::Normal;
                if matches!(key.code, KeyCode::Char('y') | KeyCode::Char('x')) {
                    Action::Run(vec!["kill".into(), name])
                } else {
                    self.status = "Kill cancelled.".into();
                    Action::None
                }
            }
        }
    }

    fn key_normal(&mut self, key: KeyEvent) -> Action {
        let name = self.current().map(|s| s.name.clone());
        let need = |app: &mut App| {
            app.status = "No session selected. Press n to create one.".into();
            Action::None
        };
        match key.code {
            KeyCode::Char('q') | KeyCode::Esc => Action::Quit,
            KeyCode::Down | KeyCode::Char('j') => {
                self.select_by(1);
                Action::None
            }
            KeyCode::Up | KeyCode::Char('k') => {
                self.select_by(-1);
                Action::None
            }
            KeyCode::Home | KeyCode::Char('g') => {
                self.selected = 0;
                Action::None
            }
            KeyCode::End | KeyCode::Char('G') => {
                self.select_by(isize::MAX / 2);
                Action::None
            }
            KeyCode::Char('/') => {
                self.mode = Mode::Filter;
                Action::None
            }
            KeyCode::Char('n') => {
                self.mode = Mode::Input {
                    prompt: Prompt::NewName,
                    buf: String::new(),
                };
                Action::None
            }
            KeyCode::Char('s') => Action::Run(vec!["save".into()]),
            KeyCode::Enter => match name {
                Some(n) => Action::Attach(n),
                None => need(self),
            },
            KeyCode::Char('r') => match name {
                Some(n) => {
                    self.mode = Mode::Input {
                        prompt: Prompt::Rename { old: n.clone() },
                        buf: n,
                    };
                    Action::None
                }
                None => need(self),
            },
            KeyCode::Char('x') => match name {
                Some(n) => {
                    self.mode = Mode::ConfirmKill(n);
                    Action::None
                }
                None => need(self),
            },
            KeyCode::Char('d') => match name {
                Some(n) => Action::Run(vec!["detach".into(), n]),
                None => need(self),
            },
            KeyCode::Char('o') => match name {
                Some(n) => Action::Run(vec!["open".into(), "--".into(), n]),
                None => need(self),
            },
            _ => Action::None,
        }
    }

    fn key_filter(&mut self, key: KeyEvent) -> Action {
        match key.code {
            KeyCode::Esc => {
                self.filter.clear();
                self.mode = Mode::Normal;
            }
            KeyCode::Enter => self.mode = Mode::Normal,
            KeyCode::Backspace => {
                self.filter.pop();
            }
            KeyCode::Down => self.select_by(1),
            KeyCode::Up => self.select_by(-1),
            KeyCode::Char(c) => {
                self.filter.push(c);
                self.selected = 0;
            }
            _ => {}
        }
        self.clamp();
        Action::None
    }

    fn key_input(&mut self, key: KeyEvent, prompt: Prompt, mut buf: String) -> Action {
        match key.code {
            KeyCode::Esc => {
                self.mode = Mode::Normal;
                self.status = "Cancelled.".into();
                return Action::None;
            }
            KeyCode::Backspace => {
                buf.pop();
            }
            KeyCode::Char(c) => buf.push(c),
            KeyCode::Enter => return self.submit(prompt, buf),
            _ => {}
        }
        self.mode = Mode::Input { prompt, buf };
        Action::None
    }

    fn submit(&mut self, prompt: Prompt, buf: String) -> Action {
        let value = buf.trim().to_string();
        match prompt {
            Prompt::NewName if value.is_empty() => {
                self.status = "The session needs a name.".into();
                self.mode = Mode::Input {
                    prompt: Prompt::NewName,
                    buf,
                };
                Action::None
            }
            Prompt::NewName => {
                self.mode = Mode::Input {
                    prompt: Prompt::NewDir { name: value },
                    buf: self.cwd.clone(),
                };
                Action::None
            }
            Prompt::NewDir { name } => {
                self.mode = Mode::Normal;
                let mut args = vec!["create".to_string(), name];
                if !value.is_empty() {
                    args.push(expand_tilde(&value));
                }
                Action::Run(args)
            }
            Prompt::Rename { old } => {
                self.mode = Mode::Normal;
                if value.is_empty() || value == old {
                    self.status = "Name unchanged.".into();
                    Action::None
                } else {
                    Action::Run(vec!["rename".into(), old, value])
                }
            }
        }
    }
}

/// "~" typed in the folder prompt: no shell here to expand it.
fn expand_tilde(path: &str) -> String {
    let home = std::env::var("HOME").unwrap_or_default();
    if path == "~" {
        home
    } else if let Some(rest) = path.strip_prefix("~/") {
        format!("{home}/{rest}")
    } else {
        path.to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn s(name: &str, attached: bool) -> Session {
        Session {
            name: name.into(),
            windows: 1,
            attached,
            window: "bash".into(),
            path: "~".into(),
        }
    }

    fn app() -> App {
        let mut a = App::new("/work".into());
        a.set_sessions(vec![s("livro", true), s("api", false), s("docker", false)]);
        a
    }

    fn press(a: &mut App, code: KeyCode) -> Action {
        a.on_key(KeyEvent::new(code, KeyModifiers::NONE))
    }

    fn typ(a: &mut App, text: &str) {
        for c in text.chars() {
            press(a, KeyCode::Char(c));
        }
    }

    #[test]
    fn moves_and_attaches() {
        let mut a = app();
        press(&mut a, KeyCode::Down);
        press(&mut a, KeyCode::Char('j'));
        press(&mut a, KeyCode::Down); // stays on the last one
        assert_eq!(
            press(&mut a, KeyCode::Enter),
            Action::Attach("docker".into())
        );
        press(&mut a, KeyCode::Char('g'));
        assert_eq!(a.current().unwrap().name, "livro");
    }

    #[test]
    fn creates_with_name_and_folder() {
        let mut a = app();
        press(&mut a, KeyCode::Char('n'));
        assert_eq!(
            press(&mut a, KeyCode::Enter),
            Action::None,
            "empty name is refused"
        );
        typ(&mut a, "nova");
        press(&mut a, KeyCode::Enter);
        assert_eq!(
            a.mode,
            Mode::Input {
                prompt: Prompt::NewDir {
                    name: "nova".into()
                },
                buf: "/work".into()
            }
        );
        typ(&mut a, "/x");
        assert_eq!(
            press(&mut a, KeyCode::Enter),
            Action::Run(vec!["create".into(), "nova".into(), "/work/x".into()])
        );
        assert_eq!(a.mode, Mode::Normal);
    }

    #[test]
    fn kill_asks_first() {
        let mut a = app();
        press(&mut a, KeyCode::Char('x'));
        assert_eq!(press(&mut a, KeyCode::Char('n')), Action::None);
        press(&mut a, KeyCode::Char('x'));
        assert_eq!(
            press(&mut a, KeyCode::Char('y')),
            Action::Run(vec!["kill".into(), "livro".into()])
        );
    }

    #[test]
    fn renames_and_skips_same_name() {
        let mut a = app();
        press(&mut a, KeyCode::Char('r'));
        assert_eq!(press(&mut a, KeyCode::Enter), Action::None);
        press(&mut a, KeyCode::Char('r'));
        for _ in 0.."livro".len() {
            press(&mut a, KeyCode::Backspace);
        }
        typ(&mut a, "book");
        assert_eq!(
            press(&mut a, KeyCode::Enter),
            Action::Run(vec!["rename".into(), "livro".into(), "book".into()])
        );
    }

    #[test]
    fn filter_narrows_and_esc_clears() {
        let mut a = app();
        press(&mut a, KeyCode::Char('/'));
        typ(&mut a, "DOC");
        assert_eq!(a.visible().len(), 1);
        assert_eq!(press(&mut a, KeyCode::Enter), Action::None);
        assert_eq!(
            press(&mut a, KeyCode::Enter),
            Action::Attach("docker".into())
        );
        press(&mut a, KeyCode::Char('/'));
        press(&mut a, KeyCode::Esc);
        assert_eq!(a.visible().len(), 3);
    }

    #[test]
    fn selection_follows_session_after_reload() {
        let mut a = app();
        press(&mut a, KeyCode::Down); // api
        a.set_sessions(vec![s("new", false), s("livro", true), s("api", false)]);
        assert_eq!(a.current().unwrap().name, "api");
        a.set_sessions(vec![s("livro", true)]);
        assert_eq!(a.current().unwrap().name, "livro");
        a.set_sessions(vec![]);
        assert!(a.current().is_none());
        assert_eq!(press(&mut a, KeyCode::Enter), Action::None);
    }

    #[test]
    fn open_passes_name_after_double_dash() {
        let mut a = app();
        assert_eq!(
            press(&mut a, KeyCode::Char('o')),
            Action::Run(vec!["open".into(), "--".into(), "livro".into()])
        );
    }
}
