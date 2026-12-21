//! Reads sessions straight from tmux and runs every action through the `tm` engine (bin/tm),
//! so the rules live in one place: the window only shows them.

use crate::attention::Seen;
use std::collections::HashMap;
use std::env;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::time::UNIX_EPOCH;

/// One tmux session, as the list shows it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Session {
    pub name: String,
    pub windows: u32,
    /// Terminals attached to it (the brasa window's own included, until it takes itself out).
    pub clients: u32,
    /// Active window's name.
    pub window: String,
    /// Active pane's folder, with $HOME shown as "~".
    pub path: String,
    /// A shell of the window's own, without tmux: listed with the sessions, but not one of them.
    pub loose: bool,
}

/// Fields are tab-separated and the name comes last, so a name with a tab in it still survives.
/// C.UTF-8 because without a UTF-8 locale tmux prints tabs as "_" (see tmux.service).
const FORMAT: &str = "#{session_windows}\t#{session_attached}\t#{window_name}\t#{pane_current_path}\t#{session_name}";

pub fn parse_sessions(out: &str, home: &str) -> Vec<Session> {
    out.lines()
        .filter_map(|line| {
            let mut f = line.splitn(5, '\t');
            let windows = f.next()?.parse().ok()?;
            let clients = f.next()?.parse().ok()?;
            let window = f.next()?.to_string();
            let path = tilde(f.next()?, home);
            let name = f.next()?.to_string();
            Some(Session {
                name,
                windows,
                clients,
                window,
                path,
                loose: false,
            })
        })
        .collect()
}

impl Session {
    /// In use: some terminal shows it.
    pub fn attached(&self) -> bool {
        self.clients > 0
    }
}

pub(crate) fn tilde(path: &str, home: &str) -> String {
    if home.is_empty() {
        return path.to_string();
    }
    if path == home {
        "~".to_string()
    } else if let Some(rest) = path.strip_prefix(home).filter(|r| r.starts_with('/')) {
        format!("~{rest}")
    } else {
        path.to_string()
    }
}

fn tmux() -> Command {
    let mut c = Command::new("tmux");
    c.env("LC_ALL", "C.UTF-8");
    c
}

/// Every session; none when no tmux server is running (or tmux is missing).
pub fn list() -> Vec<Session> {
    let home = env::var("HOME").unwrap_or_default();
    match tmux().args(["list-sessions", "-F", FORMAT]).output() {
        Ok(o) if o.status.success() => parse_sessions(&String::from_utf8_lossy(&o.stdout), &home),
        _ => Vec::new(),
    }
}

/// Per window: when it last printed, its bell flag, whether it is the active one, its program, the session.
const WINDOW_FORMAT: &str = "#{window_activity}\t#{window_bell_flag}\t#{window_active}\t#{pane_current_command}\t#{session_name}";

/// What attention needs of each session, its windows folded: the latest activity, a bell in any, and the
/// program of the active window.
pub fn parse_windows(out: &str) -> HashMap<String, Seen> {
    let mut seen: HashMap<String, Seen> = HashMap::new();
    for line in out.lines() {
        let mut f = line.splitn(5, '\t');
        let (Some(activity), Some(bell), Some(active), Some(command), Some(name)) =
            (f.next(), f.next(), f.next(), f.next(), f.next())
        else {
            continue;
        };
        let Ok(activity) = activity.parse::<u64>() else {
            continue;
        };
        let (bell, active) = (bell == "1", active == "1");
        let entry = seen.entry(name.to_string()).or_insert_with(|| Seen {
            activity: 0,
            bell: false,
            command: command.to_string(),
        });
        entry.activity = entry.activity.max(activity);
        entry.bell |= bell;
        if active {
            entry.command = command.to_string();
        }
    }
    seen
}

/// Every session's windows as attention reads them; empty when no tmux server is running.
pub fn windows() -> HashMap<String, Seen> {
    match tmux()
        .args(["list-windows", "-a", "-F", WINDOW_FORMAT])
        .output()
    {
        Ok(o) if o.status.success() => parse_windows(&String::from_utf8_lossy(&o.stdout)),
        _ => HashMap::new(),
    }
}

