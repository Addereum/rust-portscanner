// src/main.rs
mod cli;
mod config;
mod io_utils;
mod scan;
mod tui;
mod utils;

use anyhow::Result;
use clap::Parser;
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

    // If TUI is enabled, run interactive TUI (with live in-TUI logging)
    if cfg.tui {
        tui::run_tui(
            cfg.targets,
            cfg.ports,
            cfg.format,
            cfg.timeout,
            cfg.concurrency,
            cfg.output,
            cfg.output_dir,
        )
        .await?;
        return Ok(());
    }

    // Non-TUI CLI path
    // Expand targets (max 1024 host entries by default)
    let targets = cli::expand_targets(&cfg.targets, 1024)?;
    let ports = utils::parse_ports(&cfg.ports)?;

    // Create an async logging channel for progress (prints to stdout in CLI mode only)
    let (tx_log, mut rx_log) = mpsc::unbounded_channel::<String>();
    let log_task = tokio::spawn(async move {
        while let Some(line) = rx_log.recv().await {
            println!("{}", line);
        }
    });

    // run async scan
    let results =
        scan::run_scan_async(&targets, &ports, cfg.timeout, cfg.concurrency, Some(tx_log)).await?;

    // Wait for all progress log lines to be flushed before printing completion.
    log_task.await?;

    // export results
    let written = io_utils::export_results(
        &results,
        cfg.format,
        cfg.output.as_deref(),
        cfg.output_dir.as_deref(),
        &cfg.targets,
    )
    .await?;

    println!("Done. Exported to {}", written.display());
    Ok(())
}
