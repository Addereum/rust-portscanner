// src/scan.rs
use crate::services;
use anyhow::{Result, anyhow, bail};
use futures::stream::{self, StreamExt};
use serde::Serialize;
use std::collections::HashMap;
use std::net::{IpAddr, SocketAddr};
use std::time::Instant;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::sync::mpsc::UnboundedSender;
use tokio::time::{Duration, timeout};

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct PortResult {
    pub port: u16,
    pub open: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub service: Option<&'static str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub banner: Option<String>,
}

#[derive(Debug, Clone)]
pub enum ScanEvent {
    Log(String),
    Progress { completed: usize, total: usize },
}

#[derive(Debug, Clone, Copy)]
pub struct ScanOptions {
    pub timeout_ms: u64,
    pub concurrency: usize,
    pub open_only: bool,
    pub grab_banner: bool,
}

fn send_event(tx: &Option<UnboundedSender<ScanEvent>>, event: ScanEvent) -> Result<()> {
    if let Some(tx) = tx {
        tx.send(event)
            .map_err(|e| anyhow!("progress channel closed: {}", e))?;
    }
    Ok(())
}

/// Resolves a target string once into an `IpAddr` (avoids per-port DNS lookups).
async fn resolve_target(target: &str) -> Result<IpAddr> {
    if let Ok(ip) = target.parse::<IpAddr>() {
        return Ok(ip);
    }
    let mut addrs = tokio::net::lookup_host((target, 0))
        .await
        .map_err(|e| anyhow!("failed to resolve host '{}': {}", target, e))?;
    match addrs.next() {
        Some(sock) => Ok(sock.ip()),
        None => bail!("no IP address found for host '{}'", target),
    }
}

/// Sanitizes raw banner bytes into a single printable line (max 120 chars).
pub fn sanitize_banner(raw: &[u8]) -> Option<String> {
    let text = String::from_utf8_lossy(raw);
    let first_line = text.lines().map(str::trim).find(|line| !line.is_empty())?;
    let cleaned: String = first_line
        .chars()
        .filter(|c| !c.is_control())
        .take(120)
        .collect();
    let trimmed = cleaned.trim();
    if trimmed.is_empty() {
        None
    } else {
        Some(trimmed.to_string())
    }
}

async fn grab_banner(
    stream: &mut tokio::net::TcpStream,
    target: &str,
    port: u16,
    timeout_ms: u64,
) -> Option<String> {
    let read_timeout = Duration::from_millis(timeout_ms.clamp(100, 1000));

    // For plain HTTP ports, send a minimal HEAD request so servers respond immediately.
    if matches!(port, 80 | 8000 | 8008 | 8080 | 8081 | 8888) {
        let req = format!("HEAD / HTTP/1.0\r\nHost: {}\r\n\r\n", target);
        let _ = timeout(read_timeout, stream.write_all(req.as_bytes())).await;
    }

    let mut buf = [0u8; 256];
    match timeout(read_timeout, stream.read(&mut buf)).await {
        Ok(Ok(n)) if n > 0 => sanitize_banner(&buf[..n]),
        _ => None,
    }
}

/// Formats a single `PortResult` line for live CLI/TUI logging.
pub fn format_port_line(res: &PortResult) -> String {
    let svc = res.service.map(|s| format!(" ({})", s)).unwrap_or_default();
    let status = if res.open { "open" } else { "closed" };
    match &res.banner {
        Some(banner) => format!("Port {}{} {} — {}", res.port, svc, status, banner),
        None => format!("Port {}{} {}", res.port, svc, status),
    }
}

