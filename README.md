![Rusty Tally](docs/images/banner.svg)

# Rusty Tally

Collect prices from different apps and compare what you pay up front, per
month and over the first year. Tally works locally on Windows 10 and 11.

[Releases](https://github.com/rusty-win-tools/Tally/releases/latest) ·
Extract the ZIP for your processor and open `Tally.exe`.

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
appearance preference is stored under `%LOCALAPPDATA%\Tally`. Estimates allow
1,000 lines, two decimal places for prices/tax, and six for positive rates.
Imports are limited to 128 KiB of text or 40 megapixels per image.

## Build

Use stable Rust (MSVC), the Windows SDK, Visual Studio C++ build tools and
PowerShell 7. `.\release.ps1` runs formatting checks, tests and Clippy and
creates a checked executable and ZIP in `dist`. Pass `-Architecture arm64`
with the matching target and toolchain to cross-build. `cargo test --locked`
runs the offline suite; `cargo test --locked installed_ocr -- --ignored`
also checks a synthetic image against the installed Windows OCR engine.
