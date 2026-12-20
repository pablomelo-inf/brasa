//! What the window shows, with no drawing in it: filter, selection, counts, how old the last save is.

use crate::tmux::Session;

/// Whether S's name or folder contains FILTER_LOWER, as plain text and in any case (the filter already in
/// lower case; an empty one matches all).
pub fn matches(s: &Session, filter_lower: &str) -> bool {
    filter_lower.is_empty()
        || s.name.to_lowercase().contains(filter_lower)
        || s.path.to_lowercase().contains(filter_lower)
}

/// Which sessions the list shows by state: all, or those in use, free, or waiting for the user. The counts in
/// the top bar pick one; it adds to the text filter.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Show {
    #[default]
    All,
    InUse,
    Free,
    Attention,
}

impl Show {
    /// Whether S is in this state. WAITING: the session waits for the user (the session does not tell).
    pub fn includes(self, s: &Session, waiting: bool) -> bool {
        match self {
            Show::All => true,
            Show::InUse => s.attached(),
            Show::Free => !s.attached() && !s.loose,
            Show::Attention => waiting,
        }
    }

    /// The state after a click on CLICKED: that one, or all again when it already was.
    pub fn toggled(self, clicked: Show) -> Show {
        if self == clicked { Show::All } else { clicked }
    }
}

/// The selected name if it is still shown, else the first shown, else none.
pub fn keep_selection(shown: &[&Session], selected: Option<&str>) -> Option<String> {
    match selected {
        Some(name) if shown.iter().any(|s| s.name == name) => Some(name.to_string()),
        _ => shown.first().map(|s| s.name.clone()),
    }
}

/// The name STEP rows away from the selection, stopping at the first and last row.
pub fn move_selection(shown: &[&Session], selected: Option<&str>, step: isize) -> Option<String> {
    let last = shown.len().checked_sub(1)?;
    let at = shown
        .iter()
        .position(|s| Some(s.name.as_str()) == selected)
        .unwrap_or(0);
    let to = at.saturating_add_signed(step).min(last);
    Some(shown[to].name.clone())
}

#[derive(Debug, PartialEq, Eq)]
pub struct Counts {
    pub total: usize,
    pub live: usize,
    pub free: usize,
}

pub fn counts(sessions: &[Session]) -> Counts {
    let total = sessions.iter().filter(|s| !s.loose).count();
    let live = sessions.iter().filter(|s| s.attached()).count();
    Counts {
        total,
        live,
        free: total - live,
    }
}

/// How long ago the last save was: relative, so it needs no time zone.
#[derive(Debug, PartialEq, Eq)]
pub enum Age {
    JustNow,
    Minutes(u64),
    Hours(u64),
    Days(u64),
}

/// SAVED and NOW in seconds since 1970. A save "in the future" (clock changed) counts as just now.
pub fn age(saved: u64, now: u64) -> Age {
    match now.saturating_sub(saved) {
        s if s < 60 => Age::JustNow,
        s if s < 3600 => Age::Minutes(s / 60),
        s if s < 86400 => Age::Hours(s / 3600),
        s => Age::Days(s / 86400),
    }
}

/// Where QUERY appears in TEXT (byte ranges), as plain text, in any case, without overlaps.
pub fn find(text: &str, query: &str) -> Vec<std::ops::Range<usize>> {
    // Compared a character at a time, folded to lower case: byte lengths may differ between cases.
    let fold = |c: char| c.to_lowercase().next().unwrap_or(c);
    let query: Vec<char> = query.chars().map(fold).collect();
    let chars: Vec<(usize, char)> = text.char_indices().collect();
    let mut found = Vec::new();
    let mut i = 0;
    while !query.is_empty() && i + query.len() <= chars.len() {
        let here = &chars[i..i + query.len()];
        if here.iter().zip(&query).all(|((_, c), q)| fold(*c) == *q) {
            let end = chars.get(i + query.len()).map_or(text.len(), |(b, _)| *b);
            found.push(here[0].0..end);
            i += query.len();
        } else {
            i += 1;
        }
    }
    found
}

