// src/tui.rs
use crate::{cli, io_utils, scan, utils};
use anyhow::Result;
use crossterm::{
    cursor,
    event::{Event, EventStream, KeyCode, KeyEventKind, KeyModifiers},
    execute,
    terminal::{EnterAlternateScreen, LeaveAlternateScreen, disable_raw_mode, enable_raw_mode},
};
use futures::StreamExt;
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
use tokio::sync::mpsc;
use tokio::task::JoinHandle;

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

enum ScanUpdate {
    Done(Result<(), String>),
}

pub async fn run_tui(
    initial_target: String,
    initial_ports: String,
    timeout_ms: u64,
    concurrency: usize,
) -> Result<()> {
    let mut guard = TerminalGuard::new()?;

    let mut target = initial_target;
    let mut ports = initial_ports;
    let export_formats = ["txt", "html", "zip"];
    let mut selected_format = 0usize;
    let mut input_mode = 0usize;

    let mut logs: Vec<String> = vec![
        "Bereit. Ziel und Ports eingeben, dann ENTER drücken.".to_string(),
    ];
    let mut scanning = false;
    let mut scan_task: Option<JoinHandle<()>> = None;

    let (log_tx, mut log_rx) = mpsc::unbounded_channel::<String>();
    let (done_tx, mut done_rx) = mpsc::unbounded_channel::<ScanUpdate>();
    let mut events = EventStream::new();

    loop {
        guard.terminal.draw(|f| {
            let size = f.area();
            let chunks = Layout::default()
                .direction(Direction::Vertical)
                .margin(1)
                .constraints([
                    Constraint::Length(3),
                    Constraint::Length(3),
                    Constraint::Length(5),
                    Constraint::Length(1),
                    Constraint::Min(5),
                ])
                .split(size);

            let target_input = Paragraph::new(Text::from(target.as_str()))
                .style(if input_mode == 0 && !scanning {
                    Style::default().fg(Color::Yellow)
                } else {
                    Style::default()
                })
                .block(Block::default().borders(Borders::ALL).title("Zielhost / CIDR"));

            let ports_input = Paragraph::new(Text::from(ports.as_str()))
                .style(if input_mode == 1 && !scanning {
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

            let status_text = if scanning {
                "Scan läuft... Drücke ESC oder Ctrl+C zum Abbrechen"
            } else {
                "TAB: Feld wechseln | ↑/↓: Format | ENTER: Scan starten | ESC: Beenden"
            };
            let button = Paragraph::new(Text::from(status_text))
                .style(Style::default().fg(Color::Blue));

            // Show the most recent log lines that fit in the log pane.
            let visible_height = chunks[4].height.saturating_sub(2) as usize;
            let start_idx = logs.len().saturating_sub(visible_height);
            let log_items: Vec<ListItem> = logs[start_idx..]
                .iter()
                .map(|line| ListItem::new(line.as_str()))
                .collect();
            let log_widget = List::new(log_items)
                .block(Block::default().borders(Borders::ALL).title("Scan-Log"));

            f.render_widget(target_input, chunks[0]);
            f.render_widget(ports_input, chunks[1]);
            f.render_widget(export_list, chunks[2]);
            f.render_widget(button, chunks[3]);
            f.render_widget(log_widget, chunks[4]);
        })?;

        tokio::select! {
            maybe_log = log_rx.recv() => {
                if let Some(line) = maybe_log {
                    logs.push(line);
                }
            }
            maybe_done = done_rx.recv() => {
                if let Some(ScanUpdate::Done(res)) = maybe_done {
                    scanning = false;
                    scan_task = None;
                    match res {
                        Ok(()) => logs.push("Scan und Export abgeschlossen.".to_string()),
                        Err(e) => logs.push(format!("Fehler: {}", e)),
                    }
                }
            }
            maybe_event = events.next() => {
                let Some(event_res) = maybe_event else {
                    break;
                };
                match event_res? {
                    Event::Key(key) if matches!(key.kind, KeyEventKind::Press | KeyEventKind::Repeat) => {
                        if key.code == KeyCode::Esc
                            || (key.code == KeyCode::Char('c')
                                && key.modifiers.contains(KeyModifiers::CONTROL))
                        {
                            if let Some(handle) = scan_task.take() {
                                handle.abort();
                            }
                            break;
                        }

                        if scanning {
                            continue;
                        }

                        match key.code {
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
                                let targets = match cli::expand_targets(&target, 1024) {
                                    Ok(t) => t,
                                    Err(e) => {
                                        logs.push(format!("Ungültiges Ziel: {}", e));
                                        continue;
                                    }
                                };
                                let ports_vec = match utils::parse_ports(&ports) {
                                    Ok(p) => p,
                                    Err(e) => {
                                        logs.push(format!("Ungültige Ports: {}", e));
                                        continue;
                                    }
                                };
                                let format = match export_formats[selected_format] {
                                    "html" => cli::Format::Html,
                                    "zip" => cli::Format::Zip,
                                    _ => cli::Format::Txt,
                                };

                                logs.clear();
                                logs.push(format!(
                                    "Starte Scan für {} Ziel(e), {} Port(s)...",
                                    targets.len(),
                                    ports_vec.len()
                                ));
                                scanning = true;

                                let tx = log_tx.clone();
                                let done = done_tx.clone();
                                scan_task = Some(tokio::spawn(async move {
                                    let res = async {
                                        let results = scan::run_scan_async(
                                            &targets,
                                            &ports_vec,
                                            timeout_ms,
                                            concurrency,
                                            Some(tx),
                                        )
                                        .await?;
                                        io_utils::export_results(&results, format).await?;
                                        Ok::<(), anyhow::Error>(())
                                    }
                                    .await
                                    .map_err(|e| e.to_string());
                                    // Receiver may be dropped if user exited the TUI while scan was running.
                                    let _ = done.send(ScanUpdate::Done(res));
                                }));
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
                        }
                    }
                    Event::Resize(_, _) => {
                        // Next loop iteration redraws with the updated terminal area.
                    }
                    _ => {}
                }
            }
        }
    }

    Ok(())
}
