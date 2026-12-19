// src/tui.rs
use crate::{
    cli::{self, ExportFormat},
    io_utils, scan, utils,
};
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
use std::path::PathBuf;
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

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum InputField {
    Target,
    Ports,
}

impl InputField {
    fn toggle(self) -> Self {
        match self {
            InputField::Target => InputField::Ports,
            InputField::Ports => InputField::Target,
        }
    }
}

enum ScanUpdate {
    Done(Result<PathBuf, String>),
}

pub async fn run_tui(
    initial_target: String,
    initial_ports: String,
    initial_format: ExportFormat,
    timeout_ms: u64,
    concurrency: usize,
    output: Option<PathBuf>,
    output_dir: Option<PathBuf>,
) -> Result<()> {
    let mut guard = TerminalGuard::new()?;

    let mut target = initial_target;
    let mut ports = initial_ports;
    let mut selected_format = initial_format;
    let mut active_field = InputField::Target;

    let mut logs: Vec<String> =
        vec!["Bereit. Ziel und Ports eingeben, dann ENTER drücken.".to_string()];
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
                .style(if active_field == InputField::Target && !scanning {
                    Style::default().fg(Color::Yellow)
                } else {
                    Style::default()
                })
                .block(
                    Block::default()
                        .borders(Borders::ALL)
                        .title("Zielhost / CIDR"),
                );

            let ports_input = Paragraph::new(Text::from(ports.as_str()))
                .style(if active_field == InputField::Ports && !scanning {
                    Style::default().fg(Color::Yellow)
                } else {
                    Style::default()
                })
                .block(Block::default().borders(Borders::ALL).title("Ports"));

            let export_items: Vec<ListItem> = ExportFormat::ALL
                .iter()
                .map(|&fmt| {
                    let prefix = if fmt == selected_format {
                        "[x] "
                    } else {
                        "[ ] "
                    };
                    ListItem::new(format!("{}{}", prefix, fmt))
                })
                .collect();

            let export_list = List::new(export_items)
                .block(Block::default().borders(Borders::ALL).title("Exportformat"));

            let status_text = if scanning {
                "Scan läuft... Drücke ESC oder Ctrl+C zum Abbrechen"
            } else {
                "TAB: Feld wechseln | ↑/↓: Format | ENTER: Scan starten | ESC: Beenden"
            };
            let button =
                Paragraph::new(Text::from(status_text)).style(Style::default().fg(Color::Blue));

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
                        Ok(path) => logs.push(format!(
                            "Scan und Export abgeschlossen: {}",
                            path.display()
                        )),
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
                                active_field = active_field.toggle();
                            }
                            KeyCode::Up => {
                                selected_format = selected_format.prev();
                            }
                            KeyCode::Down => {
                                selected_format = selected_format.next();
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
                                let format = selected_format;
                                let target_label = target.clone();
                                let out_opt = output.clone();
                                let out_dir_opt = output_dir.clone();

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
                                        let written = io_utils::export_results(
                                            &results,
                                            format,
                                            out_opt.as_deref(),
                                            out_dir_opt.as_deref(),
                                            &target_label,
                                        )
                                        .await?;
                                        Ok::<PathBuf, anyhow::Error>(written)
                                    }
                                    .await
                                    .map_err(|e| e.to_string());
                                    // Receiver may be dropped if user exited the TUI while scan was running.
                                    let _ = done.send(ScanUpdate::Done(res));
                                }));
                            }
                            KeyCode::Char(c) => match active_field {
                                InputField::Target => target.push(c),
                                InputField::Ports => ports.push(c),
                            },
                            KeyCode::Backspace => match active_field {
                                InputField::Target => {
                                    target.pop();
                                }
                                InputField::Ports => {
                                    ports.pop();
                                }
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
