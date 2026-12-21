//! Which sessions wait for the user: they printed something and went quiet, asked a question, rang the
//! bell, or the program in them ended. Pure rules: the window feeds in what tmux says and the clock, and
//! gets back each session's state. Nothing here runs a program.

use crate::tmux::Session;
use std::collections::HashMap;

/// Why a session waits, from the weakest to the strongest (the order is the urgency).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Reason {
    /// It printed and went quiet.
    Quiet,
    /// The program that was running ended: the shell is back.
    Done,
    /// A bell rang.
    Bell,
    /// The end of the screen looks like a question.
    Asking,
}

/// A session that waits, and since when (seconds since 1970): older ones come first in the list.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Attention {
    pub reason: Reason,
    pub since: u64,
}

/// What tmux says about a session at one poll, its windows folded into one.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Seen {
    /// When any of its windows last printed.
    pub activity: u64,
    /// Whether a window has its bell flag up (tmux keeps it up until the window is visited).
    pub bell: bool,
    /// The program in front in the active window.
    pub command: String,
}

/// What the window remembers of a session between polls.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Track {
    last_activity: u64,
    bell: bool,
    /// A program other than the shell was seen in front: its end is news.
    ran: bool,
    /// It printed while the window was watching and nobody looked since: it may be waiting.
    output: bool,
    /// The strongest reason the desktop was told about for the wait it is in now.
    notified: Option<Reason>,
    pub attention: Option<Attention>,
}

/// How long a session must be quiet, and the texts that make the end of a screen a question.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Config {
    pub quiet: u64,
    pub asks: Vec<String>,
}

const QUIET: u64 = 10;
/// Plain text, in lower case, looked for in the last lines of the screen.
const ASKS: [&str; 11] = [
    "[y/n]",
    "(y/n)",
    "[yes/no]",
    "(yes/no)",
    "[sudo] password",
    "password:",
    "do you want to",
    "do you trust",
    "press enter",
    "continue?",
    "proceed?",
];
/// Lines at the end of the screen that count as "the end".
const TAIL_LINES: usize = 8;

impl Default for Config {
    fn default() -> Config {
        Config {
            quiet: QUIET,
            asks: ASKS.iter().map(|a| a.to_string()).collect(),
        }
    }
}

/// The user's file: `quiet=SECONDS` (1 to 3600) and `ask=TEXT` lines, added to the defaults. `#` starts a
/// comment; anything else is ignored, so a typo never stops the window.
pub fn parse_config(text: &str) -> Config {
    let mut c = Config::default();
    for line in text.lines().map(str::trim) {
        if let Some(n) = line.strip_prefix("quiet=") {
            if let Ok(n) = n.trim().parse::<u64>()
                && (1..=3600).contains(&n)
            {
                c.quiet = n;
            }
        } else if let Some(a) = line.strip_prefix("ask=") {
            let a = a.trim().to_lowercase();
            if !a.is_empty() {
                c.asks.push(a);
            }
        }
    }
    c
}

/// Whether the end of TAIL (a screen, as text) looks like a question.
pub fn asks(tail: &str, cfg: &Config) -> bool {
    let lines: Vec<&str> = tail.lines().filter(|l| !l.trim().is_empty()).collect();
    let end = lines[lines.len().saturating_sub(TAIL_LINES)..]
        .join("\n")
        .to_lowercase();
    cfg.asks.iter().any(|a| end.contains(a.as_str()))
}

fn is_shell(command: &str) -> bool {
    matches!(command, "bash" | "zsh" | "sh" | "fish" | "dash")
}

