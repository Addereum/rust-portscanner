// src/config.rs
use crate::cli::{ExportFormat, Opts};
use anyhow::{Context, Result, anyhow, bail};
use serde::Deserialize;
use std::fs;
use std::path::{Path, PathBuf};

pub const DEFAULT_TARGETS: &str = "127.0.0.1";
pub const DEFAULT_PORTS: &str = "80,443";
pub const DEFAULT_TIMEOUT_MS: u64 = 300;
pub const DEFAULT_CONCURRENCY: usize = 200;
pub const DEFAULT_FORMAT: ExportFormat = ExportFormat::Txt;
pub const DEFAULT_TUI: bool = false;

pub const EXAMPLE_CONFIG: &str = include_str!("../config.example.toml");

/// User configuration deserialized from `config.toml`.
/// All fields are optional so partial configs work cleanly.
#[derive(Debug, Default, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct UserConfig {
    pub ports: Option<String>,
    pub timeout: Option<u64>,
    pub concurrency: Option<usize>,
    pub format: Option<ExportFormat>,
    pub output_dir: Option<PathBuf>,
    pub tui: Option<bool>,
}

/// Final resolved settings after applying precedence:
/// CLI arguments > config.toml > built-in defaults.
#[derive(Debug, PartialEq, Eq)]
pub struct EffectiveConfig {
    pub targets: String,
    pub ports: String,
    pub timeout: u64,
    pub concurrency: usize,
    pub format: ExportFormat,
    pub output: Option<PathBuf>,
    pub output_dir: Option<PathBuf>,
    pub tui: bool,
}

/// Returns the platform-specific default config file path
/// (e.g. `~/.config/portscanner/config.toml` on Linux).
pub fn default_config_path() -> Result<PathBuf> {
    let base = dirs::config_dir()
        .ok_or_else(|| anyhow!("could not determine platform config directory"))?;
    Ok(base.join("portscanner").join("config.toml"))
}

/// Loads `UserConfig` from `path`.
/// If `required` is `false` and the file does not exist, returns `UserConfig::default()`.
/// On parse errors, returns a detailed error including the file path and line/column.
pub fn load_config(path: &Path, required: bool) -> Result<UserConfig> {
    if !path.exists() {
        if required {
            bail!("config file not found: {}", path.display());
        }
        return Ok(UserConfig::default());
    }

    let content = fs::read_to_string(path)
        .with_context(|| format!("failed to read config file {}", path.display()))?;

    parse_config_str(&content, path)
}

pub fn parse_config_str(content: &str, path: &Path) -> Result<UserConfig> {
    toml::from_str::<UserConfig>(content).map_err(|err| {
        let location = err
            .span()
            .map(|span| {
                let (line, col) = byte_offset_to_line_col(content, span.start);
                format!("line {}, column {}", line, col)
            })
            .unwrap_or_else(|| "unknown location".to_string());
        anyhow!(
            "invalid config file {} ({}): {}",
            path.display(),
            location,
            err.message()
        )
    })
}

fn byte_offset_to_line_col(content: &str, offset: usize) -> (usize, usize) {
    let clamped = offset.min(content.len());
    let prefix = &content[..clamped];
    let line = prefix.bytes().filter(|&b| b == b'\n').count() + 1;
    let col = match prefix.rfind('\n') {
        Some(pos) => prefix[pos + 1..].chars().count() + 1,
        None => prefix.chars().count() + 1,
    };
    (line, col)
}

/// Writes the commented example config to `path`.
/// Refuses to overwrite an existing file unless `force` is true.
pub fn generate_config_file(path: &Path, force: bool) -> Result<()> {
    if path.exists() && !force {
        bail!(
            "config file already exists at {} (use --force to overwrite)",
            path.display()
        );
    }

    if let Some(parent) = path.parent()
        && !parent.as_os_str().is_empty()
    {
        fs::create_dir_all(parent)
            .with_context(|| format!("failed to create config directory {}", parent.display()))?;
    }

    fs::write(path, EXAMPLE_CONFIG)
        .with_context(|| format!("failed to write config file {}", path.display()))?;
    Ok(())
}

