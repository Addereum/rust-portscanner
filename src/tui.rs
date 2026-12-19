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
    layout::{Alignment, Constraint, Direction, Layout},
    style::{Color, Modifier, Style},
    text::{Line, Span},
    widgets::{Block, BorderType, Borders, Gauge, List, ListItem, Paragraph},
};
use std::io;
use std::path::PathBuf;
use std::sync::Once;
use tokio::sync::mpsc;
use tokio::task::JoinHandle;

const APP_VERSION: &str = env!("CARGO_PKG_VERSION");
const APP_AUTHOR: &str = "Lukas Roß";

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
enum FocusArea {
    Target,
    Ports,
    Formats,
}

impl FocusArea {
    fn next(self) -> Self {
        match self {
            FocusArea::Target => FocusArea::Ports,
            FocusArea::Ports => FocusArea::Formats,
            FocusArea::Formats => FocusArea::Target,
        }
    }

    fn prev(self) -> Self {
        match self {
            FocusArea::Target => FocusArea::Formats,
            FocusArea::Ports => FocusArea::Target,
            FocusArea::Formats => FocusArea::Ports,
        }
    }
}

/// Tracks cursor position and multi-select checkboxes for `ExportFormat::ALL`.
#[derive(Debug, Clone, PartialEq, Eq)]
struct FormatSelection {
    cursor: ExportFormat,
    selected: [bool; 4],
}

impl FormatSelection {
    fn new(initial: ExportFormat) -> Self {
        let mut selected = [false; 4];
        selected[Self::index(initial)] = true;
        Self {
            cursor: initial,
            selected,
        }
    }

    fn index(fmt: ExportFormat) -> usize {
        match fmt {
            ExportFormat::Txt => 0,
            ExportFormat::Html => 1,
            ExportFormat::Json => 2,
            ExportFormat::Zip => 3,
        }
    }

    fn is_selected(&self, fmt: ExportFormat) -> bool {
        self.selected[Self::index(fmt)]
    }

    fn toggle_cursor(&mut self) {
        let idx = Self::index(self.cursor);
        self.selected[idx] = !self.selected[idx];
    }

    fn toggle_all(&mut self) {
        let all_on = self.selected.iter().all(|&b| b);
        self.selected = [!all_on; 4];
    }

    fn move_up(&mut self) {
        self.cursor = self.cursor.prev();
    }

    fn move_down(&mut self) {
        self.cursor = self.cursor.next();
    }

