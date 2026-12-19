<div align="center">

<img src="iconps.png" alt="rupos logo" width="96" />

# rupos

**RUst POrt Scanner** — a fast, async TCP port scanner with an interactive TUI, CIDR support, service & banner detection, TOML user configuration, and TXT/HTML/JSON/ZIP export.

[![CI](https://github.com/Addereum/rust-portscanner/actions/workflows/main.yml/badge.svg)](https://github.com/Addereum/rust-portscanner/actions/workflows/main.yml)
[![Crates.io Version](https://img.shields.io/crates/v/rupos?color=fc8d62&logo=rust)](https://crates.io/crates/rupos)
[![Crates.io Downloads](https://img.shields.io/crates/d/rupos?color=informational)](https://crates.io/crates/rupos)
[![GitHub Release](https://img.shields.io/github/v/release/Addereum/rust-portscanner?color=brightgreen)](https://github.com/Addereum/rust-portscanner/releases/latest)
[![Rust 1.100.1+](https://img.shields.io/badge/rust-1.100.1%2B-orange.svg?logo=rust)](rust-toolchain.toml)
[![License: GPL-3.0](https://img.shields.io/badge/license-GPL--3.0-blue.svg)](LICENSE)

[Installation](#-installation) · [Features](#-features) · [TUI Mode](#-interactive-tui) · [Configuration](#-configuration) · [Examples](#-examples) · [Releases](https://github.com/Addereum/rust-portscanner/releases/latest)

</div>

---

## 💬 Why I Built This (and Yes, It's Alive!)

I originally started **rupos** (back then simply `rust-portscanner`) as a hands-on project to dive deeper into Rust, async networking with `tokio`, and building terminal interfaces with `ratatui` — while ending up with a genuinely fast, self-contained port scanner I actually enjoy using.

If you noticed a longer quiet stretch in the commit history: there's no dramatic reason — I simply didn't have the time or motivation for a while. **The project is definitely not dead!** It recently got a full overhaul (renamed to `rupos`, rewritten async TUI with multi-select export, user config support, service/banner detection, crates.io publishing, and automated builds for Linux, Arch/Omarchy, macOS, Windows, and Android/Termux).

---

## ✨ Features

| Category | Capabilities |
| :--- | :--- |
| **Async Scanner** | High-concurrency TCP connect scanning (`tokio`) with once-per-host DNS resolution & IPv4/IPv6 support |
| **Flexible Targets** | Single hosts, comma-separated targets, and CIDR subnets (e.g. `192.0.2.0/28`) |
| **Smart Port Selection** | Port lists, ranges (`22,80,8000-8100`), and curated `--top-ports <1..=100>` presets |
| **Service & Banners** | Built-in well-known service detection (`ssh`, `http`, `postgres`, `redis`, …) + optional `--banner` grabbing |
| **Filtering & Control** | `--open-only` (`-O`), `--no-export`, configurable `--timeout` and `--concurrency` |
| **Multi-Format Export** | Export to `txt`, `html`, `json`, or `zip` (all formats bundled) with `-o`/`--output` or target-derived filenames |
| **Interactive TUI** | Rounded two-column UI, multi-select export formats, live progress bar, color-coded scrollable logs, panic-safe terminal restore |
| **User Config** | Platform-native TOML config (`~/.config/rupos/config.toml`) with `--generate-config` and clear CLI > Config > Default precedence |

---

## 🖥️ Interactive TUI

Start the interactive terminal UI with `rupos --tui`:

| Shortcut | Action |
| :--- | :--- |
| `Tab` / `Shift+Tab` | Switch focus between Target, Ports, and Export Formats |
| `↑` / `↓` | Move cursor in Export Formats |
| `Space` | Toggle export format on/off (**multi-select** supported!) |
| `a` | Toggle all export formats |
| `Ctrl+O` | Toggle **open ports only** |
| `Ctrl+B` | Toggle **banner grabbing** |
| `Ctrl+E` | Toggle **export on/off** |
| `Enter` | Start scan & export all selected formats |
| `PgUp` / `PgDn` / `Home` / `End` | Scroll through the color-coded live scan log |
| `Esc` / `Ctrl+C` | Abort scan / exit cleanly |

---

## 📦 Installation

### Cargo (crates.io — Linux, macOS, Windows)
```bash
cargo install rupos
```

### Prebuilt Binaries & Packages
Download ready-to-use binaries, packages, and `SHA256SUMS.txt` from the [GitHub Releases](https://github.com/Addereum/rust-portscanner/releases/latest) page:

| Platform | Package / Artifact | Install Command |
| :--- | :--- | :--- |
| **Arch Linux / Omarchy** | `rupos-*-x86_64.pkg.tar.zst` | `sudo pacman -U rupos-*-x86_64.pkg.tar.zst` *(or `cd packaging/arch && makepkg -si`)* |
| **Debian / Ubuntu** | `rupos_*_amd64.deb` | `sudo dpkg -i rupos_*_amd64.deb` |
| **Fedora / RHEL / openSUSE** | `rupos-*.x86_64.rpm` | `sudo dnf install ./rupos-*.x86_64.rpm` |
| **Alpine / Static Linux** | `rupos-*-unknown-linux-musl.tar.gz` | Extract `rupos` (`x86_64` & `aarch64`, zero glibc dependency) |
| **Linux Portable** | `Rupos-x86_64.AppImage` | `chmod +x Rupos-x86_64.AppImage && ./Rupos-x86_64.AppImage --help` |
| **Linux ARM** | `rupos-aarch64-*` / `rupos-armv7-*` | Extract `rupos` for Raspberry Pi & ARM servers |
| **Android (Termux)** | `rupos-aarch64-linux-android.tar.gz` | `tar -xzf rupos-aarch64-linux-android.tar.gz && mv rupos "$PREFIX/bin/"` *(no root needed)* |
| **macOS** | `rupos-{aarch64,x86_64}-apple-darwin.tar.gz` | `tar -xzf rupos-*.tar.gz && sudo mv rupos /usr/local/bin/` |
| **Windows** | `rupos-{x86_64,aarch64}.exe` / `.zip` | Download `.exe` / `.zip` and add to `PATH` |

### Build from Source
**Requirements:** Rust `1.100.1+` (pinned in [rust-toolchain.toml](rust-toolchain.toml), Edition 2024) and `cargo`.
```bash
git clone https://github.com/Addereum/rust-portscanner
cd rust-portscanner
cargo install --path .
```

---

## ⚙️ Configuration

`rupos` supports an optional TOML configuration file at the standard platform location:

- **Linux:** `~/.config/rupos/config.toml` (or `$XDG_CONFIG_HOME/rupos/config.toml`)
- **macOS:** `~/Library/Application Support/rupos/config.toml`
- **Windows:** `%APPDATA%\rupos\config.toml`

Generate a commented starter config:
```bash
rupos --generate-config
# Overwrite an existing config:
rupos --generate-config --force
```

See [config.example.toml](config.example.toml) for all supported keys and defaults.

### Precedence
1. **CLI arguments** (highest priority)
2. **User config file** (`config.toml` or `--config <PATH>`)
3. **Built-in defaults** (`ports = "80,443"`, `timeout = 300`, `concurrency = 200`, `format = "txt"`, `tui = false`)

> Scan targets (`-t` / `--targets`) are intentionally CLI-only (defaulting to `127.0.0.1`) so you cannot accidentally scan unintended hosts from a stale config file.

---

## 🚀 Examples

```bash
# Show all CLI flags
rupos --help

# Quick scan on localhost
rupos -t 127.0.0.1 -p 22,80,443

# Top 20 common ports, open only, with banner grabbing, no file export
rupos -t 127.0.0.1 --top-ports 20 -O --banner --no-export

# Scan a CIDR subnet + hostname with custom timeout and concurrency
rupos --targets 192.0.2.0/28,example.com --ports 22,80,443,8000-8100 --timeout 200 --concurrency 200

# Export structured JSON or a ZIP bundle (TXT + HTML + JSON)
rupos -t example.com --top-ports 50 --format json -o ./reports/
rupos -t example.com --top-ports 50 --format zip -o ./reports/

# Launch interactive TUI prefilled with target & ports
rupos --tui -t 192.0.2.1 --top-ports 100
```

---

## 🛠️ Development

```bash
cargo fmt --check
cargo clippy --all-targets --all-features -- -D warnings
cargo test
cargo run -- -t 127.0.0.1 -p 22,80 --no-export
```

---

## ⚠️ Security & Liability

Only scan networks and hosts for which you have explicit permission.  
Unauthorized port scanning may be illegal in your jurisdiction.  
The author accepts no liability or warranty.

---

## 📄 License

Licensed under **GPL-3.0** — see [LICENSE](LICENSE) for details.

---

## 🤝 Contributing

1. Fork the repository
2. Create a branch (`feature/...` or `fix/...`)
3. Make sure `cargo fmt --check`, `cargo clippy --all-targets --all-features -- -D warnings`, and `cargo test` pass
4. Open a Pull Request

---

## 📬 Contact

**Lukas Roß** — [contact@lukas-ross.de](mailto:contact@lukas-ross.de) · [lukas-ross.de](https://lukas-ross.de)
