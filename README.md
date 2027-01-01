<p align="center"><img src="docs/images/banner.svg" width="100%" alt="Rusty Tally: Calculate costs and conversions from selected amounts"></p>
<h1 align="center"><img src="docs/images/icon.svg" width="40" height="40" align="middle" alt=""> Rusty Tally</h1>
<p align="center">
  <a href="https://github.com/rusty-win-tools/Tally/actions/workflows/windows.yml"><img src="https://github.com/rusty-win-tools/Tally/actions/workflows/windows.yml/badge.svg?branch=main" alt="Windows CI and release"></a>
  <a href="https://github.com/rusty-win-tools/Tally/actions/workflows/security.yml"><img src="https://github.com/rusty-win-tools/Tally/actions/workflows/security.yml/badge.svg?branch=main" alt="Repository security"></a>
  <a href="LICENSE"><img src="https://img.shields.io/badge/license-MIT-blue" alt="MIT license"></a>
</p>
<p align="center"><a href="#windows-downloads">Install</a> &middot; <a href="#build-an-estimate">Build an estimate</a> &middot; <a href="#build">Build</a> &middot; <a href="https://github.com/rusty-win-tools/Tally/blob/main/docs/images/icon.ico?raw=true">Windows icon</a></p>

Collect prices from different apps and compare what you pay up front, per
month and over the first year. Tally works locally on Windows 10 and 11.

## Windows downloads

Choose the download that matches **Settings > System > About > System type**. No GitHub account is required.

