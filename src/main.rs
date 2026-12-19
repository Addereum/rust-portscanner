// src/main.rs
mod cli;
mod config;
mod io_utils;
mod scan;
mod services;
mod tui;
mod utils;

use anyhow::Result;
use clap::Parser;
use scan::{ScanEvent, ScanOptions};
use tokio::sync::mpsc;

#[tokio::main]
async fn main() -> Result<()> {
    let opts = cli::Opts::parse();

    let (config_path, config_required) = match &opts.config {
        Some(path) => (path.clone(), true),
        None => (config::default_config_path()?, false),
    };

    if opts.generate_config {
        config::generate_config_file(&config_path, opts.force)?;
        println!("Generated config file at {}", config_path.display());
        return Ok(());
    }

    let user_cfg = config::load_config(&config_path, config_required)?;
    let cfg = config::resolve_effective_config(&opts, &user_cfg)?;

    // If TUI is enabled, run interactive TUI (with live in-TUI logging & progress bar)
    if cfg.tui {
        tui::run_tui(tui::TuiConfig {
            initial_target: cfg.targets,
            initial_ports: cfg.ports,
            initial_format: cfg.format,
            timeout_ms: cfg.timeout,
            concurrency: cfg.concurrency,
            open_only: cfg.open_only,
            grab_banner: cfg.banner,
            no_export: cfg.no_export,
            output: cfg.output,
            output_dir: cfg.output_dir,
        })
        .await?;
        return Ok(());
    }

    // Non-TUI CLI path
    let targets = cli::expand_targets(&cfg.targets, 1024)?;
    let ports = utils::parse_ports(&cfg.ports)?;

    // Create an async event channel for progress (prints log lines to stdout in CLI mode)
    let (tx_ev, mut rx_ev) = mpsc::unbounded_channel::<ScanEvent>();
    let log_task = tokio::spawn(async move {
        while let Some(ev) = rx_ev.recv().await {
            if let ScanEvent::Log(line) = ev {
                println!("{}", line);
            }
        }
    });

    let scan_opts = ScanOptions {
        timeout_ms: cfg.timeout,
        concurrency: cfg.concurrency,
        open_only: cfg.open_only,
        grab_banner: cfg.banner,
    };

    let results = scan::run_scan_async(&targets, &ports, scan_opts, Some(tx_ev)).await?;

    // Wait for all progress log lines to be flushed before printing completion.
    log_task.await?;

    if cfg.no_export {
        println!("Done.");
    } else {
        let written = io_utils::export_results(
            &results,
            cfg.format,
            cfg.output.as_deref(),
            cfg.output_dir.as_deref(),
            &cfg.targets,
        )
        .await?;
        println!("Done. Exported to {}", written.display());
    }

    Ok(())
}