/// One poll of one session. PREV is what the last poll left (none the first time: nothing is flagged on
/// first sight, so a session that has been quiet for hours is not news). LOOKING: the user is on this
/// session now, so it waits for nothing. TAIL reads the screen and is called only when that could change
/// the answer.
pub fn step(
    prev: Option<Track>,
    seen: &Seen,
    looking: bool,
    now: u64,
    cfg: &Config,
    tail: impl FnOnce() -> String,
) -> Track {
    let Some(mut t) = prev else {
        return Track {
            last_activity: seen.activity,
            bell: seen.bell,
            ran: !is_shell(&seen.command),
            ..Track::default()
        };
    };
    let rang = seen.bell && !t.bell;
    let printed = seen.activity > t.last_activity;
    let ended = t.ran && is_shell(&seen.command);
    t.bell = seen.bell;
    t.ran = !is_shell(&seen.command);
    if printed {
        t.last_activity = seen.activity;
        t.output = true;
        // It went on by itself: it was not waiting. A bell and an ended program stay until looked at.
        if t.attention
            .is_some_and(|a| a.reason <= Reason::Quiet || a.reason == Reason::Asking)
        {
            t.attention = None;
        }
    }
    if looking {
        t.attention = None;
        t.output = false;
        return t;
    }
    let mut found = None;
    if rang {
        found = found.max(Some(Reason::Bell));
    }
    if ended {
        found = found.max(Some(Reason::Done));
    }
    let strongest = t.attention.map(|a| a.reason);
    if t.output
        && now.saturating_sub(t.last_activity) >= cfg.quiet
        && strongest < Some(Reason::Asking)
    {
        let reason = if asks(&tail(), cfg) {
            Reason::Asking
        } else {
            Reason::Quiet
        };
        found = found.max(Some(reason));
    }
    t.attention = match (t.attention, found) {
        (Some(a), Some(r)) if r > a.reason => Some(Attention {
            reason: r,
            since: a.since,
        }),
        (Some(a), _) => Some(a),
        (None, Some(reason)) => Some(Attention { reason, since: now }),
        (None, None) => None,
    };
    t
}

/// The sessions as the list shows them: those that wait first, the most urgent and then the oldest
/// first, and the rest in the order they came.
pub fn order<'a>(sessions: &'a [Session], tracks: &HashMap<String, Track>) -> Vec<&'a Session> {
    let waiting = |s: &Session| tracks.get(&s.name).and_then(|t| t.attention);
    let mut first: Vec<&Session> = sessions.iter().filter(|s| waiting(s).is_some()).collect();
    first.sort_by_key(|s| {
        let a = waiting(s).unwrap();
        (std::cmp::Reverse(a.reason), a.since)
    });
    first.extend(sessions.iter().filter(|s| waiting(s).is_none()));
    first
}

/// The user is on this session now (or clicked it): nothing waits, and it is not flagged again until it
/// prints something new.
pub fn acknowledge(t: &mut Track) {
    t.attention = None;
    t.output = false;
}

/// The names of the list, in the order to show. WANTED is the order the rules ask for; while the mouse is
/// over the list (FROZEN) the order the person sees stays, so a row never moves from under the pointer:
/// new sessions go at the end and gone ones drop out. The new order shows once the mouse leaves.
pub fn stable_order(previous: &[String], wanted: &[&Session], frozen: bool) -> Vec<String> {
    if !frozen {
        return wanted.iter().map(|s| s.name.clone()).collect();
    }
    let alive = |n: &&String| wanted.iter().any(|s| &s.name == *n);
    let mut names: Vec<String> = previous.iter().filter(alive).cloned().collect();
    names.extend(
        wanted
            .iter()
            .filter(|s| !previous.contains(&s.name))
            .map(|s| s.name.clone()),
    );
    names
}

/// The waits to tell the desktop about now, most urgent first: those not told yet, or that grew stronger
/// since (a quiet one that turned into a question). IN_FRONT: the window is in front, so the list shows
/// them already; they count as told and are not announced later when the window goes behind.
pub fn notifications(tracks: &mut HashMap<String, Track>, in_front: bool) -> Vec<(String, Reason)> {
    let mut news = Vec::new();
    for (name, t) in tracks.iter_mut() {
        let Some(a) = t.attention else {
            t.notified = None;
            continue;
        };
        if t.notified.is_none_or(|told| a.reason > told) {
            t.notified = Some(a.reason);
            if !in_front {
                news.push((name.clone(), a.reason, a.since));
            }
        }
    }
    news.sort_by_key(|(name, reason, since)| (std::cmp::Reverse(*reason), *since, name.clone()));
    news.into_iter()
        .map(|(name, reason, _)| (name, reason))
        .collect()
}

/// How many sessions wait.
pub fn count(tracks: &HashMap<String, Track>) -> usize {
    tracks.values().filter(|t| t.attention.is_some()).count()
}

#[cfg(test)]
mod tests {
    use super::*;

    const NOW: u64 = 1_000_000;

    fn seen(activity: u64, bell: bool, command: &str) -> Seen {
        Seen {
            activity,
            bell,
            command: command.to_string(),
        }
    }

    /// One poll: the session NOT looked at, no question on the screen.
    fn poll(prev: Option<Track>, s: &Seen, now: u64) -> Track {
        step(prev, s, false, now, &Config::default(), String::new)
    }

    fn reason(t: &Track) -> Option<Reason> {
        t.attention.map(|a| a.reason)
    }