| Your PC | Installer | Portable |
| --- | --- | --- |
| Intel or AMD (x64) | [Install x64](https://github.com/rusty-win-tools/Tally/releases/latest/download/Tally-windows-x64.msi) | [x64 ZIP](https://github.com/rusty-win-tools/Tally/releases/latest/download/Tally-windows-x64.zip) |
| Windows on Arm (ARM64) | [Install ARM64](https://github.com/rusty-win-tools/Tally/releases/latest/download/Tally-windows-arm64.msi) | [ARM64 ZIP](https://github.com/rusty-win-tools/Tally/releases/latest/download/Tally-windows-arm64.zip) |

- **Installer:** Close the app before updating. Run the MSI, then open **Rusty Tally** from Start. It installs for your account only. Uninstall in **Settings > Apps** without removing your data or portable copies.
- **Portable:** Extract the **entire ZIP** into a new folder and run `Tally.exe`. Keep `rusty-tally-engine.exe`, the runtime, resources and subfolders together.

Both formats contain the WinUI 3 app, its local Rust engine, .NET and the Windows App SDK.
`Tally.exe` alone is not a portable copy. To check the download in PowerShell, run
`Get-FileHash .\Tally-windows-x64.msi -Algorithm SHA256`, replacing the filename with your MSI or ZIP.
Compare the hash with the entry in [SHA256SUMS.txt](https://github.com/rusty-win-tools/Tally/releases/latest/download/SHA256SUMS.txt) from the same release.

## App updates

**App updates > Check for updates** compares this copy with the latest stable release on GitHub.
Turn on **Check automatically** for daily checks while the app is open and an in-app notice for each new version.
Checks are optional and off by default. They request only this app's public release address, never upload
your files or install anything. Check preferences and results are saved locally.

## Worksets and offline guide

Open **Worksets** from the sidebar or press **Ctrl+Alt+J**. Search page names,
saved worksets and the built-in guide. Press Enter to open the first matching page.
Choose **Build**, add pages in the order you use them, rearrange the steps and
save a named workset. Reopen it under **Saved** and choose a step to go there.
Press **Ctrl+Alt+J** again to pick up at the next step. A step changes the view;
it never automatically runs a command. Up to 24 worksets are stored locally in
`worksets.txt` alongside appearance settings.

To reuse inputs, drop them into the app first. **Attach last drop** adds up to
64 local paths to a draft. Saving records the paths in plain text, not the files
or unsaved changes. Review the list and use **Open inputs in this view** to send
it through the normal drop handler. Existing format and item limits still apply.
Removing a workset never removes source files.

## Build an estimate

1. Choose **Rates** to set the reporting currency. Enter each exchange rate
   as the value of *one foreign unit* in the reporting currency. There is no
   rate feed. Changing the reporting currency clears old rates after confirmation,
   not the currencies of individual items.
2. Use **+ Line** to type a price or **Add prices** to paste text and choose
   **Find prices**. Drop a PNG, JPEG, WebP or BMP, or press **Ctrl+Alt+Y**
   while Tally is running. **F8** works in the window. Drag over a region
   on screen; Escape cancels. Windows OCR needs an installed OCR language.
3. Correct the preview before adding. Hover an item to see its source line.
   The parser suggests periods from English labels like `$65 / month`,
   `EUR 9,50 yearly` or `USD 250 once`; unmarked numbers use the reporting
   currency. Check numbers, punctuation, IDs, quantities and dates, especially
   after OCR. Use negative amounts for credits. Uncheck rows to exclude them.
4. Set **Tax %** and choose taxable rows. Tally converts each payment including
   quantity, then rounds to cents and applies tax rounded to cents. Daily,
   weekly, monthly and quarterly charges use 365, 52, 12 and 4 payments per
   year. Monthly equivalent excludes one-time amounts. Missing rates and
   invalid amounts pause totals rather than silently skipping items.
5. **Copy table** pastes into Excel; **Export CSV** writes a UTF-8 spreadsheet
   with included lines and totals. **Ctrl+S** saves a new editable JSON file;
   **Ctrl+O** or a file drop reopens one. Choose a new filename each time;
   existing files are not replaced. Pending imports are not saved.

**Convert** compares units of length, mass, volume, temperature, time and data
independently of the estimate. **Ctrl+B** toggles the sidebar.

Tally sends nothing over the network and does not watch your clipboard. It
processes the selected image in memory. Added rows retain up to 300 characters
of the source line in saves and exports; check these before sharing. The
appearance preference is stored under `%LOCALAPPDATA%\Rusty\Tally.WinUI`. Estimates allow
1,000 lines, two decimal places for prices/tax, and six for positive rates.
Imports are limited to 128 KiB of text or 40 megapixels per image.

## WinUI 3 and local builds

The Windows downloads use WinUI 3 and a local Rust engine. Settings and
Worksets live in `%LOCALAPPDATA%\Rusty\Tally.WinUI`, separate from the classic app.

For a framework-dependent build, use the .NET 10 SDK, Windows App Runtime 2, stable Rust
for MSVC, Visual C++ tools and the Windows SDK:

```powershell
dotnet build .\winui\RustyTally.csproj -c Release -r win-x64 -p:Platform=x64
cargo test --locked --release --manifest-path .\winui\engine\Cargo.toml
```

Open `Tally.exe` in the build output. Keep `rusty-tally-engine.exe` and
the other output files beside it. Press **Ctrl+Alt+J** for Worksets and help.

For a self-contained build, run `.\release.ps1` from the repository root.
It checks the Rust engine, publishes the WinUI project and verifies the ZIP
under `dist`. The root Cargo project also contains the classic interface.
GitHub Actions builds x64 and ARM64, checks the installers against the ZIPs,
and publishes both formats and checksums only for the PR merge at the tip of `main`.

## Build

Use stable Rust (MSVC), the Windows SDK, Visual Studio C++ build tools and
PowerShell 7. `.\release.ps1` runs formatting checks, tests and Clippy and
creates the self-contained WinUI ZIP in `dist`. Pass `-Architecture arm64`
with the matching target and toolchain to cross-build. `cargo test --locked`
runs the offline suite; `cargo test --locked installed_ocr -- --ignored`
also checks a synthetic image against the installed Windows OCR engine.

### Build the Windows installer

From the repository root in PowerShell 7.3 or later, with the .NET 10 SDK:

```powershell
.\release.ps1 -Architecture x64
.\installer\build.ps1 -Architecture x64
```

Use `arm64` in both commands for Windows on Arm. The installer script restores WiX 5.0.2
in a temporary folder and checks every installed file against the ZIP before writing
the MSI to `dist`.
