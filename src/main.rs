#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod capture;
mod estimate;
mod ocr;
mod prices;
mod source;
mod units;
mod views;

use anyhow::{Context as _, Result, ensure};
use estimate::{CURRENCIES, Estimate, Item, LIMIT, Period, money};
use pulse_ui::{
    self as p, eframe,
    egui::{self, *},
    native,
};
use source::{Source, Task};
use std::{io::Read, path::PathBuf};

const PAGES: [(&str, &str); 4] = [
    ("\u{e8ef}", "Estimate"),
    ("\u{e8b5}", "Add prices"),
    ("\u{e895}", "Rates"),
    ("\u{e8ab}", "Convert"),
];

struct Scan {
    text: String,
    preview: ColorImage,
    label: String,
}

impl Scan {
    fn read(image: &image::RgbaImage, max: usize) -> Result<Self> {
        let result = ocr::recognize(image)?;
        let lines = ocr::rows(&result.words);
        let text = if lines.is_empty() {
            result.text
        } else {
            let mut text = String::new();
            for line in lines {
                let mut edge = 0;
                for word in line {
                    let gap = word.rect.left.saturating_sub(edge);
                    if edge != 0 && gap > word.rect.height().min(word.rect.width()) / 7 {
                        text.push(' ');
                    }
                    text.push_str(&word.text);
                    edge = word.rect.right;
                }
                text.push('\n');
            }
            text
        };
        ensure!(
            !text.trim().is_empty(),
            "No text found. Try a tighter selection."
        );
        ensure!(text.len() <= 128 * 1024, "Select a smaller region.");
        Ok(Self {
            text,
            preview: source::preview(image, max.min(1600)),
            label: format!(
                "{} x {}  /  OCR {}",
                image.width(),
                image.height(),
                result.language
            ),
        })
    }
}

enum Event {
    Scan(Scan),
    Open(Estimate),
    Saved,
    Exported,
    Copied,
}

enum Command {
    Read(Source),
    Base(String),
    Open(Option<PathBuf>),
    Reset,
    Close,
}

struct Tally {
    shell: p::Shell,
    hwnd: isize,
    hotkey: Option<native::Hotkey>,
    doc: Estimate,
    dirty: bool,
    tab: usize,
    input: String,
    preview: Option<(String, TextureHandle)>,
    import: Vec<Item>,
    convert: units::Converter,
    pending: Option<Command>,
    worker: Option<Task<Event>>,
    quitting: bool,
    undo: Option<(usize, Item)>,
}

impl Tally {
    fn new(cc: &eframe::CreationContext<'_>, shell: p::Shell) -> Self {
        let hwnd = native::window(cc);
        let hotkey = native::Hotkey::register(
            &cc.egui_ctx,
            hwnd,
            native::MOD_CONTROL | native::MOD_ALT,
            'Y' as u32,
        )
        .ok();
        let mut state = Self {
            shell,
            hwnd,
            hotkey,
            doc: Estimate::default(),
            dirty: false,
            tab: 0,
            input: String::new(),
            preview: None,
            import: Vec::new(),
            convert: Default::default(),
            pending: None,
            worker: None,
            quitting: false,
            undo: None,
        };
        if let Some(file) = std::env::args_os().nth(1) {
            state.file(&cc.egui_ctx, file.into());
        }
        state
    }

    fn file(&mut self, ctx: &Context, path: PathBuf) {
        if path
            .extension()
            .is_some_and(|e| e.eq_ignore_ascii_case("json"))
        {
            self.request(ctx, Command::Open(Some(path)));
        } else {
            self.request(ctx, Command::Read(Source::File(path)));
        }
    }

    fn request(&mut self, ctx: &Context, cmd: Command) {
        if self.worker.is_some() || self.pending.is_some() {
            return;
        }
        let confirm = match cmd {
            Command::Base(_) => !self.doc.rates.is_empty(),
            _ => {
                !self.input.is_empty()
                    || !self.import.is_empty()
                    || (self.dirty && !matches!(cmd, Command::Read(_)))
            }
        };
        if confirm {
            self.pending = Some(cmd);
        } else {
            self.execute(ctx, cmd);
        }
    }

    fn clear_input(&mut self) {
        self.input.clear();
        self.preview = None;
        self.import.clear();
    }

