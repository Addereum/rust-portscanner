// src/tui.rs

// If you're debugging this, welcome to the funhouse.
// WARNING: This TUI is a feral animal.
// Spawns a logging thread that vandalizes the UI, leaks on disconnect, and
// bricks your terminal if a butterfly sneezes.
// TODO: use a proper app loop, draw from one place, add a drop guard, and stop busy-spinning on a dead channel.
// Replace println! with ratatui widgets, handle Resize, add a graceful shutdown, and for the love of kernels, use an enum for format.

use crossterm::{
    cursor,
    event::{self, Event, KeyCode, KeyEventKind},
    execute,
    terminal::{EnterAlternateScreen, LeaveAlternateScreen, disable_raw_mode, enable_raw_mode},
};
use ratatui::{
    Terminal,
    backend::CrosstermBackend,
    layout::{Constraint, Direction, Layout},
    style::{Color, Style},
    text::Text,
    widgets::{Block, Borders, List, ListItem, Paragraph},
};
use std::io;
use std::sync::Once;
use std::sync::mpsc::{self, Receiver, Sender};
use std::thread;

static PANIC_HOOK_INIT: Once = Once::new();

/// Restores terminal state (disables raw mode, leaves alternate screen, shows cursor).
/// Idempotent and best-effort so it can safely run in both the panic hook and `Drop`.
fn restore_terminal() {
    // Intentionally ignore I/O errors during terminal teardown (e.g. if stdout is already closed
    // or terminal was never fully initialized).
    let _ = disable_raw_mode();
    let _ = execute!(io::stdout(), LeaveAlternateScreen, cursor::Show);
}

fn install_panic_hook() {
    PANIC_HOOK_INIT.call_once(|| {
        let original_hook = std::panic::take_hook();
        std::panic::set_hook(Box::new(move |panic_info| {
            restore_terminal();
            original_hook(panic_info);
        }));
    });
}

/// RAII guard that ensures the terminal is always restored when the TUI exits or unwinds.
struct TerminalGuard {
    terminal: Terminal<CrosstermBackend<io::Stdout>>,
}

impl TerminalGuard {
    fn new() -> io::Result<Self> {
        install_panic_hook();
        enable_raw_mode()?;
        let mut stdout = io::stdout();
        if let Err(err) = execute!(stdout, EnterAlternateScreen) {
            let _ = disable_raw_mode();
            return Err(err);
        }
        let backend = CrosstermBackend::new(stdout);
        match Terminal::new(backend) {
            Ok(terminal) => Ok(Self { terminal }),
            Err(err) => {
                restore_terminal();
                Err(err)
            }
        }
    }
}

impl Drop for TerminalGuard {
    fn drop(&mut self) {
        restore_terminal();
    }
}

pub fn start_tui() -> io::Result<(String, String, &'static str, Sender<String>)> {
    let mut guard = TerminalGuard::new()?;

    let mut target = String::from("google.com");
    let mut ports = String::from("80,443");
    let export_formats = ["txt", "html", "zip"];
    let mut selected_format = 0usize;
    let mut input_mode = 0usize;

    let (tx, rx): (Sender<String>, Receiver<String>) = mpsc::channel();

    // logging thread prints messages that come from scan thread
    thread::spawn(move || {
        while let Ok(line) = rx.recv() {
            println!("{}", line);
        }
    });

    loop {
        guard.terminal.draw(|f| {
            let size = f.area();
            let chunks = Layout::default()
                .direction(Direction::Vertical)
                .margin(2)
                .constraints([
                    Constraint::Length(3),
                    Constraint::Length(3),
                    Constraint::Length(5),
                    Constraint::Length(1),
                    Constraint::Min(1),
                ])
                .split(size);

            let target_input = Paragraph::new(Text::from(target.as_str()))
                .style(if input_mode == 0 {
                    Style::default().fg(Color::Yellow)
                } else {
                    Style::default()
                })
                .block(Block::default().borders(Borders::ALL).title("Zielhost"));

            let ports_input = Paragraph::new(Text::from(ports.as_str()))
                .style(if input_mode == 1 {
                    Style::default().fg(Color::Yellow)
                } else {
                    Style::default()
                })
                .block(Block::default().borders(Borders::ALL).title("Ports"));

            let export_items: Vec<ListItem> = export_formats
                .iter()
                .enumerate()
                .map(|(i, fmt)| {
                    let prefix = if i == selected_format { "[x] " } else { "[ ] " };
                    ListItem::new(prefix.to_string() + fmt)
                })
                .collect();

            let export_list = List::new(export_items)
                .block(Block::default().borders(Borders::ALL).title("Exportformat"));

            let button = Paragraph::new(Text::from(
                "Drücke ENTER zum Starten oder ESC zum Abbrechen",
            ))
            .style(Style::default().fg(Color::Blue));

            f.render_widget(target_input, chunks[0]);
            f.render_widget(ports_input, chunks[1]);
            f.render_widget(export_list, chunks[2]);
            f.render_widget(button, chunks[3]);
        })?;

        if event::poll(std::time::Duration::from_millis(200))?
            && let Event::Key(key) = event::read()?
        {
            // Only react on Press (and optionally Repeat).
            match key.kind {
                KeyEventKind::Press | KeyEventKind::Repeat => match key.code {
                    KeyCode::Esc => {
                        return Err(io::Error::other("Abgebrochen"));
                    }
                    KeyCode::Tab => {
                        input_mode = (input_mode + 1) % 2;
                    }
                    KeyCode::Up => {
                        selected_format = selected_format.saturating_sub(1);
                    }
                    KeyCode::Down => {
                        if selected_format < export_formats.len() - 1 {
                            selected_format += 1;
                        }
                    }
                    KeyCode::Enter => {
                        return Ok((
                            target.clone(),
                            ports.clone(),
                            export_formats[selected_format],
                            tx,
                        ));
                    }
                    KeyCode::Char(c) => match input_mode {
                        0 => target.push(c),
                        1 => ports.push(c),
                        _ => {}
                    },
                    KeyCode::Backspace => match input_mode {
                        0 => {
                            target.pop();
                        }
                        1 => {
                            ports.pop();
                        }
                        _ => {}
                    },
                    _ => {}
                },
                _ => {} // ignore Release and other kinds
            }
        }
    }
}
