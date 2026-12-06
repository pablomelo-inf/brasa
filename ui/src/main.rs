//! brasa-ui: terminal interface to manage tmux sessions. Reads the sessions from tmux and runs every
//! action through the `tm` engine (bin/tm), so the command line and the interface never disagree.

mod app;
mod tmux;
mod ui;

use std::io;
use std::os::unix::process::CommandExt;
use std::process::Command;
use std::time::{Duration, Instant};

use ratatui::DefaultTerminal;
use ratatui::crossterm::event::{self, Event, KeyEventKind};

use app::{Action, App};

/// How often the list and the preview are read again without a key press.
const REFRESH: Duration = Duration::from_secs(1);

fn main() -> io::Result<()> {
    if let Some(arg) = std::env::args().nth(1) {
        match arg.as_str() {
            "--version" | "-V" => println!("brasa-ui {}", env!("CARGO_PKG_VERSION")),
            _ => println!("Usage: brasa-ui   (keys are listed at the bottom of the screen)"),
        }
        return Ok(());
    }
    let cwd = std::env::current_dir()
        .map(|p| p.display().to_string())
        .unwrap_or_default();
    let mut terminal = ratatui::try_init()?;
    let result = run(&mut terminal, App::new(cwd));
    ratatui::restore();
    match result? {
        // exec: the shell gets tmux back directly, as with "tm attach". Only returns on failure.
        Some(name) => Err(Command::new(tmux::engine()).args(["attach", &name]).exec()),
        None => Ok(()),
    }
}

/// Returns the session to attach to, if any.
fn run(terminal: &mut DefaultTerminal, mut app: App) -> io::Result<Option<String>> {
    let mut last = Instant::now() - REFRESH;
    let mut shown: Option<String> = None;
    app.status = "Ready. Arrows or j/k to move, Enter to attach.".into();
    loop {
        if last.elapsed() >= REFRESH {
            app.set_sessions(tmux::list());
            last = Instant::now();
            shown = None; // reread the preview too
        }
        let current = app.current().map(|s| s.name.clone());
        if current != shown {
            app.preview = current.as_deref().map(tmux::preview).unwrap_or_default();
            shown = current;
        }
        terminal.draw(|f| ui::draw(f, &app))?;

        if !event::poll(Duration::from_millis(200))? {
            continue;
        }
        let Event::Key(key) = event::read()? else {
            continue;
        };
        if key.kind != KeyEventKind::Press {
            continue;
        }
        match app.on_key(key) {
            Action::None => {}
            Action::Quit => return Ok(None),
            Action::Attach(name) => return Ok(Some(name)),
            Action::Run(args) => {
                app.status = match tmux::run_tm(&args) {
                    Ok(msg) if msg.is_empty() => format!("Done: tm {}", args.join(" ")),
                    Ok(msg) => msg,
                    Err(msg) => format!("Failed: {msg}"),
                };
                last = Instant::now() - REFRESH; // reload now
            }
        }
    }
}
