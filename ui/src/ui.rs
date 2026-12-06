//! Draws the screen: header, session list, preview, status line and the key bar.

use ratatui::Frame;
use ratatui::layout::{Constraint, Layout, Rect};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Borders, List, ListItem, ListState, Paragraph};

use crate::app::{App, Mode, Prompt};

// Brand colors: carvão, brasa, faísca, cinza.
const EMBER: Color = Color::Rgb(0xf7, 0x67, 0x07);
const SPARK: Color = Color::Rgb(0xfa, 0xb0, 0x05);
const ASH: Color = Color::Rgb(0xd6, 0xd7, 0xdc);
const MUTED: Color = Color::Rgb(0x8b, 0x8e, 0x98);
const GREEN: Color = Color::Rgb(0x7e, 0xc9, 0x8f);
const SELECTED: Color = Color::Rgb(0x2a, 0x34, 0x45);
const BORDER: Color = Color::Rgb(0x33, 0x35, 0x3d);

const KEYS: [(&str, &str); 9] = [
    ("Enter", "attach"),
    ("n", "new"),
    ("r", "rename"),
    ("d", "detach"),
    ("x", "kill"),
    ("o", "open in tab"),
    ("s", "save"),
    ("/", "filter"),
    ("q", "quit"),
];

pub fn draw(f: &mut Frame, app: &App) {
    let [header, body, status, keys] = Layout::vertical([
        Constraint::Length(1),
        Constraint::Min(3),
        Constraint::Length(1),
        Constraint::Length(1),
    ])
    .areas(f.area());
    draw_header(f, header, app);
    let [left, right] =
        Layout::horizontal([Constraint::Percentage(42), Constraint::Percentage(58)]).areas(body);
    draw_list(f, left, app);
    draw_preview(f, right, app);
    draw_status(f, status, app);
    draw_keys(f, keys);
}

fn draw_header(f: &mut Frame, area: Rect, app: &App) {
    let total = app.sessions.len();
    let in_use = app.sessions.iter().filter(|s| s.attached).count();
    let line = Line::from(vec![
        Span::styled(
            " brasa ui ",
            Style::new().fg(EMBER).add_modifier(Modifier::BOLD),
        ),
        Span::styled(
            format!("v{} ", env!("CARGO_PKG_VERSION")),
            Style::new().fg(MUTED),
        ),
        Span::styled(format!("· {total} session(s) · "), Style::new().fg(MUTED)),
        Span::styled(format!("{in_use} in use"), Style::new().fg(GREEN)),
        Span::styled(
            format!(" · {} free", total - in_use),
            Style::new().fg(MUTED),
        ),
    ]);
    f.render_widget(Paragraph::new(line), area);
}

fn draw_list(f: &mut Frame, area: Rect, app: &App) {
    let title = if app.filter.is_empty() && app.mode != Mode::Filter {
        " Sessions ".to_string()
    } else {
        format!(" Sessions · filter: {} ", app.filter)
    };
    let block = Block::new()
        .borders(Borders::ALL)
        .border_style(Style::new().fg(BORDER))
        .title(Span::styled(title, Style::new().fg(ASH)));
    let visible = app.visible();
    if visible.is_empty() {
        let msg = if app.sessions.is_empty() {
            "No sessions. Press n to create one."
        } else {
            "No session matches the filter."
        };
        f.render_widget(
            Paragraph::new(Span::styled(msg, Style::new().fg(MUTED))).block(block),
            area,
        );
        return;
    }
    let width = area.width.saturating_sub(4) as usize;
    let items: Vec<ListItem> = visible
        .iter()
        .map(|s| {
            let (dot, state, color) = if s.attached {
                ("●", "in use", GREEN)
            } else {
                ("○", "free", MUTED)
            };
            let tail = format!("{state:>6} {:>3}w", s.windows);
            let name_w = width.saturating_sub(2 + tail.chars().count() + 1);
            let path_color = if s.path == "~" { SPARK } else { MUTED };
            ListItem::new(vec![
                Line::from(vec![
                    Span::styled(format!("{dot} "), Style::new().fg(color)),
                    Span::styled(
                        format!("{:<name_w$}", fit(&s.name, name_w)),
                        Style::new().fg(ASH).add_modifier(Modifier::BOLD),
                    ),
                    Span::raw(" "),
                    Span::styled(tail, Style::new().fg(color)),
                ]),
                Line::from(Span::styled(
                    format!("  {}", fit(&s.path, width.saturating_sub(2))),
                    Style::new().fg(path_color),
                )),
            ])
        })
        .collect();
    let list = List::new(items)
        .block(block)
        .highlight_style(Style::new().bg(SELECTED))
        .highlight_symbol(Span::styled("▌", Style::new().fg(EMBER)));
    let mut state = ListState::default().with_selected(Some(app.selected));
    f.render_stateful_widget(list, area, &mut state);
}

