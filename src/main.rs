// src/main.rs
mod cli;
mod io_utils;
mod scan;
mod tui;
mod utils;

use anyhow::{Result, bail};
use clap::Parser;
use tokio::sync::mpsc;

#[tokio::main]
async fn main() -> Result<()> {
    let opts = cli::Opts::parse();

    if opts.timeout == 0 {
        bail!("timeout must be greater than 0 ms");
    }
    if opts.concurrency == 0 {
        bail!("concurrency must be greater than 0");
    }

    // If user requested TUI, run interactive TUI (with live in-TUI logging)
    if opts.tui {
        tui::run_tui(
            opts.targets,
            opts.ports,
            opts.format,
            opts.timeout,
            opts.concurrency,
            opts.output,
            None,
        )
        .await?;
        return Ok(());
    }

    // Non-TUI CLI path
    // Expand targets (max 1024 host entries by default)
    let targets = cli::expand_targets(&opts.targets, 1024)?;
    let ports = utils::parse_ports(&opts.ports)?;

    // Create an async logging channel for progress (prints to stdout in CLI mode only)
    let (tx_log, mut rx_log) = mpsc::unbounded_channel::<String>();
    let log_task = tokio::spawn(async move {
        while let Some(line) = rx_log.recv().await {
            println!("{}", line);
        }
    });

    // run async scan
    let results = scan::run_scan_async(
        &targets,
        &ports,
        opts.timeout,
        opts.concurrency,
        Some(tx_log),
    )
    .await?;

    // Wait for all progress log lines to be flushed before printing completion.
    log_task.await?;

    // export results
    let written = io_utils::export_results(
        &results,
        opts.format,
        opts.output.as_deref(),
        None,
        &opts.targets,
    )
    .await?;

    println!("Done. Exported to {}", written.display());
    Ok(())
}