/// Async scanner: resolves each target once, scans ports concurrently, optionally grabs banners,
/// and sends live `ScanEvent` updates via `tx`.
pub async fn run_scan_async(
    targets: &[String],
    ports: &[u16],
    opts: ScanOptions,
    tx: Option<UnboundedSender<ScanEvent>>,
) -> Result<HashMap<String, Vec<PortResult>>> {
    let start_all = Instant::now();
    let mut map = HashMap::new();
    let concurrency = opts.concurrency.max(1);
    let total_checks = targets.len() * ports.len();
    let mut completed_checks = 0usize;

    send_event(
        &tx,
        ScanEvent::Progress {
            completed: 0,
            total: total_checks,
        },
    )?;

    for target in targets {
        let ip = resolve_target(target).await?;
        let display_target = if target == &ip.to_string() {
            target.clone()
        } else {
            format!("{} ({})", target, ip)
        };
        send_event(
            &tx,
            ScanEvent::Log(format!(
                "🔍 Scanning {} ports on {}",
                ports.len(),
                display_target
            )),
        )?;

        let mut stream = stream::iter(ports.to_owned())
            .map(|port| {
                let target_owned = target.clone();
                async move {
                    let addr = SocketAddr::new(ip, port);
                    let connect_res = timeout(
                        Duration::from_millis(opts.timeout_ms),
                        tokio::net::TcpStream::connect(addr),
                    )
                    .await;

                    match connect_res {
                        Ok(Ok(mut tcp_stream)) => {
                            let banner = if opts.grab_banner {
                                grab_banner(&mut tcp_stream, &target_owned, port, opts.timeout_ms)
                                    .await
                            } else {
                                None
                            };
                            PortResult {
                                port,
                                open: true,
                                service: services::service_name(port),
                                banner,
                            }
                        }
                        _ => PortResult {
                            port,
                            open: false,
                            service: services::service_name(port),
                            banner: None,
                        },
                    }
                }
            })
            .buffer_unordered(concurrency);

        let mut results = Vec::with_capacity(ports.len());
        while let Some(res) = stream.next().await {
            completed_checks += 1;
            if res.open || !opts.open_only {
                send_event(&tx, ScanEvent::Log(format_port_line(&res)))?;
            }
            send_event(
                &tx,
                ScanEvent::Progress {
                    completed: completed_checks,
                    total: total_checks,
                },
            )?;
            if res.open || !opts.open_only {
                results.push(res);
            }
        }

        results.sort_by_key(|r| r.port);
        map.insert(target.clone(), results);
    }

    let open_count: usize = map
        .values()
        .flat_map(|v| v.iter())
        .filter(|r| r.open)
        .count();
    send_event(
        &tx,
        ScanEvent::Log(format!(
            "⏱️  Finished in {:.2?} ({} open port(s) found)",
            start_all.elapsed(),
            open_count
        )),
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
        let opts = ScanOptions {
            timeout_ms: 50,
            concurrency: 1,
            open_only: false,
            grab_banner: false,
        };
        let res = run_scan_async(&["127.0.0.1".to_string()], &[80], opts, Some(tx)).await;
        assert!(res.is_err());
    }

    #[test]
    fn sanitize_banner_strips_control_chars_and_picks_first_line() {
        let raw = b"\r\nSSH-2.0-OpenSSH_9.9\x00\x07\r\nsecond line\r\n";
        assert_eq!(sanitize_banner(raw).as_deref(), Some("SSH-2.0-OpenSSH_9.9"));
        assert_eq!(sanitize_banner(b"   \r\n\t "), None);
    }

    #[tokio::test]
    async fn open_only_filters_closed_ports_from_results() {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let open_port = listener.local_addr().unwrap().port();
        let closed_port = if open_port == 65535 {
            65534
        } else {
            open_port + 1
        };

        let opts = ScanOptions {
            timeout_ms: 100,
            concurrency: 2,
            open_only: true,
            grab_banner: false,
        };
        let res = run_scan_async(
            &["127.0.0.1".to_string()],
            &[open_port, closed_port],
            opts,
            None,
        )
        .await
        .unwrap();

        let entries = &res["127.0.0.1"];
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].port, open_port);
        assert!(entries[0].open);
    }
}