/// Resolves effective runtime configuration with precedence:
/// CLI arguments > config file > built-in defaults.
pub fn resolve_effective_config(opts: &Opts, cfg: &UserConfig) -> Result<EffectiveConfig> {
    let targets = opts
        .targets
        .clone()
        .unwrap_or_else(|| DEFAULT_TARGETS.to_string());
    let ports = opts
        .ports
        .clone()
        .or_else(|| cfg.ports.clone())
        .unwrap_or_else(|| DEFAULT_PORTS.to_string());
    let timeout = opts.timeout.or(cfg.timeout).unwrap_or(DEFAULT_TIMEOUT_MS);
    let concurrency = opts
        .concurrency
        .or(cfg.concurrency)
        .unwrap_or(DEFAULT_CONCURRENCY);
    let format = opts.format.or(cfg.format).unwrap_or(DEFAULT_FORMAT);
    let tui = if opts.tui {
        true
    } else if opts.no_tui {
        false
    } else {
        cfg.tui.unwrap_or(DEFAULT_TUI)
    };

    if timeout == 0 {
        bail!("timeout must be greater than 0 ms");
    }
    if concurrency == 0 {
        bail!("concurrency must be greater than 0");
    }

    Ok(EffectiveConfig {
        targets,
        ports,
        timeout,
        concurrency,
        format,
        output: opts.output.clone(),
        output_dir: cfg.output_dir.clone(),
        tui,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use clap::Parser;

    #[test]
    fn example_config_parses_cleanly() {
        let parsed = parse_config_str(EXAMPLE_CONFIG, Path::new("config.example.toml")).unwrap();
        assert_eq!(parsed.ports.as_deref(), Some("80,443"));
        assert_eq!(parsed.timeout, Some(300));
        assert_eq!(parsed.concurrency, Some(200));
        assert_eq!(parsed.format, Some(ExportFormat::Txt));
        assert_eq!(parsed.output_dir, None);
        assert_eq!(parsed.tui, Some(false));
    }

    #[test]
    fn partial_config_falls_back_to_defaults() {
        let partial =
            parse_config_str("timeout = 500\nformat = \"html\"\n", Path::new("test.toml")).unwrap();
        let opts = Opts::parse_from(["portscanner"]);
        let eff = resolve_effective_config(&opts, &partial).unwrap();
        assert_eq!(eff.timeout, 500);
        assert_eq!(eff.format, ExportFormat::Html);
        assert_eq!(eff.ports, DEFAULT_PORTS);
        assert_eq!(eff.concurrency, DEFAULT_CONCURRENCY);
        assert!(!eff.tui);
    }

    #[test]
    fn cli_arguments_override_config_values() {
        let cfg = parse_config_str(
            r#"
ports = "22,80"
timeout = 500
concurrency = 50
format = "html"
tui = true
"#,
            Path::new("config.toml"),
        )
        .unwrap();

        let opts = Opts::parse_from([
            "portscanner",
            "-t",
            "192.0.2.1",
            "-p",
            "443",
            "--timeout",
            "100",
            "--concurrency",
            "10",
            "--format",
            "zip",
            "--no-tui",
        ]);

        let eff = resolve_effective_config(&opts, &cfg).unwrap();
        assert_eq!(eff.targets, "192.0.2.1");
        assert_eq!(eff.ports, "443");
        assert_eq!(eff.timeout, 100);
        assert_eq!(eff.concurrency, 10);
        assert_eq!(eff.format, ExportFormat::Zip);
        assert!(!eff.tui);
    }

    #[test]
    fn invalid_config_reports_file_and_line() {
        let err = parse_config_str(
            "ports = \"80\"\ntimeout = \"not-a-number\"\n",
            Path::new("/tmp/bad.toml"),
        )
        .unwrap_err();
        let msg = err.to_string();
        assert!(msg.contains("/tmp/bad.toml"), "missing path: {}", msg);
        assert!(msg.contains("line 2"), "missing line number: {}", msg);
    }

    #[test]
    fn unknown_config_field_is_rejected() {
        let err = parse_config_str("tmeout = 100\n", Path::new("typo.toml")).unwrap_err();
        assert!(err.to_string().contains("typo.toml"));
    }
}