    #[test]
    fn the_config_has_defaults_and_reads_the_users_lines() {
        let c = Config::default();
        assert_eq!(c.quiet, 10);
        assert!(c.asks.iter().any(|a| a == "[y/n]"));
        let c =
            parse_config("# mine\nquiet=30\nask=Continue anyway\nask=  \nquiet=abc\nnonsense\n");
        assert_eq!(c.quiet, 30, "a bad line keeps the earlier good value");
        assert!(c.asks.iter().any(|a| a == "continue anyway"), "lower case");
        assert!(c.asks.iter().any(|a| a == "[y/n]"), "added to the defaults");
        assert!(!c.asks.iter().any(|a| a.trim().is_empty()));
        // Out of range values are not taken: a 0 would flag everything at once.
        assert_eq!(parse_config("quiet=0").quiet, 10);
        assert_eq!(parse_config("quiet=999999").quiet, 10);
    }

    #[test]
    fn questions_are_looked_for_at_the_end_of_the_screen() {
        let c = Config::default();
        assert!(asks("Do you want to continue? [Y/n] ", &c));
        assert!(asks("[sudo] password for me:", &c));
        assert!(asks("Overwrite? (y/n)", &c));
        assert!(!asks("all done\n$ ", &c));
        // Only the last lines: a question answered long ago, scrolled up, is not a question.
        let old = format!("Proceed? [y/n]\n{}\n$ ", "line\n".repeat(20));
        assert!(!asks(&old, &c));
        // Trailing blank lines (capture-pane pads the screen) do not push it out.
        let padded = format!("Proceed? [y/n]\n{}", "\n".repeat(30));
        assert!(asks(&padded, &c));
    }

    #[test]
    fn nothing_is_flagged_on_first_sight() {
        // A session quiet for hours, or with an old bell, is not news when the window opens.
        let t = poll(None, &seen(NOW - 7200, true, "bash"), NOW);
        assert_eq!(t.attention, None);
    }

    #[test]
    fn output_then_quiet_flags_after_the_wait() {
        let t = poll(None, &seen(NOW, false, "bash"), NOW);
        let t = poll(Some(t), &seen(NOW + 5, false, "bash"), NOW + 6); // it printed
        assert_eq!(t.attention, None, "just printed");
        let t = poll(Some(t), &seen(NOW + 5, false, "bash"), NOW + 14);
        assert_eq!(t.attention, None, "9 s quiet is not enough");
        let t = poll(Some(t), &seen(NOW + 5, false, "bash"), NOW + 16);
        assert_eq!(reason(&t), Some(Reason::Quiet));
        let since = t.attention.unwrap().since;
        let t = poll(Some(t), &seen(NOW + 5, false, "bash"), NOW + 60);
        assert_eq!(t.attention.unwrap().since, since, "the flag keeps its age");
    }

    #[test]
    fn quiet_without_watched_output_is_not_flagged() {
        let mut t = poll(None, &seen(NOW, false, "bash"), NOW);
        for i in 1..20 {
            t = poll(Some(t), &seen(NOW, false, "bash"), NOW + i * 10);
        }
        assert_eq!(t.attention, None);
    }

    #[test]
    fn printing_again_clears_quiet() {
        let t = poll(None, &seen(NOW, false, "bash"), NOW);
        let t = poll(Some(t), &seen(NOW + 1, false, "bash"), NOW + 2);
        let t = poll(Some(t), &seen(NOW + 1, false, "bash"), NOW + 20);
        assert_eq!(reason(&t), Some(Reason::Quiet));
        let t = poll(Some(t), &seen(NOW + 21, false, "bash"), NOW + 22);
        assert_eq!(t.attention, None, "it was not waiting after all");
    }

    #[test]
    fn a_question_on_the_screen_is_the_most_urgent_quiet() {
        let c = Config::default();
        let t = step(None, &seen(NOW, false, "apt"), false, NOW, &c, String::new);
        let t = step(
            Some(t),
            &seen(NOW + 1, false, "apt"),
            false,
            NOW + 2,
            &c,
            String::new,
        );
        let ask = || "Do you want to continue? [Y/n]".to_string();
        let t = step(
            Some(t),
            &seen(NOW + 1, false, "apt"),
            false,
            NOW + 20,
            &c,
            ask,
        );
        assert_eq!(reason(&t), Some(Reason::Asking));
    }