fn draw_preview(f: &mut Frame, area: Rect, app: &App) {
    let title = match app.current() {
        Some(s) => format!(" Preview · {} · window: {} ", s.name, s.window),
        None => " Preview ".to_string(),
    };
    let block = Block::new()
        .borders(Borders::ALL)
        .border_style(Style::new().fg(BORDER))
        .title(Span::styled(title, Style::new().fg(ASH)));
    // The bottom of the pane is where the action is: show its last lines.
    let inner = area.height.saturating_sub(2) as usize;
    let lines: Vec<&str> = app.preview.lines().collect();
    let start = lines.len().saturating_sub(inner);
    let text: Vec<Line> = lines[start..].iter().map(|l| Line::from(*l)).collect();
    f.render_widget(
        Paragraph::new(text)
            .style(Style::new().fg(ASH))
            .block(block),
        area,
    );
}

fn draw_status(f: &mut Frame, area: Rect, app: &App) {
    let line = match &app.mode {
        Mode::Input { prompt, buf } => {
            let label = match prompt {
                Prompt::NewName => "New session name: ".to_string(),
                Prompt::NewDir { name } => format!("Folder for '{name}': "),
                Prompt::Rename { old } => format!("Rename '{old}' to: "),
            };
            Line::from(vec![
                Span::styled(format!(" {label}"), Style::new().fg(SPARK)),
                Span::styled(format!("{buf}▏"), Style::new().fg(ASH)),
                Span::styled("   Enter confirm · Esc cancel", Style::new().fg(MUTED)),
            ])
        }
        Mode::ConfirmKill(name) => Line::from(Span::styled(
            format!(
                " Kill '{name}'? Whatever runs in it is lost. y/x confirm, any other key cancels."
            ),
            Style::new().fg(EMBER).add_modifier(Modifier::BOLD),
        )),
        Mode::Filter => Line::from(vec![
            Span::styled(" Filter: ", Style::new().fg(SPARK)),
            Span::styled(format!("{}▏", app.filter), Style::new().fg(ASH)),
            Span::styled("   Enter keep · Esc clear", Style::new().fg(MUTED)),
        ]),
        Mode::Normal => Line::from(Span::styled(
            format!(" {}", app.status),
            Style::new().fg(SPARK),
        )),
    };
    f.render_widget(Paragraph::new(line), area);
}

fn draw_keys(f: &mut Frame, area: Rect) {
    let mut spans = vec![Span::raw(" ")];
    for (key, label) in KEYS {
        spans.push(Span::styled(
            format!(" {key} "),
            Style::new()
                .fg(Color::Black)
                .bg(SPARK)
                .add_modifier(Modifier::BOLD),
        ));
        spans.push(Span::styled(format!(" {label}  "), Style::new().fg(ASH)));
    }
    f.render_widget(Paragraph::new(Line::from(spans)), area);
}

/// Cuts to `width` characters, with "…" when it had to cut.
fn fit(s: &str, width: usize) -> String {
    if s.chars().count() <= width {
        return s.to_string();
    }
    let mut out: String = s.chars().take(width.saturating_sub(1)).collect();
    out.push('…');
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tmux::Session;
    use ratatui::Terminal;
    use ratatui::backend::TestBackend;

    fn screen(app: &App) -> String {
        let mut t = Terminal::new(TestBackend::new(110, 16)).unwrap();
        t.draw(|f| draw(f, app)).unwrap();
        let buf = t.backend().buffer();
        (0..buf.area.height)
            .map(|y| {
                (0..buf.area.width)
                    .map(|x| buf[(x, y)].symbol())
                    .collect::<String>()
            })
            .collect::<Vec<_>>()
            .join("\n")
    }

    #[test]
    fn shows_sessions_preview_and_keys() {
        let mut app = App::new("/w".into());
        app.set_sessions(vec![
            Session {
                name: "livro".into(),
                windows: 3,
                attached: true,
                window: "claude".into(),
                path: "~/projects/livro".into(),
            },
            Session {
                name: "api".into(),
                windows: 1,
                attached: false,
                window: "server".into(),
                path: "~".into(),
            },
        ]);
        app.preview = "$ make test\n43 tests, 0 failures".into();
        let s = screen(&app);
        assert!(s.contains("2 session(s)"), "{s}");
        assert!(s.contains("1 in use"), "{s}");
        assert!(s.contains("livro") && s.contains("~/projects/livro"), "{s}");
        assert!(s.contains("Preview · livro · window: claude"), "{s}");
        assert!(s.contains("43 tests, 0 failures"), "{s}");
        assert!(s.contains("Enter") && s.contains("quit"), "{s}");
    }

    #[test]
    fn empty_and_kill_prompt() {
        let mut app = App::new("/w".into());
        assert!(screen(&app).contains("No sessions. Press n to create one."));
        app.mode = Mode::ConfirmKill("api".into());
        assert!(screen(&app).contains("Kill 'api'?"));
    }

    #[test]
    fn fit_cuts_long_text() {
        assert_eq!(fit("abcdef", 4), "abc…");
        assert_eq!(fit("abc", 4), "abc");
    }
}
