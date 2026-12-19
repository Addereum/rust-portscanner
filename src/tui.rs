// src/tui.rs
use crate::{
    cli::{self, ExportFormat},
    io_utils,
    scan::{self, ScanEvent, ScanOptions},
    utils,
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
    widgets::{Block, Borders, Gauge, List, ListItem, Paragraph},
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
            // Best-effort rollback of raw mode if entering alternate screen fails.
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

pub struct TuiConfig {
    pub initial_target: String,
    pub initial_ports: String,
    pub initial_format: ExportFormat,
    pub timeout_ms: u64,
    pub concurrency: usize,
    pub open_only: bool,
    pub grab_banner: bool,
    pub no_export: bool,
    pub output: Option<PathBuf>,
    pub output_dir: Option<PathBuf>,
}

enum ScanUpdate {
    Done(Result<Option<PathBuf>, String>),
}

pub async fn run_tui(cfg: TuiConfig) -> Result<()> {
    let mut guard = TerminalGuard::new()?;

    let mut target = cfg.initial_target;
    let mut ports = cfg.initial_ports;
    let mut selected_format = cfg.initial_format;
    let mut active_field = InputField::Target;
    let mut open_only = cfg.open_only;
    let mut grab_banner = cfg.grab_banner;
    let mut no_export = cfg.no_export;

    let mut logs: Vec<String> = vec![
        "Bereit. Ziel und Ports eingeben, dann ENTER drücken.".to_string(),
        "Shortcuts: Ctrl+O (nur offene Ports), Ctrl+B (Banner), Ctrl+E (Export an/aus), PgUp/PgDn (Log scrollen)."
            .to_string(),
    ];
    let mut scroll_offset: usize = 0; // 0 = pinned to bottom (auto-follow)
    let mut progress_completed: usize = 0;
    let mut progress_total: usize = 0;
    let mut scanning = false;
    let mut scan_task: Option<JoinHandle<()>> = None;

    let (event_tx, mut event_rx) = mpsc::unbounded_channel::<ScanEvent>();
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
                    Constraint::Length(6),
                    Constraint::Length(3),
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

            let format_title = format!(
                "Exportformat (Export: {} | Nur offen: {} | Banner: {})",
                if no_export { "AUS" } else { "AN" },
                if open_only { "AN" } else { "AUS" },
                if grab_banner { "AN" } else { "AUS" }
            );
            let export_list = List::new(export_items)
                .block(Block::default().borders(Borders::ALL).title(format_title));

            let ratio = if progress_total == 0 {
                0.0
            } else {
                (progress_completed as f64 / progress_total as f64).clamp(0.0, 1.0)
            };
            let gauge_label = if progress_total == 0 {
                "Warte auf Scan...".to_string()
            } else {
                format!(
                    "{}/{} Ports ({:.0}%)",
                    progress_completed,
                    progress_total,
                    ratio * 100.0
                )
            };
            let progress_gauge = Gauge::default()
                .block(Block::default().borders(Borders::ALL).title("Fortschritt"))
                .gauge_style(Style::default().fg(Color::Green))
                .ratio(ratio)
                .label(gauge_label);

            let status_text = if scanning {
                "Scan läuft... PgUp/PgDn: Scrollen | ESC oder Ctrl+C: Abbrechen"
            } else {
                "TAB: Feld | ↑/↓: Format | Ctrl+O/B/E: Optionen | ENTER: Start | PgUp/PgDn: Log | ESC: Beenden"
            };
            let button =
                Paragraph::new(Text::from(status_text)).style(Style::default().fg(Color::Blue));

            let visible_height = chunks[5].height.saturating_sub(2) as usize;
            let max_scroll = logs.len().saturating_sub(visible_height);
            let clamped_scroll = scroll_offset.min(max_scroll);
            let end_idx = logs.len().saturating_sub(clamped_scroll);
            let start_idx = end_idx.saturating_sub(visible_height);
            let log_items: Vec<ListItem> = logs[start_idx..end_idx]
                .iter()
                .map(|line| ListItem::new(line.as_str()))
                .collect();
            let log_title = if clamped_scroll > 0 {
                format!("Scan-Log (↑ {} Zeilen)", clamped_scroll)
            } else {
                "Scan-Log".to_string()
            };
            let log_widget = List::new(log_items)
                .block(Block::default().borders(Borders::ALL).title(log_title));

            f.render_widget(target_input, chunks[0]);
            f.render_widget(ports_input, chunks[1]);
            f.render_widget(export_list, chunks[2]);
            f.render_widget(progress_gauge, chunks[3]);
            f.render_widget(button, chunks[4]);
            f.render_widget(log_widget, chunks[5]);
        })?;

        tokio::select! {
            maybe_scan_ev = event_rx.recv() => {
                if let Some(ev) = maybe_scan_ev {
                    match ev {
                        ScanEvent::Log(line) => logs.push(line),
                        ScanEvent::Progress { completed, total } => {
                            progress_completed = completed;
                            progress_total = total;
                        }
                    }
                }
            }
            maybe_done = done_rx.recv() => {
                if let Some(ScanUpdate::Done(res)) = maybe_done {
                    scanning = false;
                    scan_task = None;
                    match res {
                        Ok(Some(path)) => logs.push(format!(
                            "Scan und Export abgeschlossen: {}",
                            path.display()
                        )),
                        Ok(None) => logs.push("Scan abgeschlossen (Export deaktiviert).".to_string()),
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

                        // Allow scrolling logs at any time (even while scanning)
                        match key.code {
                            KeyCode::PageUp => {
                                scroll_offset = scroll_offset.saturating_add(5);
                                continue;
                            }
                            KeyCode::PageDown => {
                                scroll_offset = scroll_offset.saturating_sub(5);
                                continue;
                            }
                            KeyCode::Home => {
                                scroll_offset = logs.len();
                                continue;
                            }
                            KeyCode::End => {
                                scroll_offset = 0;
                                continue;
                            }
                            _ => {}
                        }

                        if scanning {
                            continue;
                        }

                        // Option toggles via Ctrl+<key>
                        if key.modifiers.contains(KeyModifiers::CONTROL) {
                            match key.code {
                                KeyCode::Char('o') => {
                                    open_only = !open_only;
                                    continue;
                                }
                                KeyCode::Char('b') => {
                                    grab_banner = !grab_banner;
                                    continue;
                                }
                                KeyCode::Char('e') => {
                                    no_export = !no_export;
                                    continue;
                                }
                                _ => {}
                            }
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
                                let out_opt = cfg.output.clone();
                                let out_dir_opt = cfg.output_dir.clone();
                                let scan_opts = ScanOptions {
                                    timeout_ms: cfg.timeout_ms,
                                    concurrency: cfg.concurrency,
                                    open_only,
                                    grab_banner,
                                };
                                let skip_export = no_export;

                                logs.clear();
                                scroll_offset = 0;
                                progress_completed = 0;
                                progress_total = targets.len() * ports_vec.len();
                                logs.push(format!(
                                    "Starte Scan für {} Ziel(e), {} Port(s)...",
                                    targets.len(),
                                    ports_vec.len()
                                ));
                                scanning = true;

                                let tx = event_tx.clone();
                                let done = done_tx.clone();
                                scan_task = Some(tokio::spawn(async move {
                                    let res = async {
                                        let results = scan::run_scan_async(
                                            &targets,
                                            &ports_vec,
                                            scan_opts,
                                            Some(tx),
                                        )
                                        .await?;
                                        if skip_export {
                                            Ok::<Option<PathBuf>, anyhow::Error>(None)
                                        } else {
                                            let written = io_utils::export_results(
                                                &results,
                                                format,
                                                out_opt.as_deref(),
                                                out_dir_opt.as_deref(),
                                                &target_label,
                                            )
                                            .await?;
                                            Ok(Some(written))
                                        }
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