    #[test]
    fn the_screen_is_read_only_when_it_could_matter() {
        // capture-pane costs a process: not asked while the session is busy or was just looked at.
        let c = Config::default();
        let boom = || panic!("the screen was read");
        let t = step(None, &seen(NOW, false, "bash"), false, NOW, &c, boom);
        let t = step(
            Some(t),
            &seen(NOW + 1, false, "bash"),
            false,
            NOW + 2,
            &c,
            boom,
        );
        let _ = step(
            Some(t),
            &seen(NOW + 1, false, "bash"),
            true,
            NOW + 30,
            &c,
            boom,
        );
    }

    #[test]
    fn the_bell_flags_once_it_rings_and_stays_until_looked_at() {
        let t = poll(None, &seen(NOW, false, "bash"), NOW);
        let t = poll(Some(t), &seen(NOW + 1, true, "bash"), NOW + 2);
        assert_eq!(reason(&t), Some(Reason::Bell));
        // tmux keeps the flag up; the session printing nothing more does not drop it.
        let t = poll(Some(t), &seen(NOW + 1, true, "bash"), NOW + 100);
        assert_eq!(reason(&t), Some(Reason::Bell));
    }

    #[test]
    fn an_old_bell_flag_is_not_a_new_bell() {
        let t = poll(None, &seen(NOW, true, "bash"), NOW);
        let t = poll(Some(t), &seen(NOW, true, "bash"), NOW + 2);
        assert_eq!(
            t.attention, None,
            "the flag was already up when the window opened"
        );
    }

    #[test]
    fn a_program_that_ended_flags_done() {
        let t = poll(None, &seen(NOW, false, "bash"), NOW);
        let t = poll(Some(t), &seen(NOW + 1, false, "claude"), NOW + 2);
        assert_eq!(t.attention, None, "still running");
        let t = poll(Some(t), &seen(NOW + 3, false, "bash"), NOW + 4);
        assert_eq!(reason(&t), Some(Reason::Done));
        // The shell it falls back to is not a program that "ended" again.
        let t = poll(Some(t), &seen(NOW + 3, false, "bash"), NOW + 8);
        assert_eq!(reason(&t), Some(Reason::Done));
    }

    #[test]
    fn looking_at_it_clears_and_does_not_flag_again_until_new_output() {
        let c = Config::default();
        let t = poll(None, &seen(NOW, false, "bash"), NOW);
        let t = poll(Some(t), &seen(NOW + 1, true, "bash"), NOW + 2);
        assert_eq!(reason(&t), Some(Reason::Bell));
        let t = step(
            Some(t),
            &seen(NOW + 1, true, "bash"),
            true,
            NOW + 3,
            &c,
            String::new,
        );
        assert_eq!(t.attention, None);
        // Left alone for a minute with the same old output: nothing to flag.
        let t = poll(Some(t), &seen(NOW + 1, true, "bash"), NOW + 70);
        assert_eq!(t.attention, None);
        // New output, then quiet: flagged again.
        let t = poll(Some(t), &seen(NOW + 80, true, "bash"), NOW + 81);
        let t = poll(Some(t), &seen(NOW + 80, true, "bash"), NOW + 100);
        assert_eq!(reason(&t), Some(Reason::Quiet));
    }

    #[test]
    fn the_stronger_reason_wins_and_keeps_the_older_age() {
        let c = Config::default();
        let t = poll(None, &seen(NOW, false, "bash"), NOW);
        let t = poll(Some(t), &seen(NOW + 1, false, "bash"), NOW + 2);
        let t = poll(Some(t), &seen(NOW + 1, false, "bash"), NOW + 20);
        let quiet_since = t.attention.unwrap().since;
        let ask = || "Proceed? [y/n]".to_string();
        let t = step(
            Some(t),
            &seen(NOW + 1, false, "bash"),
            false,
            NOW + 30,
            &c,
            ask,
        );
        assert_eq!(reason(&t), Some(Reason::Asking));
        assert_eq!(t.attention.unwrap().since, quiet_since);
    }

    fn session(name: &str) -> Session {
        Session {
            name: name.to_string(),
            windows: 1,
            clients: 0,
            window: "w".to_string(),
            path: "~".to_string(),
            loose: false,
        }
    }

    fn flagged(reason: Reason, since: u64) -> Track {
        Track {
            attention: Some(Attention { reason, since }),
            ..Track::default()
        }
    }