/// The match STEP places from AT among COUNT, going round at both ends.
pub fn cycle(at: usize, count: usize, step: isize) -> usize {
    if count == 0 {
        return 0;
    }
    (at as isize + step).rem_euclid(count as isize) as usize
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Sessions whose name or folder contains FILTER.
    fn filter<'a>(sessions: &'a [Session], filter: &str) -> Vec<&'a Session> {
        let f = filter.to_lowercase();
        sessions.iter().filter(|s| matches(s, &f)).collect()
    }

    fn s(name: &str, path: &str, attached: bool) -> Session {
        Session {
            name: name.into(),
            windows: 1,
            clients: attached as u32,
            window: "bash".into(),
            path: path.into(),
            loose: false,
        }
    }

    #[test]
    fn a_state_narrows_the_list_to_the_sessions_in_it() {
        let in_use = s("api", "~/work/api", true);
        let free = s("book", "~/projects/book", false);
        // "waiting" says whether the session waits for the user, which the session itself does not tell.
        assert!(Show::All.includes(&in_use, false) && Show::All.includes(&free, true));
        assert!(Show::InUse.includes(&in_use, false) && !Show::InUse.includes(&free, false));
        assert!(Show::Free.includes(&free, false) && !Show::Free.includes(&in_use, false));
        assert!(Show::Attention.includes(&free, true) && Show::Attention.includes(&in_use, true));
        assert!(
            !Show::Attention.includes(&in_use, false) && !Show::Attention.includes(&free, false)
        );
    }

    #[test]
    fn clicking_a_count_picks_its_state_and_clicking_it_again_goes_back_to_all() {
        assert_eq!(Show::All.toggled(Show::Free), Show::Free);
        assert_eq!(Show::Free.toggled(Show::Free), Show::All);
        assert_eq!(
            Show::Free.toggled(Show::InUse),
            Show::InUse,
            "another count replaces it"
        );
        assert_eq!(Show::default(), Show::All);
    }

    fn list() -> Vec<Session> {
        vec![
            s("api", "~/work/api", true),
            s("book", "~/projects/book", false),
            s("notes", "~", false),
        ]
    }

    fn names(v: &[&Session]) -> Vec<String> {
        v.iter().map(|s| s.name.clone()).collect()
    }

    #[test]
    fn filter_matches_name_or_folder_in_any_case() {
        let l = list();
        assert_eq!(names(&filter(&l, "")), ["api", "book", "notes"]);
        assert_eq!(names(&filter(&l, "BO")), ["book"]);
        assert_eq!(names(&filter(&l, "work")), ["api"]);
        assert!(filter(&l, "zzz").is_empty());
    }

    #[test]
    fn filter_is_plain_text() {
        let l = vec![
            s("a.b", "~", false),
            s("axb", "~", false),
            s("(x", "~", false),
        ];
        assert_eq!(names(&filter(&l, ".")), ["a.b"]);
        assert_eq!(names(&filter(&l, "(")), ["(x"]);
    }

    #[test]
    fn selection_stays_or_moves_to_the_first() {
        let l = list();
        let shown = filter(&l, "");
        assert_eq!(
            keep_selection(&shown, Some("book")).as_deref(),
            Some("book")
        );
        assert_eq!(keep_selection(&shown, Some("gone")).as_deref(), Some("api"));
        assert_eq!(keep_selection(&shown, None).as_deref(), Some("api"));
        assert_eq!(keep_selection(&[], Some("book")), None);
    }

    #[test]
    fn moving_stops_at_both_ends() {
        let l = list();
        let shown = filter(&l, "");
        assert_eq!(
            move_selection(&shown, Some("api"), 1).as_deref(),
            Some("book")
        );
        assert_eq!(
            move_selection(&shown, Some("notes"), 1).as_deref(),
            Some("notes")
        );
        assert_eq!(
            move_selection(&shown, Some("api"), -1).as_deref(),
            Some("api")
        );
        assert_eq!(
            move_selection(&shown, Some("book"), isize::MAX).as_deref(),
            Some("notes")
        );
        assert_eq!(
            move_selection(&shown, Some("book"), isize::MIN).as_deref(),
            Some("api")
        );
        assert_eq!(
            move_selection(&shown, Some("gone"), 1).as_deref(),
            Some("book")
        );
        assert_eq!(move_selection(&[], Some("x"), 1), None);
    }

    #[test]
    fn counts_in_use_and_free() {
        assert_eq!(
            counts(&list()),
            Counts {
                total: 3,
                live: 1,
                free: 2
            }
        );
        assert_eq!(
            counts(&[]),
            Counts {
                total: 0,
                live: 0,
                free: 0
            }
        );
    }

    #[test]
    fn find_is_plain_text_in_any_case() {
        assert_eq!(find("Screen of API", "api"), vec![10..13]);
        assert_eq!(find("a.b axb", "."), vec![1..2]);
        assert_eq!(find("aaaa", "aa"), [0..2, 2..4]);
        assert!(find("abc", "").is_empty());
        assert!(find("abc", "zz").is_empty());
        // Byte ranges that land on character boundaries, whatever the accents.
        assert_eq!(find("ação Ação", "AÇÃO"), [0..6, 7..13]);
    }

    #[test]
    fn cycle_goes_round() {
        assert_eq!(cycle(0, 3, 1), 1);
        assert_eq!(cycle(2, 3, 1), 0);
        assert_eq!(cycle(0, 3, -1), 2);
        assert_eq!(cycle(5, 0, 1), 0);
    }

    #[test]
    fn age_of_the_last_save() {
        let now = 1_000_000;
        assert_eq!(age(now - 30, now), Age::JustNow);
        assert_eq!(age(now - 60, now), Age::Minutes(1));
        assert_eq!(age(now - 59 * 60, now), Age::Minutes(59));
        assert_eq!(age(now - 3600, now), Age::Hours(1));
        assert_eq!(age(now - 23 * 3600, now), Age::Hours(23));
        assert_eq!(age(now - 2 * 86400, now), Age::Days(2));
        assert_eq!(age(now + 50, now), Age::JustNow);
    }
}
