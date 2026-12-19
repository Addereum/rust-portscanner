# rupos (Rust Port Scanner)

**A fast async port scanner with interactive TUI, CIDR support, service/banner detection, user configuration, and TXT/HTML/JSON/ZIP export.**  
Rust · tokio (async) · clap for CLI · ipnet for CIDR · ratatui + crossterm for TUI · zip + serde_json for export · serde + toml for configuration.

---

## Features

- Concurrent async TCP connect scan (`tokio`) with once-per-host DNS resolution
- Single hosts, comma-separated targets, and CIDR subnets (e.g. `192.0.2.0/28`)
- Port lists, ranges (`22,80,8000-8100`), and `--top-ports <N>` presets (Top 100 common TCP ports)
- Built-in service name lookup (`ssh`, `http`, `https`, `postgres`, `redis`, ...) and optional `--banner` grabbing
- Filter to open ports only (`-O` / `--open-only`) and optional `--no-export` mode
- IPv4 / IPv6 ready
- Configurable timeout and concurrency (`--timeout`, `--concurrency`)
- Interactive TUI with branding header (version & author), multi-select export formats (`Space` / `a`), live progress bar, color-coded scrollable scan log (`PgUp`/`PgDn`), option toggles (`Ctrl+O`/`Ctrl+B`/`Ctrl+E`), and panic-safe terminal restoration
- Export to `txt`, `html`, `json`, or `zip` with custom output path (`-o` / `--output`) or derived filenames
- TOML user configuration (`~/.config/rupos/config.toml`) with `--generate-config`

---

## Installation

### Cargo (crates.io — Linux, macOS, Windows)
```bash
cargo install rupos
```

Prebuilt binaries, packages, and `SHA256SUMS.txt` for **Linux (`x86_64`, `aarch64`, `armv7`, static `musl`)**, **Arch Linux / Omarchy**, **Debian / Ubuntu**, **Fedora / RHEL / openSUSE**, **Android (Termux)**, **macOS (Apple Silicon & Intel)**, and **Windows (`x86_64` & `ARM64`)** are available on the [GitHub Releases](https://github.com/Addereum/rust-portscanner/releases/latest) page.

### Arch Linux / Omarchy
Install the prebuilt `.pkg.tar.zst` from the latest release:
```bash
sudo pacman -U rupos-*-x86_64.pkg.tar.zst
```
Or build directly from source using [packaging/arch/PKGBUILD](packaging/arch/PKGBUILD):
```bash
cd packaging/arch
makepkg -si
```

### Debian / Ubuntu
```bash
sudo dpkg -i rupos_*_amd64.deb
```

### Fedora / RHEL / openSUSE
```bash
sudo dnf install ./rupos-*.x86_64.rpm
```

### Alpine Linux / Static Binary (`musl`)
Download `rupos-x86_64-unknown-linux-musl.tar.gz` or `rupos-aarch64-unknown-linux-musl.tar.gz` from the latest release and extract `rupos`.

### Linux AppImage
```bash
chmod +x Rupos-x86_64.AppImage
./Rupos-x86_64.AppImage --help
```

### Android (Termux / CLI)
Download `rupos-aarch64-linux-android.tar.gz` from the latest release, extract it inside Termux, and move `rupos` to `$PREFIX/bin/`:
```bash
tar -xzf rupos-aarch64-linux-android.tar.gz
mv rupos "$PREFIX/bin/"
rupos --help
```
*(No root required — `rupos` uses standard TCP connect sockets.)*

### macOS (Apple Silicon & Intel)
Download `rupos-aarch64-apple-darwin.tar.gz` (Apple Silicon) or `rupos-x86_64-apple-darwin.tar.gz` (Intel) from the latest release:
```bash
tar -xzf rupos-aarch64-apple-darwin.tar.gz
sudo mv rupos /usr/local/bin/
```

### Windows (`x86_64` & `ARM64`)
Download `rupos-x86_64.exe` / `rupos-x86_64-pc-windows-gnu.zip` or `rupos-aarch64.exe` / `rupos-aarch64-pc-windows-msvc.zip` from the latest release and add it to your `PATH`.

### Build from Source
**Requirements:** Rust `1.100.1` or newer (pinned via `rust-toolchain.toml`, Edition 2024) and `cargo`.
```bash
git clone https://github.com/Addereum/rust-portscanner
cd rust-portscanner
cargo install --path .
```

---

## Configuration

`rupos` supports an optional TOML configuration file at the platform-specific config location:

- **Linux:** `~/.config/rupos/config.toml` (or `$XDG_CONFIG_HOME/rupos/config.toml`)
- **macOS:** `~/Library/Application Support/rupos/config.toml`
- **Windows:** `%APPDATA%\rupos\config.toml`

Generate a commented starter config:
```bash
rupos --generate-config
# Overwrite an existing config:
rupos --generate-config --force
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
rupos --help
```

### Simple Scan
```bash
rupos -t 127.0.0.1 -p 22,80
```

### Multiple Targets, CIDR Subnets, and Port Ranges
```bash
rupos --targets 192.0.2.0/28,example.com --ports 22,80,443,8000-8100
```

### Custom Timeout and Concurrency
```bash
rupos -t example.com -p 1-1024 --timeout 200 --concurrency 200
```

### Top 20 Common Ports, Open Only, with Banners (no file export)
```bash
rupos -t 127.0.0.1 --top-ports 20 -O --banner --no-export
```

### Interactive TUI Mode
```bash
rupos --tui --targets 192.0.2.1 --top-ports 100
```

### Export Results (`txt`, `html`, `json`, `zip`)
```bash
rupos --targets example.com --ports 80,443 --format json -o ./reports/
rupos --targets example.com --ports 80,443 --format zip -o ./reports/
```

---

## Development & Debugging

```bash
cargo fmt --check
cargo clippy --all-targets --all-features -- -D warnings
cargo test
cargo run -- -t 127.0.0.1 -p 22,80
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
