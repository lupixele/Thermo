# Thermo

> A lightweight, native Windows 11 hardware monitor AppBar dock — available as a **366 KB standalone Rust edition (`ThermoRust`)**, a **standalone WinUI 3 edition (`ThermoDock`)**, and the original **PowerToys Command Palette extension (`Thermo`)**.

Monitors CPU/GPU temperatures, clocks, Lenovo LOQ/Legion fan RPMs, RAM/VRAM usage, and live network speeds with authentic Segoe Fluent Icons and taskbar-matched Acrylic/Mica themes — no PowerToys required.

---

## Editions

| Edition | Folder | Tech Stack | Size / Footprint |
|---|---|---|---|
| **Thermo Rust Edition (Recommended)** | `ThermoRust/` | Rust + Win32 AppBar + Direct2D / DirectWrite / DirectComposition | **366 KB** single `.exe` (`~2.15 MB` installer) |
| **ThermoDock (Standalone C#)** | `ThermoDock/` | .NET 10 + WinUI 3 + `LibreHardwareMonitorLib` | Self-contained WinAppSDK + integrated `--helper` |
| **Command Palette Extension (Legacy)** | `Thermo/` + `ThermoHelper/` | PowerToys Command Palette out-of-process COM extension | Requires PowerToys + `.NET 10` |

---

## Features (`ThermoRust v1.0.0`)

- **Taskbar-Matched Windows 11 Backdrops**: Supports **Acrylic**, **Mica**, **Mica Alt**, and **Transparent** with automatic Windows light/dark theme switching.
- **Linked Hardware Metrics** (with detailed subtext & thermal color highlights):
  - **CPU Core / CPU Avg**: Package & average temperature + CPU Fan RPM (`LENOVO_OTHER_METHOD` / `LENOVO_GAMEZONE_DATA` / ACPI via `--helper`)
  - **CPU Usage**: Processor load (`GetSystemTimes`) + live CPU clock (`GHz` via `CallNtPowerInformation`)
  - **GPU Core**: Graphics temperature (`nvml.dll`) + GPU Fan RPM
  - **GPU Usage**: Graphics core load + GPU clock (`MHz`)
  - **RAM**: Physical memory in use (`GlobalMemoryStatusEx`) + live **VRAM** (`used / total GB` via `nvmlDeviceGetMemoryInfo`)
  - **Download & Upload**: Real-time hardware-NIC speed (`Kbps` / `Mbps` via per-LUID `GetIfTable2`, excluding virtual/VPN adapters) + rolling **15-minute `Max:` peak**
- **Hybrid Edit Mode**: Right-click → **Edit** (or double-click / `Esc`) to organize metrics across **Left (`Start`)**, **Center**, and **Right (`End`)** `+` zones or drag freely anywhere on the bar without overlaps.
- **Interactive Acrylic Telemetry Flyout**: Click any metric block for a live-updating telemetry summary card and one-click helper setup.
- **Native Windows Integration**:
  - Multi-monitor **Display** selector, **Top / Bottom / Left / Right** edge docking, **Default / Compact** sizing, and **Start with Windows** toggle.
  - Smooth cubic ease-out **Auto-Hide** and fullscreen-aware Z-order handling (automatically hides for fullscreen games/videos while staying visible during `Alt+Tab` and `Win+Tab`).
  - Integrated **`--helper`** scheduled task (`ThermoHardwareHelper`) for zero-UAC background WMI/sensor polling.

---

## Installation

### Prebuilt Release (Recommended)
Download from the [**Thermo Rust Edition v1.0.0 Release**](https://github.com/lupixele/Thermo/releases/tag/rust-v1.0.0):
- **Installer**: `Thermo-Rust-Setup-1.0.0-x64.exe` (installs to Program Files, optionally sets up logon autostart and the elevated `--helper` task)
- **Portable**: `thermo-rust.exe` (single standalone executable — run anywhere, right-click → **Enable CPU & Fan Sensor Helper** for CPU temps & Lenovo fan RPMs)

---

## Building from Source

### 1. Rust Edition (`ThermoRust`)
Prerequisites: Rust (`stable-x86_64-pc-windows-msvc`), Windows 11 SDK / MSVC Build Tools, and optionally [Inno Setup 6](https://jrsoftware.org/isinfo.php) for the installer.

```powershell
cd ThermoRust
cargo build --release
```

Output binary: `ThermoRust\target\release\thermo-rust.exe`

To compile the Windows Setup installer:
```powershell
ISCC.exe setup-rust.iss
```

### 2. Standalone C# Edition (`ThermoDock`) & Command Palette Extension (`Thermo.sln`)
Prerequisites: .NET 10 SDK.

```powershell
dotnet build ThermoDock\ThermoDock.csproj -c Release -p:Platform=x64
```

Or build the full solution:
```powershell
dotnet build Thermo.sln -c Release -p:Platform=x64
```

---

## Architecture

- **`ThermoRust/`**: Native Win32 AppBar + Direct3D11/Direct2D/DirectComposition dock (`main.rs`, `renderer.rs`, `backdrop.rs`, `sensors.rs`, `settings.rs`) with built-in `--helper` WMI pipe/JSON server (`\\.\pipe\ThermoCpuPipe`).
- **`ThermoDock/`**: Standalone WinUI 3 AppBar dock bundling `LibreHardwareMonitorLib` and integrated `--helper` mode in a single package.
- **`Thermo/` & `ThermoHelper/`**: Original PowerToys Command Palette extension (`Microsoft.CommandPalette.Extensions`) and companion elevated helper.

---

## License

[MIT License](LICENSE) © 2026 lupixele