    #[test]
    fn the_list_does_not_move_under_the_mouse() {
        let l = vec![session("a"), session("b"), session("c"), session("d")];
        let mut tracks = HashMap::new();
        tracks.insert("c".to_string(), flagged(Reason::Quiet, 5));
        let wanted = order(&l, &tracks);
        let before: Vec<String> = ["a", "b", "c"].map(String::from).to_vec();
        let names = |v: Vec<String>| v.join("");
        assert_eq!(names(stable_order(&before, &wanted, false)), "cabd");
        // Frozen: the order seen stays, the new session "d" goes last.
        assert_eq!(names(stable_order(&before, &wanted, true)), "abcd");
        // A session that is gone drops out of a frozen list.
        let fewer = [&l[0], &l[2]];
        assert_eq!(names(stable_order(&before, &fewer, true)), "ac");
    }

    #[test]
    fn acknowledging_clears_and_waits_for_new_output() {
        let c = Config::default();
        let t = poll(None, &seen(NOW, false, "bash"), NOW);
        let mut t = poll(Some(t), &seen(NOW + 1, false, "bash"), NOW + 2);
        t = poll(Some(t), &seen(NOW + 1, false, "bash"), NOW + 20);
        assert_eq!(reason(&t), Some(Reason::Quiet));
        acknowledge(&mut t);
        assert_eq!(t.attention, None);
        let t = step(
            Some(t),
            &seen(NOW + 1, false, "bash"),
            false,
            NOW + 90,
            &c,
            String::new,
        );
        assert_eq!(
            t.attention, None,
            "same old output: nothing new to wait for"
        );
    }

    fn waits(tracks: &mut HashMap<String, Track>, name: &str, reason: Reason, since: u64) {
        // Into the track it has, so what it remembers (what was announced) stays.
        tracks.entry(name.to_string()).or_default().attention = Some(Attention { reason, since });
    }

    #[test]
    fn a_wait_is_announced_once_and_only_from_the_background() {
        let mut tracks = HashMap::new();
        waits(&mut tracks, "a", Reason::Bell, 5);
        // The window is in front: the list shows it. Not announced now, nor later when it goes behind.
        assert!(notifications(&mut tracks, true).is_empty());
        assert!(notifications(&mut tracks, false).is_empty());
        // A new wait while behind: announced, once.
        waits(&mut tracks, "b", Reason::Quiet, 9);
        assert_eq!(
            notifications(&mut tracks, false),
            [("b".to_string(), Reason::Quiet)]
        );
        assert!(notifications(&mut tracks, false).is_empty());
        // It was looked at and waits again: announced again.
        acknowledge(tracks.get_mut("b").unwrap());
        assert!(notifications(&mut tracks, false).is_empty());
        waits(&mut tracks, "b", Reason::Quiet, 99);
        assert_eq!(notifications(&mut tracks, false).len(), 1);
    }

    #[test]
    fn a_stronger_reason_is_announced_again() {
        let mut tracks = HashMap::new();
        waits(&mut tracks, "a", Reason::Quiet, 5);
        assert_eq!(notifications(&mut tracks, false).len(), 1);
        waits(&mut tracks, "a", Reason::Asking, 5);
        assert_eq!(
            notifications(&mut tracks, false),
            [("a".to_string(), Reason::Asking)]
        );
        // A weaker one after it, or the same, is not news.
        waits(&mut tracks, "a", Reason::Bell, 5);
        assert!(notifications(&mut tracks, false).is_empty());
    }

    #[test]
    fn several_announcements_come_most_urgent_first() {
        let mut tracks = HashMap::new();
        waits(&mut tracks, "x", Reason::Quiet, 1);
        waits(&mut tracks, "y", Reason::Asking, 9);
        waits(&mut tracks, "z", Reason::Asking, 3);
        let names: Vec<_> = notifications(&mut tracks, false)
            .into_iter()
            .map(|(n, _)| n)
            .collect();
        assert_eq!(names, ["z", "y", "x"]);
    }

    #[test]
    fn the_list_puts_what_waits_first_by_urgency_then_age() {
        let l = vec![
            session("a"),
            session("b"),
            session("c"),
            session("d"),
            session("e"),
        ];
        let mut tracks = HashMap::new();
        tracks.insert("c".to_string(), flagged(Reason::Quiet, 5));
        tracks.insert("d".to_string(), flagged(Reason::Asking, 50));
        tracks.insert("e".to_string(), flagged(Reason::Quiet, 1));
        let names: Vec<_> = order(&l, &tracks).iter().map(|s| s.name.as_str()).collect();
        // Asking first; the two Quiet by age (older first); then the rest as they were.
        assert_eq!(names, ["d", "e", "c", "a", "b"]);
        assert_eq!(count(&tracks), 3);
        assert_eq!(order(&l, &HashMap::new()).len(), 5);
    }
}
