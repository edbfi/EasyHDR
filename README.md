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
  <img src="assets/readme/png/03-hdr-off.png" alt="EasyHDR at night: HDR is off and no app is running" width="400"/>
  <img src="assets/readme/png/04-hdr-on.png" alt="EasyHDR by day: HDR is on because an app is running" width="400"/>
</p>

The moon means that HDR is off, the sun that it is on. The tray icon shows the same.

## How It Works

EasyHDR checks the list of running processes every 100 ms on Windows 11 build 26100.4770 and later, and every 250 ms on older versions, where the check takes more CPU time. It does not check at all while no application is enabled. When a configured application starts, HDR is enabled on all capable displays. When the last monitored application closes, HDR is disabled 500 ms later, so that an application that restarts quickly does not make the displays flicker.

The application uses Windows Display Configuration APIs to control HDR state, with version-specific implementations for Windows 10, Windows 11, and Windows 11 24H2+.

## Installation

**Requirements:**
- Windows 10: 21H2 (Build 19044) or later
- Windows 11: 21H2 (Build 22000) or later
- HDR-capable display

To check a download before you run it, get `easyhdr.exe.mldsa87.sig` from the same release (0.3.0 and later) and the
[release public key](keys/release-mldsa87.pub.pem). With OpenSSL 3.5 or newer, replace `X.Y.Z` and run:

```sh
openssl pkeyutl -verify -rawin -pubin -inkey release-mldsa87.pub.pem -pkeyopt context-string:edbfi/EasyHDR/X.Y.Z/easyhdr.exe -in easyhdr.exe -sigfile easyhdr.exe.mldsa87.sig
```

**Steps:**
1. Download `easyhdr.exe` from the latest release on the [Releases](https://github.com/edbfi/EasyHDR/releases) page
2. Move it to a folder of your choice that you can write to, such as `C:\Apps\EasyHDR`, so that EasyHDR can update itself there
3. Run `easyhdr.exe`
4. On first launch, Windows Defender SmartScreen will appear - click "More info" then "Run anyway"
5. Click "Add program" and select one or more `.exe` files, or "Add Store app" for Microsoft Store and Xbox apps
6. Minimize EasyHDR to the tray, where it keeps running

Configuration is stored at `%APPDATA%\EasyHDR\config.json` and saved automatically.
If EasyHDR cannot read all of it, it keeps a copy as `config.json.bak` in the same folder before saving again.

## Updates

EasyHDR looks for a new release on GitHub when it starts and every six hours, and downloads it in the background. A small moon at the top of the window fills up meanwhile.

- The update installs itself once the window has been hidden in the tray, with none of your apps running, for 30 seconds. "Restart to update" does it at once. HDR stays on if one of your apps is running.
- Nothing is installed unless its size and SHA-256 digest match what GitHub reports for the release.
- If the new version does not start, the old one comes back, and the new one is not installed again by itself.
- With "Install updates automatically" switched off in the settings, EasyHDR only tells you about a new version, and you start the download and the installation.

During an update, there is a folder named `easyhdr.exe.update` next to `easyhdr.exe`. If the power fails at the worst moment and EasyHDR does not start any more, that folder has the previous version, `old.exe`: move it back to the place of `easyhdr.exe`.

## Notifications

EasyHDR can tell you when HDR switches on or off, and about updates. Both can be switched off in the settings. With both off, it does not tell you either whether an HDR display is connected. The notifications make no sound, replace earlier ones about the same thing, and disappear when EasyHDR exits.

Windows only shows the name and the icon of an app that it knows. So EasyHDR writes these before its first notification, and nothing before that:

- the registry key `HKEY_CURRENT_USER\Software\Classes\AppUserModelId\EasyHDR`, with the name and the path of the icon
- three small images in `%APPDATA%\EasyHDR\notifications`

To remove them, exit EasyHDR and delete both. Windows also keeps your choices for the notifications of EasyHDR, in `HKEY_CURRENT_USER\Software\Microsoft\Windows\CurrentVersion\Notifications\Settings\EasyHDR`.

## Logs

EasyHDR logs what it does, and why it switched HDR or did not, to `%APPDATA%\EasyHDR\app.log`. A full log file is kept as `app.log.1`, and older ones as `app.log.2` to `app.log.9`. Together they take up to 10 MB.

For a more detailed log, exit EasyHDR from its tray icon and start it from PowerShell:

```powershell
$env:RUST_LOG = "error,easyhdr=debug"
& "C:\path\to\easyhdr.exe"
```

With `trace` instead of `debug`, the log also has every check of the running processes. The next normal start uses the default again.

## First Time Setup

<p align="center">
  <a href="assets/readme/gif/01-launch-app.gif">
    <img src="assets/readme/gif/01-launch-app.gif" alt="Launch and SmartScreen" width="280"/>
  </a>
</p>

<p align="center">
  <em>Click any preview to view full size</em>
</p>

<p align="center">
  <sub>Passing the SmartScreen warning, which appears because the app has no Windows code signature</sub>
</p>

## Dependencies

**Core:**
- `slint` - GUI framework
- `windows` - Windows API bindings
- `serde` / `serde_json` - Configuration serialization
- `tracing` / `tracing-subscriber` - Logging
- `parking_lot` - Synchronization primitives

**Windows Integration:**
- `winreg` - Registry access for auto-start and the name in notifications
- `tray-icon` - System tray integration
- `rfd` - Native file dialogs
- `reqwest` and `sha2` - Downloading and verifying updates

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
