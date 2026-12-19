# portscanner

**A fast async port scanner with interactive TUI, CIDR support, user configuration, and TXT/HTML/ZIP export.**  
Rust · tokio (async) · clap for CLI · ipnet for CIDR · ratatui + crossterm for TUI · zip for archive export · serde + toml for configuration.

---

## Features

- Concurrent async TCP connect scan (`tokio`)
- Single hosts, comma-separated targets, and CIDR subnets (e.g. `192.0.2.0/28`)
- Port lists and ranges (e.g. `22,80,8000-8100`)
- IPv4 / IPv6 ready
- Configurable timeout and concurrency (`--timeout`, `--concurrency`)
- Interactive TUI with live scan log panel and panic-safe terminal restoration
- Export to `txt`, `html`, or `zip` with custom output path (`-o` / `--output`) or derived filenames
- TOML user configuration (`~/.config/portscanner/config.toml`) with `--generate-config`

---

## Installation

### Requirements
- Rust `1.100.1` or newer (pinned via `rust-toolchain.toml`, Edition 2024)
- `cargo`

### Clone Repository
```bash
git clone https://github.com/Addereum/rust-portscanner
cd rust-portscanner
```

### Build (Debug)
```bash
cargo build
```

### Build (Release)
```bash
cargo build --release
```
Binary is written to `target/release/portscanner`.

### Install (global)
```bash
cargo install --path .
```

---

## Configuration

`portscanner` supports an optional TOML configuration file at the platform-specific config location:

- **Linux:** `~/.config/portscanner/config.toml` (or `$XDG_CONFIG_HOME/portscanner/config.toml`)
- **macOS:** `~/Library/Application Support/portscanner/config.toml`
- **Windows:** `%APPDATA%\portscanner\config.toml`

Generate a commented starter config:
```bash
portscanner --generate-config
# Overwrite an existing config:
portscanner --generate-config --force
```

See [config.example.toml](config.example.toml) for all supported fields and defaults.

### Precedence
1. **CLI arguments** (highest priority)
2. **User config file** (`config.toml` or `--config <PATH>`)
3. **Built-in defaults** (`ports = "80,443"`, `timeout = 300`, `concurrency = 200`, `format = "txt"`, `tui = false`)

> Scan targets (`-t` / `--targets`) are intentionally CLI-only (defaulting to `127.0.0.1`) so you cannot accidentally scan unintended hosts from a stale config file.

---

## Examples

### Show Help
```bash
portscanner --help
```

### Simple Scan
```bash
portscanner -t 127.0.0.1 -p 22,80
```

### Multiple Targets, CIDR Subnets, and Port Ranges
```bash
portscanner --targets 192.0.2.0/28,example.com --ports 22,80,443,8000-8100
```

### Custom Timeout and Concurrency
```bash
portscanner -t example.com -p 1-1024 --timeout 200 --concurrency 200
```

### Interactive TUI Mode
```bash
portscanner --tui --targets 192.0.2.1 --ports 1-1024
```

### Export Results (txt, html, zip)
```bash
portscanner --targets example.com --ports 80,443 --format zip -o ./reports/
```

---

## Development & Debugging

### Tests
```bash
cargo test
```

### Formatting
```bash
cargo fmt
```

### Lint / Clippy
```bash
cargo clippy --all-targets --all-features -- -D warnings
```

### Debug Run
```bash
cargo run -- -t 127.0.0.1 -p 22,80
```

---

## Packaging / Debian

With `cargo-deb`:
```bash
cargo install cargo-deb
cargo build --release
cargo deb --target x86_64-unknown-linux-gnu
```

---

## Security & Liability

Only scan networks for which you have explicit permission.  
Unauthorized scanning may be illegal in many jurisdictions.  
The author accepts no liability or warranty.

---

## License

GPL-3.0 (see `LICENSE` file).
- GPL-3.0: Copyleft — requires derivative works to remain open source when distributed.

---

## Contribution

1. Fork the repository
2. Create a branch named `feature/...` or `fix/...`
3. Commit with a clear message
4. Open a Pull Request

Please run `cargo fmt`, `cargo clippy --all-targets --all-features -- -D warnings`, and `cargo test` before submitting.

---

## Contact

Lukas Roß <contact@lukas-ross.de>
