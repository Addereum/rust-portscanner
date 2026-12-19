// src/scan.rs
use anyhow::{Result, anyhow};
use futures::stream::{self, StreamExt};
use std::collections::HashMap;
use std::time::Instant;
use tokio::sync::mpsc::UnboundedSender;
use tokio::time::{Duration, timeout};

fn send_progress(tx: &Option<UnboundedSender<String>>, msg: String) -> Result<()> {
    if let Some(tx) = tx {
        tx.send(msg)
            .map_err(|e| anyhow!("progress channel closed: {}", e))?;
    }
    Ok(())
}

/// Async scanner: iterate targets, scan ports concurrently.
/// Sends textual progress messages via `tx`. Returns an error if the progress channel closes.
pub async fn run_scan_async(
    targets: &[String],
    ports: &[u16],
    timeout_ms: u64,
    concurrency: usize,
    tx: Option<UnboundedSender<String>>,
) -> Result<HashMap<String, Vec<(u16, bool)>>> {
    let start_all = Instant::now();
    let mut map = HashMap::new();
    let concurrency = concurrency.max(1);

    for target in targets {
        send_progress(
            &tx,
            format!("🔍 Scanning {} ports on {}", ports.len(), target),
        )?;

        // Stream each port and run concurrently
        let mut stream = stream::iter(ports.to_owned())
            .map(|port| {
                let target = target.clone();
                async move {
                    let addr = (target.as_str(), port);
                    let result = timeout(
                        Duration::from_millis(timeout_ms),
                        tokio::net::TcpStream::connect(addr),
                    )
                    .await;
                    let open = matches!(result, Ok(Ok(_)));
                    (port, open)
                }
            })
            .buffer_unordered(concurrency);

        // Collect all scan results for this target
        let mut results = Vec::with_capacity(ports.len());
        while let Some((port, open)) = stream.next().await {
            send_progress(
                &tx,
                format!("Port {} {}", port, if open { "open" } else { "closed" }),
            )?;
            results.push((port, open));
        }

        results.sort_by_key(|(p, _)| *p);
        map.insert(target.clone(), results);
    }

    send_progress(
        &tx,
        format!("⏱️  All scans finished in {:.2?}", start_all.elapsed()),
    )?;

    Ok(map)
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::sync::mpsc;

    #[tokio::test]
    async fn returns_error_when_progress_channel_is_closed() {
        let (tx, rx) = mpsc::unbounded_channel();
        drop(rx);
        let res = run_scan_async(&["127.0.0.1".to_string()], &[80], 50, 1, Some(tx)).await;
        assert!(res.is_err());
    }
}
