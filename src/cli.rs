// src/cli.rs
use anyhow::{Result, bail};
use clap::{Parser, ValueEnum};
use ipnet::IpNet;
use serde::Deserialize;
use std::fmt;
use std::path::PathBuf;
use std::str::FromStr;

#[derive(Parser, Debug)]
#[command(
    name = "rupos",
    author,
    version,
    about = "rupos (Rust Port Scanner) - fast async port scanner with CIDR, TUI, banner grabbing, JSON/HTML/TXT/ZIP export and user config"
)]
pub struct Opts {
    /// comma separated targets, hostnames, IPs or CIDR (e.g. 192.0.2.0/28 or example.com) [default: 127.0.0.1]
    #[arg(short, long)]
    pub targets: Option<String>,

    /// ports or port ranges (e.g. "22,80,8000-8100") [default: 80,443]
    #[arg(short, long, conflicts_with = "top_ports")]
    pub ports: Option<String>,

    /// scan the top N most common TCP ports (1..=100)
    #[arg(long, conflicts_with = "ports")]
    pub top_ports: Option<usize>,

    /// timeout per connect in milliseconds [default: 300]
    #[arg(long)]
    pub timeout: Option<u64>,

    /// concurrency (parallel connections) [default: 200]
    #[arg(long, alias = "threads")]
    pub concurrency: Option<usize>,

    /// show and export only open ports
    #[arg(short = 'O', long)]
    pub open_only: bool,

    /// attempt lightweight banner grabbing on open ports
    #[arg(long)]
    pub banner: bool,

    /// export format: txt|html|json|zip [default: txt]
    #[arg(long, value_enum)]
    pub format: Option<ExportFormat>,

    /// skip writing any export file (stdout / TUI only)
    #[arg(long)]
    pub no_export: bool,

    /// output file path or directory (defaults to scan_<target>.<ext>)
    #[arg(short, long)]
    pub output: Option<PathBuf>,

    /// start interactive TUI (overrides config)
    #[arg(long, conflicts_with = "no_tui")]
    pub tui: bool,

    /// disable TUI even if enabled in config
    #[arg(long, conflicts_with = "tui")]
    pub no_tui: bool,

    /// path to config file (defaults to ~/.config/rupos/config.toml)
    #[arg(long)]
    pub config: Option<PathBuf>,

    /// write a commented example config file to the config path and exit
    #[arg(long)]
    pub generate_config: bool,

    /// overwrite an existing config file when used with --generate-config
    #[arg(long, requires = "generate_config")]
    pub force: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ExportFormat {
    Txt,
    Html,
    Json,
    Zip,
}

impl ExportFormat {
    pub const ALL: [ExportFormat; 4] = [
        ExportFormat::Txt,
        ExportFormat::Html,
        ExportFormat::Json,
        ExportFormat::Zip,
    ];

    pub fn extension(self) -> &'static str {
        match self {
            ExportFormat::Txt => "txt",
            ExportFormat::Html => "html",
            ExportFormat::Json => "json",
            ExportFormat::Zip => "zip",
        }
    }

    pub fn prev(self) -> Self {
        match self {
            ExportFormat::Txt => ExportFormat::Txt,
            ExportFormat::Html => ExportFormat::Txt,
            ExportFormat::Json => ExportFormat::Html,
            ExportFormat::Zip => ExportFormat::Json,
        }
    }

    pub fn next(self) -> Self {
        match self {
            ExportFormat::Txt => ExportFormat::Html,
            ExportFormat::Html => ExportFormat::Json,
            ExportFormat::Json => ExportFormat::Zip,
            ExportFormat::Zip => ExportFormat::Zip,
        }
    }
}

impl fmt::Display for ExportFormat {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.extension())
    }
}

impl FromStr for ExportFormat {
    type Err = String;
    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s.trim().to_ascii_lowercase().as_str() {
            "txt" => Ok(ExportFormat::Txt),
            "html" => Ok(ExportFormat::Html),
            "json" => Ok(ExportFormat::Json),
            "zip" => Ok(ExportFormat::Zip),
            _ => Err(format!(
                "unknown export format '{}' (expected: txt, html, json, zip)",
                s
            )),
        }
    }
}

/// Expand targets string into Vec<String>.
/// Supports hostnames, IP addresses, and CIDR ranges. Limits to `max_hosts` entries.
pub fn expand_targets(input: &str, max_hosts: usize) -> Result<Vec<String>> {
    let mut out = Vec::new();
    for part in input.split(',').map(str::trim).filter(|s| !s.is_empty()) {
        if part.contains('/') {
            let net: IpNet = part
                .parse()
                .map_err(|e| anyhow::anyhow!("invalid CIDR target '{}': {}", part, e))?;
            // ipnet::IpNet::hosts() yields usable host addresses; for /32 or /128 fall back to the address itself.
            let mut pushed_any = false;
            for ip in net.hosts() {
                out.push(ip.to_string());
                pushed_any = true;
                if out.len() > max_hosts {
                    bail!("CIDR expansion too large (> {})", max_hosts);
                }
            }
            if !pushed_any {
                out.push(net.addr().to_string());
                if out.len() > max_hosts {
                    bail!("CIDR expansion too large (> {})", max_hosts);
                }
            }
        } else {
            out.push(part.to_string());
        }
    }
    if out.is_empty() {
        bail!("no targets provided");
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn expand_targets_rejects_empty() {
        assert!(expand_targets("", 1024).is_err());
        assert!(expand_targets(" , , ", 1024).is_err());
    }

    #[test]
    fn expand_targets_rejects_invalid_cidr() {
        assert!(expand_targets("192.168.1.999/24", 1024).is_err());
        assert!(expand_targets("192.168.1.0/99", 1024).is_err());
    }

    #[test]
    fn expand_targets_expands_cidr_and_respects_limit() {
        let hosts = expand_targets("192.0.2.0/30", 1024).unwrap();
        assert_eq!(hosts, vec!["192.0.2.1", "192.0.2.2"]);

        let single = expand_targets("127.0.0.1/32", 1024).unwrap();
        assert_eq!(single, vec!["127.0.0.1"]);

        assert!(expand_targets("10.0.0.0/16", 1024).is_err());
    }

    #[test]
    fn export_format_roundtrip_and_navigation() {
        for fmt in ExportFormat::ALL {
            let parsed: ExportFormat = fmt.to_string().parse().unwrap();
            assert_eq!(parsed, fmt);
        }
        assert_eq!("HTML".parse::<ExportFormat>().unwrap(), ExportFormat::Html);
        assert_eq!("JSON".parse::<ExportFormat>().unwrap(), ExportFormat::Json);
        assert!("pdf".parse::<ExportFormat>().is_err());
        assert_eq!(ExportFormat::Txt.next(), ExportFormat::Html);
        assert_eq!(ExportFormat::Html.next(), ExportFormat::Json);
        assert_eq!(ExportFormat::Json.next(), ExportFormat::Zip);
        assert_eq!(ExportFormat::Zip.prev(), ExportFormat::Json);
    }
}
