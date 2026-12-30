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

EasyHDR watches for the apps you add. When one starts, HDR turns on for all capable displays. When the last one closes, HDR turns off again.

## Installation

Requires 64-bit Windows 10 21H2 or later, or Windows 11, and an HDR-capable display.

1. Download `easyhdr.exe` from the [latest release](https://github.com/edbfi/EasyHDR/releases/latest).
2. Move it to a folder you can write to, such as `C:\Apps\EasyHDR`, so that it can update itself.

## First Time Setup

<p align="center">
  <img src="assets/readme/gif/01-launch-app.gif" alt="Passing the SmartScreen warning" width="280"/>
</p>

1. Run `easyhdr.exe`. If SmartScreen appears, click "More info", then "Run anyway". The app has no Windows code signature.
2. Click "Add program" for `.exe` files, or "Add Store app" for Microsoft Store and Xbox apps.
3. Minimize EasyHDR to the tray, where it keeps running.

Settings and logs are in `%APPDATA%\EasyHDR`.

## License

[AGPL-3.0-or-later](LICENSE). Third-party components keep their own licenses.