/// Text on screen in the session's active pane. "=NAME:" is an exact match, never a prefix.
pub fn preview(name: &str) -> String {
    match tmux()
        .args(["capture-pane", "-p", "-t", &format!("={name}:")])
        .output()
    {
        Ok(o) if o.status.success() => String::from_utf8_lossy(&o.stdout).trim_end().to_string(),
        _ => String::new(),
    }
}

/// The engine: BRASA_TM if set, else `tm` from PATH.
pub fn engine() -> String {
    env::var("BRASA_TM")
        .ok()
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "tm".to_string())
}

/// When the last save was written (seconds since 1970), from resurrect's "last" link, as tm finds it.
pub fn last_save() -> Option<u64> {
    let data = env::var("XDG_DATA_HOME")
        .ok()
        .filter(|s| !s.is_empty())
        .map(PathBuf::from)
        .or_else(|| {
            env::var("HOME")
                .ok()
                .map(|h| PathBuf::from(h).join(".local/share"))
        })?;
    let meta = std::fs::metadata(data.join("tmux/resurrect/last")).ok()?;
    meta.modified()
        .ok()?
        .duration_since(UNIX_EPOCH)
        .ok()
        .map(|d| d.as_secs())
}

/// Runs `tm ARGS` and returns the last line it printed, for the status bar.
pub fn run_tm(args: &[String]) -> Result<String, String> {
    let out = Command::new(engine())
        .args(args)
        .stdin(Stdio::null())
        .output()
        .map_err(|e| format!("could not run {}: {e}", engine()))?;
    let text = |b: &[u8]| {
        String::from_utf8_lossy(b)
            .lines()
            .rfind(|l| !l.trim().is_empty())
            .unwrap_or("")
            .to_string()
    };
    if out.status.success() {
        Ok(text(&out.stdout))
    } else {
        let err = text(&out.stderr);
        Err(if err.is_empty() {
            text(&out.stdout)
        } else {
            err
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn folds_the_windows_of_a_session_into_what_attention_needs() {
        // activity, bell, active window, command, session (name last: it may hold a tab)
        let out = "100\t0\t0\tvim\tbook\n\
                   250\t1\t1\tbash\tbook\n\
                   90\t0\t1\tclaude\tapi\n\
                   5\t0\t1\tsh\twith\ttab\n";
        let w = parse_windows(out);
        assert_eq!(w.len(), 3);
        let book = &w["book"];
        assert_eq!(book.activity, 250, "the latest of its windows");
        assert!(book.bell, "a bell in any window");
        assert_eq!(book.command, "bash", "the active window's program");
        assert_eq!(w["api"].command, "claude");
        assert_eq!(w["with\ttab"].activity, 5);
        assert!(parse_windows("").is_empty());
        assert!(parse_windows("junk\n1\n").is_empty());
    }

    #[test]
    fn parses_tmux_output() {
        let out = "3\t2\tclaude\t/home/u/projects/book\tbook\n\
                   1\t0\tbash\t/home/u\ta b\n\
                   2\t0\tvim\t/home/user2/x\twith\ttab\n";
        let s = parse_sessions(out, "/home/u");
        assert_eq!(s.len(), 3);
        assert_eq!(s[0].name, "book");
        // Two terminals attached: counted, so the window can leave its own out.
        assert_eq!(s[0].clients, 2);
        assert!(s[0].attached());
        assert_eq!(s[0].windows, 3);
        assert_eq!(s[0].path, "~/projects/book");
        assert_eq!(s[1].name, "a b");
        assert_eq!(s[1].path, "~");
        assert!(!s[1].attached());
        // /home/user2 is not inside /home/u; the name keeps its tab.
        assert_eq!(s[2].path, "/home/user2/x");
        assert_eq!(s[2].name, "with\ttab");
    }

    #[test]
    fn skips_broken_lines() {
        assert!(parse_sessions("garbage\n\nx\t0\tw\t/p\tn\n", "/h").is_empty());
    }
}