    fn replace(&mut self, doc: Estimate) {
        self.clear_input();
        self.doc = doc;
        self.tab = 0;
        self.dirty = false;
        self.undo = None;
    }

    fn execute(&mut self, ctx: &Context, cmd: Command) {
        match cmd {
            Command::Base(code) => {
                self.doc.base = code;
                self.doc.rates.clear();
                self.dirty = true;
            }
            Command::Read(source) => {
                let hwnd = self.hwnd;
                let limit = ctx.input(|i| i.max_texture_side);
                self.worker = Some(Task::start(ctx, "Reading prices locally...", move || {
                    source
                        .read(hwnd)?
                        .map(|image| Scan::read(&image, limit).map(Event::Scan))
                        .transpose()
                }));
            }
            Command::Open(path) => {
                self.worker = Some(Task::start(ctx, "Reading estimate...", move || {
                    let Some(p) = path.or_else(|| {
                        rfd::FileDialog::new()
                            .add_filter("Tally estimate", &["json"])
                            .pick_file()
                    }) else {
                        return Ok(None);
                    };
                    let mut data = Vec::new();
                    std::fs::File::open(&p)?
                        .take(8_388_609)
                        .read_to_end(&mut data)?;
                    ensure!(
                        data.len() <= 8_388_608,
                        "This estimate exceeds the 8 MiB limit."
                    );
                    Ok(Some(Event::Open(Estimate::load(&data)?)))
                }));
            }
            Command::Reset => self.replace(Estimate::default()),
            Command::Close => {
                self.quitting = true;
                ctx.send_viewport_cmd(ViewportCommand::Close);
            }
        }
    }

    fn save(&mut self, ctx: &Context) {
        let doc = self.doc.clone();
        self.worker = Some(Task::start(ctx, "Saving a new estimate...", move || {
            let bytes = serde_json::to_vec_pretty(&doc)?;
            ensure!(
                bytes.len() <= 8_388_608,
                "Estimate too large to save. Split into smaller estimates."
            );
            Estimate::load(&bytes)?;
            Ok(source::save_new("Estimate.json", "json", &bytes)?.then_some(Event::Saved))
        }));
    }

    fn export(&mut self, ctx: &Context, copy: bool) {
        let doc = self.doc.clone();
        self.worker = Some(Task::start(ctx, "Preparing spreadsheet...", move || {
            if copy {
                use arboard::{Clipboard, SetExtWindows};
                let table = doc.export('\t')?;
                Clipboard::new()?
                    .set()
                    .exclude_from_monitoring()
                    .text(table)
                    .context("Cannot copy to the clipboard")?;
                Ok(Some(Event::Copied))
            } else {
                let csv = format!("\u{feff}{}", doc.export(',')?);
                Ok(source::save_new("Estimate.csv", "csv", csv.as_bytes())?
                    .then_some(Event::Exported))
            }
        }));
    }

    fn poll(&mut self, ctx: &Context) {
        if let Some(result) = self.worker.as_ref().and_then(Task::take) {
            self.worker = None;
            match result {
                Ok(Some(Event::Scan(scan))) => {
                    self.tab = 1;
                    self.input = scan.text;
                    self.preview = Some((
                        scan.label,
                        ctx.load_texture("OCR preview", scan.preview, TextureOptions::LINEAR),
                    ));
                    self.detect();
                }
                Ok(Some(Event::Open(doc))) => self.replace(doc),
                Ok(Some(Event::Saved)) => {
                    self.dirty = false;
                    self.shell
                        .notice("Estimate saved. Pending text is not part of the estimate.");
                }
                Ok(Some(Event::Copied)) => self.shell.notice("Copied. Paste the table into Excel."),
                Ok(Some(Event::Exported)) => self.shell.notice("Saved spreadsheet as CSV."),
                Ok(None) => {}
                Err(e) => self.shell.notice(format!("{e:#}")),
            }
        }
    }

    fn detect(&mut self) {
        self.import.clear();
        match prices::extract(&self.input, &self.doc.base) {
            Ok(items) => self.import = items,
            Err(e) => self.shell.notice(e.to_string()),
        }
    }
}

fn main() {
    p::run("Tally", Tally::new);
}