    fn selected_formats(&self) -> Vec<ExportFormat> {
        ExportFormat::ALL
            .into_iter()
            .filter(|&fmt| self.is_selected(fmt))
            .collect()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum UiStatus {
    Ready,
    Scanning,
    Done,
    Error,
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
    Done(Result<Vec<PathBuf>, String>),
}

fn style_log_line(line: &str) -> Line<'_> {
    if line.starts_with("Fehler:") || line.starts_with("Ungültig") {
        Line::from(Span::styled(
            line,
            Style::default().fg(Color::Red).add_modifier(Modifier::BOLD),
        ))
    } else if line.contains(" open") {
        Line::from(Span::styled(
            line,
            Style::default()
                .fg(Color::Green)
                .add_modifier(Modifier::BOLD),
        ))
    } else if line.contains(" closed") {
        Line::from(Span::styled(line, Style::default().fg(Color::DarkGray)))
    } else if line.starts_with("🔍")
        || line.starts_with("⏱️")
        || line.starts_with("✓")
        || line.starts_with("Starte")
    {
        Line::from(Span::styled(line, Style::default().fg(Color::Cyan)))
    } else {
        Line::from(Span::raw(line))
    }
}

fn per_format_output_path(
    base_output: Option<&PathBuf>,
    multi: bool,
    fmt: ExportFormat,
) -> Option<PathBuf> {
    let path = base_output?;
    if !multi || path.is_dir() {
        return Some(path.clone());
    }
    Some(path.with_extension(fmt.extension()))
}

pub async fn run_tui(cfg: TuiConfig) -> Result<()> {
    let mut guard = TerminalGuard::new()?;

    let mut target = cfg.initial_target;
    let mut ports = cfg.initial_ports;
    let mut format_sel = FormatSelection::new(cfg.initial_format);
    let mut focus = FocusArea::Target;
    let mut open_only = cfg.open_only;
    let mut grab_banner = cfg.grab_banner;
    let mut no_export = cfg.no_export;

    let mut logs: Vec<String> = vec![
        "Bereit. Ziel & Ports eingeben, Exportformate wählen (SPACE = Mehrfachauswahl), ENTER startet."
            .to_string(),
    ];
    let mut scroll_offset: usize = 0;
    let mut progress_completed: usize = 0;
    let mut progress_total: usize = 0;
    let mut open_found: usize = 0;
    let mut status = UiStatus::Ready;
    let mut scan_task: Option<JoinHandle<()>> = None;

    let (event_tx, mut event_rx) = mpsc::unbounded_channel::<ScanEvent>();
    let (done_tx, mut done_rx) = mpsc::unbounded_channel::<ScanUpdate>();
    let mut events = EventStream::new();

    loop {
        let scanning = status == UiStatus::Scanning;

        guard.terminal.draw(|f| {
            let size = f.area();
            let root = Layout::default()
                .direction(Direction::Vertical)
                .margin(1)
                .constraints([
                    Constraint::Length(3), // Header / Branding
                    Constraint::Length(9), // Main two-column form
                    Constraint::Length(3), // Progress Gauge
                    Constraint::Min(5),    // Live Scan Log
                    Constraint::Length(1), // Footer key hints
                ])
                .split(size);

            // 1. Header / Branding
            let (badge_text, badge_color) = match status {
                UiStatus::Ready => ("● BEREIT", Color::Cyan),
                UiStatus::Scanning => ("● SCAN LÄUFT", Color::Yellow),
                UiStatus::Done => ("● FERTIG", Color::Green),
                UiStatus::Error => ("● FEHLER", Color::Red),
            };
            let header_line = Line::from(vec![
                Span::styled(
                    " rupos ",
                    Style::default()
                        .fg(Color::Black)
                        .bg(Color::Cyan)
                        .add_modifier(Modifier::BOLD),
                ),
                Span::styled(
                    " Rust Port Scanner",
                    Style::default()
                        .fg(Color::White)
                        .add_modifier(Modifier::BOLD),
                ),
                Span::styled("  │  ", Style::default().fg(Color::DarkGray)),
                Span::styled("Version: ", Style::default().fg(Color::DarkGray)),
                Span::styled(
                    format!("v{}", APP_VERSION),
                    Style::default()
                        .fg(Color::Cyan)
                        .add_modifier(Modifier::BOLD),
                ),
                Span::styled("  │  ", Style::default().fg(Color::DarkGray)),
                Span::styled("Author: ", Style::default().fg(Color::DarkGray)),
                Span::styled(APP_AUTHOR, Style::default().fg(Color::White)),
                Span::styled("  │  ", Style::default().fg(Color::DarkGray)),
                Span::styled(
                    badge_text,
                    Style::default()
                        .fg(badge_color)
                        .add_modifier(Modifier::BOLD),
                ),
            ]);
            let header = Paragraph::new(header_line).block(
                Block::default()
                    .borders(Borders::ALL)
                    .border_type(BorderType::Rounded)
                    .border_style(Style::default().fg(Color::Cyan)),
            );
            f.render_widget(header, root[0]);

            // 2. Two-column config area
            let cols = Layout::default()
                .direction(Direction::Horizontal)
                .constraints([Constraint::Percentage(58), Constraint::Percentage(42)])
                .split(root[1]);

            let left_rows = Layout::default()
                .direction(Direction::Vertical)
                .constraints([
                    Constraint::Length(3),
                    Constraint::Length(3),
                    Constraint::Length(3),
                ])
                .split(cols[0]);

            let target_focused = focus == FocusArea::Target && !scanning;
            let target_display = if target_focused {
                format!("{}▏", target)
            } else {
                target.clone()
            };
            let target_input = Paragraph::new(target_display)
                .style(if target_focused {
                    Style::default().fg(Color::Yellow)
                } else {
                    Style::default().fg(Color::White)
                })
                .block(
                    Block::default()
                        .borders(Borders::ALL)
                        .border_type(BorderType::Rounded)
                        .border_style(if target_focused {
                            Style::default().fg(Color::Yellow)
                        } else {
                            Style::default().fg(Color::DarkGray)
                        })
                        .title(" Zielhost / CIDR "),
                );

            let ports_focused = focus == FocusArea::Ports && !scanning;
            let ports_display = if ports_focused {
                format!("{}▏", ports)
            } else {
                ports.clone()
            };
            let ports_input = Paragraph::new(ports_display)
                .style(if ports_focused {
                    Style::default().fg(Color::Yellow)
                } else {
                    Style::default().fg(Color::White)
                })
                .block(
                    Block::default()
                        .borders(Borders::ALL)
                        .border_type(BorderType::Rounded)
                        .border_style(if ports_focused {
                            Style::default().fg(Color::Yellow)
                        } else {
                            Style::default().fg(Color::DarkGray)
                        })
                        .title(" Ports (z. B. 22,80,8000-8100) "),
                );

            let opt_on = Style::default()
                .fg(Color::Green)
                .add_modifier(Modifier::BOLD);
            let opt_off = Style::default().fg(Color::DarkGray);
            let options_line = Line::from(vec![
                Span::styled(
                    if open_only {
                        " [x] Offen "
                    } else {
                        " [ ] Offen "
                    },
                    if open_only { opt_on } else { opt_off },
                ),
                Span::styled("│", Style::default().fg(Color::DarkGray)),
                Span::styled(
                    if grab_banner {
                        " [x] Banner "
                    } else {
                        " [ ] Banner "
                    },
                    if grab_banner { opt_on } else { opt_off },
                ),
                Span::styled("│", Style::default().fg(Color::DarkGray)),
                Span::styled(
                    if !no_export {
                        " [x] Export "
                    } else {
                        " [ ] Export "
                    },
                    if !no_export { opt_on } else { opt_off },
                ),
                Span::styled(
                    format!(" │ {}ms · {}x", cfg.timeout_ms, cfg.concurrency),
                    Style::default().fg(Color::DarkGray),
                ),
            ]);
            let options_bar = Paragraph::new(options_line).block(
                Block::default()
                    .borders(Borders::ALL)
                    .border_type(BorderType::Rounded)
                    .border_style(Style::default().fg(Color::DarkGray))
                    .title(" Optionen (Ctrl+O / Ctrl+B / Ctrl+E) "),
            );

            f.render_widget(target_input, left_rows[0]);
            f.render_widget(ports_input, left_rows[1]);
            f.render_widget(options_bar, left_rows[2]);

            // Right column: Multi-select Export formats
            let formats_focused = focus == FocusArea::Formats && !scanning;
            let selected_count = format_sel.selected_formats().len();
            let format_items: Vec<ListItem> = ExportFormat::ALL
                .iter()
                .map(|&fmt| {
                    let is_cursor = fmt == format_sel.cursor && formats_focused;
                    let checked = format_sel.is_selected(fmt);
                    let pointer = if is_cursor { "▸ " } else { "  " };
                    let checkbox = if checked { "[x] " } else { "[ ] " };
                    let desc = match fmt {
                        ExportFormat::Txt => "txt   (Klartext)",
                        ExportFormat::Html => "html  (Web-Report)",
                        ExportFormat::Json => "json  (Strukturiert)",
                        ExportFormat::Zip => "zip   (Alle Formate)",
                    };
                    let style = if is_cursor {
                        Style::default()
                            .fg(Color::Yellow)
                            .add_modifier(Modifier::BOLD)
                    } else if checked && !no_export {
                        Style::default().fg(Color::Green)
                    } else {
                        Style::default().fg(Color::DarkGray)
                    };
                    ListItem::new(Line::from(Span::styled(
                        format!("{}{}{}", pointer, checkbox, desc),
                        style,
                    )))
                })
                .collect();

            let format_title = if no_export {
                " Exportformate (deaktiviert) ".to_string()
            } else {
                format!(" Exportformate ({} gewählt · SPACE / a) ", selected_count)
            };
            let export_list = List::new(format_items).block(
                Block::default()
                    .borders(Borders::ALL)
                    .border_type(BorderType::Rounded)
                    .border_style(if formats_focused {
                        Style::default().fg(Color::Yellow)
                    } else {
                        Style::default().fg(Color::DarkGray)
                    })
                    .title(format_title),
            );
            f.render_widget(export_list, cols[1]);

            // 3. Progress Gauge
            let ratio = if progress_total == 0 {
                0.0
            } else {
                (progress_completed as f64 / progress_total as f64).clamp(0.0, 1.0)
            };
            let gauge_label = if progress_total == 0 {
                "Warte auf Scan...".to_string()
            } else {
                format!(
                    "{}/{} Ports ({:.0}%)  ·  {} offen",
                    progress_completed,
                    progress_total,
                    ratio * 100.0,
                    open_found
                )
            };
            let progress_gauge = Gauge::default()
                .block(
                    Block::default()
                        .borders(Borders::ALL)
                        .border_type(BorderType::Rounded)
                        .border_style(Style::default().fg(Color::DarkGray))
                        .title(" Fortschritt "),
                )
                .gauge_style(
                    Style::default()
                        .fg(if status == UiStatus::Error {
                            Color::Red
                        } else {
                            Color::Green
                        })
                        .bg(Color::Black),
                )
                .ratio(ratio)
                .label(gauge_label);
            f.render_widget(progress_gauge, root[2]);

            // 4. Live Scan Log
            let visible_height = root[3].height.saturating_sub(2) as usize;
            let max_scroll = logs.len().saturating_sub(visible_height);
            let clamped_scroll = scroll_offset.min(max_scroll);
            let end_idx = logs.len().saturating_sub(clamped_scroll);
            let start_idx = end_idx.saturating_sub(visible_height);
            let log_items: Vec<ListItem> = logs[start_idx..end_idx]
                .iter()
                .map(|line| ListItem::new(style_log_line(line)))
                .collect();
            let log_title = if clamped_scroll > 0 {
                format!(" Scan-Log (↑ {} Zeilen · End = unten) ", clamped_scroll)
            } else {
                format!(" Scan-Log ({} Zeilen) ", logs.len())
            };
            let log_widget = List::new(log_items).block(
                Block::default()
                    .borders(Borders::ALL)
                    .border_type(BorderType::Rounded)
                    .border_style(Style::default().fg(Color::DarkGray))
                    .title(log_title),
            );
            f.render_widget(log_widget, root[3]);

            // 5. Footer Key Hints
            let key_style = Style::default()
                .fg(Color::Black)
                .bg(Color::DarkGray)
                .add_modifier(Modifier::BOLD);
            let lbl_style = Style::default().fg(Color::Gray);
            let footer_line = if scanning {
                Line::from(vec![
                    Span::styled(" PgUp/PgDn ", key_style),
                    Span::styled(" Log scrollen  ", lbl_style),
                    Span::styled(" ESC / Ctrl+C ", key_style),
                    Span::styled(" Abbrechen", lbl_style),
                ])
            } else {
                Line::from(vec![
                    Span::styled(" TAB ", key_style),
                    Span::styled(" Fokus  ", lbl_style),
                    Span::styled(" ↑/↓ ", key_style),
                    Span::styled(" Format  ", lbl_style),
                    Span::styled(" SPACE ", key_style),
                    Span::styled(" An/Aus  ", lbl_style),
                    Span::styled(" ENTER ", key_style),
                    Span::styled(" Start  ", lbl_style),
                    Span::styled(" PgUp/PgDn ", key_style),
                    Span::styled(" Log  ", lbl_style),
                    Span::styled(" ESC ", key_style),
                    Span::styled(" Beenden", lbl_style),
                ])
            };
            let footer = Paragraph::new(footer_line).alignment(Alignment::Center);
            f.render_widget(footer, root[4]);
        })?;

        tokio::select! {
            maybe_scan_ev = event_rx.recv() => {
                if let Some(ev) = maybe_scan_ev {
                    match ev {
                        ScanEvent::Log(line) => {
                            if line.contains(" open") {
                                open_found += 1;
                            }
                            logs.push(line);
                        }
                        ScanEvent::Progress { completed, total } => {
                            progress_completed = completed;
                            progress_total = total;
                        }
                    }
                }
            }
            maybe_done = done_rx.recv() => {
                if let Some(ScanUpdate::Done(res)) = maybe_done {
                    scan_task = None;
                    match res {
                        Ok(paths) => {
                            status = UiStatus::Done;
                            if paths.is_empty() {
                                logs.push("✓ Scan abgeschlossen (kein Export ausgewählt).".to_string());
                            } else {
                                for path in paths {
                                    logs.push(format!("✓ Exportiert: {}", path.display()));
                                }
                            }
                        }
                        Err(e) => {
                            status = UiStatus::Error;
                            logs.push(format!("Fehler: {}", e));
                        }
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

                        // Scroll logs anytime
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
                                focus = focus.next();
                            }
                            KeyCode::BackTab => {
                                focus = focus.prev();
                            }
                            KeyCode::Up => {
                                format_sel.move_up();
                            }
                            KeyCode::Down => {
                                format_sel.move_down();
                            }
                            KeyCode::Char(' ') if focus == FocusArea::Formats => {
                                format_sel.toggle_cursor();
                            }
                            KeyCode::Char('a') if focus == FocusArea::Formats => {
                                format_sel.toggle_all();
                            }
                            KeyCode::Enter => {
                                let targets = match cli::expand_targets(&target, 1024) {
                                    Ok(t) => t,
                                    Err(e) => {
                                        status = UiStatus::Error;
                                        logs.push(format!("Ungültiges Ziel: {}", e));
                                        continue;
                                    }
                                };
                                let ports_vec = match utils::parse_ports(&ports) {
                                    Ok(p) => p,
                                    Err(e) => {
                                        status = UiStatus::Error;
                                        logs.push(format!("Ungültige Ports: {}", e));
                                        continue;
                                    }
                                };

                                let selected_formats = if no_export {
                                    Vec::new()
                                } else {
                                    format_sel.selected_formats()
                                };
                                let target_label = target.clone();
                                let out_opt = cfg.output.clone();
                                let out_dir_opt = cfg.output_dir.clone();
                                let scan_opts = ScanOptions {
                                    timeout_ms: cfg.timeout_ms,
                                    concurrency: cfg.concurrency,
                                    open_only,
                                    grab_banner,
                                };

                                logs.clear();
                                scroll_offset = 0;
                                progress_completed = 0;
                                progress_total = targets.len() * ports_vec.len();
                                open_found = 0;
                                status = UiStatus::Scanning;
                                logs.push(format!(
                                    "Starte Scan für {} Ziel(e), {} Port(s)...",
                                    targets.len(),
                                    ports_vec.len()
                                ));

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
                                        let multi = selected_formats.len() > 1;
                                        let mut written_paths = Vec::with_capacity(selected_formats.len());
                                        for fmt in selected_formats {
                                            let fmt_out = per_format_output_path(out_opt.as_ref(), multi, fmt);
                                            let written = io_utils::export_results(
                                                &results,
                                                fmt,
                                                fmt_out.as_deref(),
                                                out_dir_opt.as_deref(),
                                                &target_label,
                                            )
                                            .await?;
                                            written_paths.push(written);
                                        }
                                        Ok::<Vec<PathBuf>, anyhow::Error>(written_paths)
                                    }
                                    .await
                                    .map_err(|e| e.to_string());
                                    // Receiver may be dropped if user exited the TUI while scan was running.
                                    let _ = done.send(ScanUpdate::Done(res));
                                }));
                            }
                            KeyCode::Char(c) => match focus {
                                FocusArea::Target => target.push(c),
                                FocusArea::Ports => ports.push(c),
                                FocusArea::Formats => {}
                            },
                            KeyCode::Backspace => match focus {
                                FocusArea::Target => {
                                    target.pop();
                                }
                                FocusArea::Ports => {
                                    ports.pop();
                                }
                                FocusArea::Formats => {}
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn format_selection_supports_multiselect_and_toggle_all() {
        let mut sel = FormatSelection::new(ExportFormat::Txt);
        assert_eq!(sel.selected_formats(), vec![ExportFormat::Txt]);

        sel.move_down(); // Html
        sel.toggle_cursor();
        sel.move_down(); // Json
        sel.toggle_cursor();
        assert_eq!(
            sel.selected_formats(),
            vec![ExportFormat::Txt, ExportFormat::Html, ExportFormat::Json]
        );

        sel.toggle_all();
        assert_eq!(sel.selected_formats(), ExportFormat::ALL.to_vec());

        sel.toggle_all();
        assert!(sel.selected_formats().is_empty());
    }

    #[test]
    fn focus_cycles_forward_and_backward() {
        assert_eq!(FocusArea::Target.next(), FocusArea::Ports);
        assert_eq!(FocusArea::Ports.next(), FocusArea::Formats);
        assert_eq!(FocusArea::Formats.next(), FocusArea::Target);
        assert_eq!(FocusArea::Target.prev(), FocusArea::Formats);
    }

    #[test]
    fn per_format_output_path_adjusts_extension_for_multi_export() {
        let base = PathBuf::from("/tmp/report.txt");
        assert_eq!(
            per_format_output_path(Some(&base), true, ExportFormat::Json),
            Some(PathBuf::from("/tmp/report.json"))
        );
        assert_eq!(
            per_format_output_path(Some(&base), false, ExportFormat::Json),
            Some(PathBuf::from("/tmp/report.txt"))
        );
    }
}
