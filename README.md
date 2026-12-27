<p align="center">
  <img src="assets/svg/easyhdr-logo.svg" alt="EasyHDR logo" width="160" height="160">
</p>

<h1 align="center">EasyHDR</h1>

<p align="center">
  <strong>Automatically enable HDR for selected Windows applications.</strong>
</p>

<p align="center">
  <a href="https://github.com/edbfi/EasyHDR/blob/main/LICENSE"><img src="https://img.shields.io/badge/license-AGPL--3.0--or--later-blue?style=flat" alt="License: AGPL-3.0-or-later"></a>
  <a href="https://github.com/slint-ui/slint" title="Slint source repository"><img src="https://img.shields.io/badge/Slint-2379F4?style=flat" alt="Slint"></a>
  <a href="https://github.com/rust-lang/rust" title="Rust source repository"><img src="https://img.shields.io/badge/Rust-000000?style=flat&amp;logo=rust&amp;logoColor=white" alt="Rust"></a>
  <a href="https://github.com/edbfi/EasyHDR/actions/workflows/ci.yml?query=branch%3Amain"><img src="https://img.shields.io/github/actions/workflow/status/edbfi/EasyHDR/ci.yml?branch=main&amp;event=push&amp;label=CI&amp;style=flat" alt="CI"></a>
</p>

<p align="center">
  <a href="https://github.com/edbfi/EasyHDR/releases"><img src="https://img.shields.io/github/v/tag/edbfi/EasyHDR?sort=semver&amp;style=flat" alt="GitHub tag (SemVer)"></a>
</p>

A lightweight Windows utility that automatically enables HDR when you launch configured applications and disables it when you close them.

## Preview

<p align="center">
  <a href="assets/readme/png/05-application-added.png">
    <img src="assets/readme/png/05-application-added.png" alt="Application Added" width="400"/>
  </a>
  <a href="assets/readme/png/06-settings-window.png">
    <img src="assets/readme/png/06-settings-window.png" alt="Settings Window" width="400"/>
  </a>
</p>

<p align="center">
  <em>Click any preview to view full size</em>
</p>

## How It Works

EasyHDR checks the list of running processes every 100 ms on Windows 11 build 26100.4770 and later, and every 250 ms on older versions, where the check takes more CPU time. It does not check at all while no application is enabled. When a configured application starts, HDR is enabled on all capable displays. When the last monitored application closes, HDR is disabled, but not within 500 ms of the last switch, so that an application that restarts quickly does not make the displays flicker.

The application uses Windows Display Configuration APIs to control HDR state, with version-specific implementations for Windows 10, Windows 11, and Windows 11 24H2+.

## Installation

**Requirements:**
- Windows 10: 21H2 (Build 19044) or later
- Windows 11: 21H2 (Build 22000) or later
- HDR-capable display

**Steps:**
1. Download the latest release from the [Releases](https://github.com/edbfi/EasyHDR/releases) page
2. Extract `easyhdr.exe` to a folder of your choice
3. Run `easyhdr.exe`
4. On first launch, Windows Defender SmartScreen will appear - click "More info" then "Run anyway"
5. Click "Add Application" and select the `.exe` files you want to monitor
6. Minimize to system tray

Configuration is stored at `%APPDATA%\EasyHDR\config.json` and saved automatically.
If EasyHDR cannot read all of it, it keeps a copy as `config.json.bak` in the same folder before saving again.

## First Time Setup

<p align="center">
  <a href="assets/readme/gif/01-launch-app.gif">
    <img src="assets/readme/gif/01-launch-app.gif" alt="Launch and SmartScreen" width="280"/>
  </a>
  <a href="assets/readme/gif/02-add-application.gif">
    <img src="assets/readme/gif/02-add-application.gif" alt="Adding Applications" width="280"/>
  </a>
</p>

<p align="center">
  <em>Click any preview to view full size</em>
</p>

<p align="center">
  <sub><strong>Launch:</strong> Bypassing SmartScreen warning (unsigned app)</sub><br>
  <sub><strong>Add Application:</strong> Adding applications to monitor</sub>
</p>

## Dependencies

**Core:**
- `slint` - GUI framework
- `windows` - Windows API bindings
- `serde` / `serde_json` - Configuration serialization
- `tracing` / `tracing-subscriber` - Logging
- `parking_lot` - Synchronization primitives

**Windows Integration:**
- `winreg` - Registry access for auto-start
- `tray-icon` - System tray integration
- `rfd` - Native file dialogs
- `tauri-winrt-notification` - Toast notifications
- `reqwest` - Update checking

## Development

### Performance Benchmarking

Baseline performance metrics (measured with Criterion on release builds):

- **Config Serialization**: ~20 µs
- **Config Deserialization**: ~35 µs
- **Config Round Trip**: ~55 µs
- **HDR State Detection**: Platform-dependent (Windows only)

Run benchmarks: `cargo bench`

To detect performance regressions, compare new benchmark results against these baselines. Criterion automatically tracks changes between runs and flags statistically significant regressions (>5% slower).

### Fuzzing

Three fuzz targets are available to test robustness:

1. **`fuzz_config_json`** - Tests configuration JSON parsing for crashes/panics
2. **`fuzz_process_name`** - Tests process name extraction from arbitrary paths
3. **`fuzz_process_list`** - Tests parsing the list of running processes for crashes/panics

**Running fuzzing targets:**

```bash
# Install cargo-fuzz (requires nightly)
cargo install cargo-fuzz

# Run a specific fuzz target for 60 seconds
cargo +nightly fuzz run fuzz_config_json -- -max_total_time=60

# Run all targets sequentially
cargo +nightly fuzz run fuzz_config_json -- -max_total_time=60
cargo +nightly fuzz run fuzz_process_name -- -max_total_time=60
cargo +nightly fuzz run fuzz_process_list -- -max_total_time=60
```

## License

Original EasyHDR code is licensed under the GNU Affero General Public License, version 3 or (at your option) any later version (AGPL-3.0-or-later). See [LICENSE](LICENSE) for the full license text. Third-party components retain their respective licenses and notices.
