use anyhow::{Context, Result, bail, ensure};
use base64::{Engine as _, engine::general_purpose::STANDARD};
use image::{DynamicImage, ImageDecoder, ImageFormat, ImageReader, Limits};
use rusty_tally_engine::{
    estimate::{self, CURRENCIES, Estimate, Item, LIMIT, Period, money},
    ocr, prices, select_region, source,
};
use serde_json::{Value, json};
use std::{
    collections::HashSet,
    fs::{self, File},
    io::{Cursor, Read, Write},
    path::Path,
};

const MAX_BYTES: usize = 8 * 1024 * 1024;

#[derive(Default)]
pub struct Engine {
    doc: Estimate,
    revision: u64,
    removed: Option<(usize, Item)>,
}

impl Engine {
    pub fn handle(&mut self, request: &Value) -> Result<Value> {
        let op = text(request, "op")?;
        match op {
            "estimate" => return Ok(self.summary()),
            "read_image" => return read_image(input(request)?),
            "region" => {
                ensure!(
                    request["confirmed"] == true && request.get("paths").is_none(),
                    "Choose Capture region in Tally first"
                );
                let owner = serde_json::from_value(request["owner"].clone())?;
                let pid = serde_json::from_value(request["pid"].clone())?;
                return match select_region(owner, pid)? {
                    Some(image) => recognize(image),
                    None => Ok(json!({"cancelled":true})),
                };
            }
            "units" => {
                return Ok(json!(FAMILIES.iter().map(|(family, units)| {
                    json!({"name":family, "units":units.iter().map(|u| u.0).collect::<Vec<_>>()})
                }).collect::<Vec<_>>()));
            }
            "convert" => return convert(request),
            _ => ensure!(
                request["revision"].as_u64() == Some(self.revision),
                "The estimate changed. Refresh it before continuing."
            ),
        }

        let mut next = self.doc.clone();
        let mut removed = self.removed.clone();
        match op {
            "new" => next = Estimate::default(),
            "open" => {
                let mut bytes = Vec::new();
                let file = input(request)?;
                ensure!(
                    file.extension()
                        .is_some_and(|s| s.eq_ignore_ascii_case("json")),
                    "Choose a JSON estimate"
                );
                File::open(file)?
                    .take(MAX_BYTES as u64 + 1)
                    .read_to_end(&mut bytes)?;
                ensure!(bytes.len() <= MAX_BYTES, "Estimate exceeds 8 MiB");
                next = Estimate::load(&bytes)?;
            }
            "detect" => return Ok(json!(prices::extract(text(request, "text")?, &next.base)?)),
            "add" | "review_prices" => {
                let rows: Vec<Item> = serde_json::from_value(request["items"].clone())?;
                ensure!(!rows.is_empty(), "Select at least one line");
                ensure!(
                    rows.len() + next.items.len() <= LIMIT,
                    "Limit: {LIMIT} lines"
                );
                for (n, row) in rows.iter().enumerate() {
                    estimate::price(&row.price).with_context(|| format!("Price {}", n + 1))?;
                }
                next.items.extend(rows);
                if op == "review_prices" {
                    encode(&next)?;
                    return Ok(review_prices(&next, self.doc.items.len()));
                }
            }
            "undo_remove" => {
                let (index, line) = removed.take().context("No line to restore")?;
                ensure!(next.items.len() < LIMIT, "Limit: {LIMIT} lines");
                next.items.insert(index.min(next.items.len()), line);
            }
            "edit" | "remove" | "mark" => {
                let index: usize = serde_json::from_value(request["index"].clone())?;
                ensure!(index < next.items.len(), "Select a line");
                if op == "remove" {
                    removed = Some((index, next.items.remove(index)));
                } else if op == "mark" {
                    next.items[index].included =
                        serde_json::from_value(request["included"].clone())?;
                    next.items[index].taxable = serde_json::from_value(request["taxable"].clone())?;
                } else {
                    let line: Item = serde_json::from_value(request["item"].clone())?;
                    estimate::price(&line.price)?;
                    next.items[index] = line;
                }
            }
            "settings" => {
                let base = text(request, "currency")?;
                next.tax = text(request, "tax")?.trim().into();
                next.tax_bps().context("Tax must be 0–100%")?;
                if base != next.base {
                    ensure!(
                        request["reset_rates"] == true,
                        "Confirm clearing exchange rates before changing currency"
                    );
                    next.base = base.into();
                    next.rates.clear();
                } else {
                    next.rates = serde_json::from_value(request["rates"].clone())?;
                    for (currency, value) in &next.rates {
                        estimate::rate(value)
                            .with_context(|| format!("Check the {currency} rate"))?;
                    }
                }
            }
            "table" => return Ok(json!(next.export('\t')?)),
            "save" | "csv" => {
                let (ext, bytes) = if op == "save" {
                    ("json", encode(&next)?)
                } else {
                    ("csv", format!("\u{feff}{}", next.export(',')?).into_bytes())
                };
                let destination = path(request, ext)?;
                let mut file = File::create_new(destination)
                    .context("Choose a new filename. Existing files are never replaced")?;
                if let Err(error) = file.write_all(&bytes).and_then(|()| file.sync_all()) {
                    drop(file);
                    let _ = fs::remove_file(destination);
                    return Err(error).context("Could not finish writing the file");
                }
                return Ok(json!(true));
            }
            _ => bail!("Unknown Tally action"),
        }
        // Validate the whole proposed change, including an import, before applying any part.
        encode(&next)?;
        self.removed = if matches!(op, "new" | "open") {
            None
        } else {
            removed
        };
        self.doc = next;
        self.revision += 1;
        Ok(self.summary())
    }

    fn summary(&self) -> Value {
        let mut result = json!({
            "revision": self.revision,
            "doc": self.doc,
            "remaining": LIMIT - self.doc.items.len(),
            "restore": self.removed.as_ref().map(|(index, item)| json!({"index":index,"name":item.name})),
            "currencies": CURRENCIES,
            "periods": Period::ALL.map(|p| json!({"id": p,"label":p.label()}))
        });
        add_totals(&mut result, &self.doc);
        result
    }
}

fn add_totals(result: &mut Value, doc: &Estimate) {
    match doc.totals() {
        Ok(t) => {
            result["totals"] = json!({
                "rows":t.rows, "monthly":money(t.monthly()), "recurring":money(t.recurring),
                "year":money(t.first_year()), "once":money(t.once), "tax":money(t.tax)
            });
        }
        Err(error) => result["problem"] = json!(format!("{error:#}")),
    }
}

fn review_prices(next: &Estimate, existing: usize) -> Value {
    // Matching prices are warnings, never automatic exclusions: identical charges can be real.
    let mut seen = HashSet::new();
    let mut similar = Vec::new();
    for (index, item) in next.items.iter().enumerate() {
        let Ok(cents) = estimate::price(&item.price) else {
            continue;
        };
        let key = (
            item.name
                .split_whitespace()
                .collect::<Vec<_>>()
                .join(" ")
                .to_lowercase(),
            cents,
            &item.currency,
            item.quantity,
            item.period.label(),
            item.taxable,
        );
        if !seen.insert(key) && index >= existing {
            similar.push(index - existing);
        }
    }
    let mut impact = json!({"similar":similar});
    add_totals(&mut impact, next);
    impact
}

fn encode(doc: &Estimate) -> Result<Vec<u8>> {
    let bytes = serde_json::to_vec_pretty(doc)?;
    ensure!(bytes.len() <= MAX_BYTES, "Estimate exceeds 8 MiB");
    Estimate::load(&bytes)?;
    Ok(bytes)
}

fn text<'a>(request: &'a Value, key: &str) -> Result<&'a str> {
    request[key]
        .as_str()
        .with_context(|| format!("Missing {key}"))
}

fn path<'a>(request: &'a Value, extension: &str) -> Result<&'a Path> {
    let path = Path::new(text(request, "path")?);
    ensure!(
        crate::store::local(path)
            && path
                .extension()
                .is_some_and(|s| s.eq_ignore_ascii_case(extension)),
        "Choose a .{extension} file"
    );
    Ok(path)
}

fn input(request: &Value) -> Result<&Path> {
    let paths = request["paths"].as_array().context("Choose a file")?;
    let [file] = paths.as_slice() else {
        bail!("Choose one estimate or one price image");
    };
    let path = Path::new(file.as_str().context("Choose a local file")?);
    ensure!(
        crate::store::local(path) && path.symlink_metadata()?.is_file(),
        "Choose a local file, not a folder"
    );
    Ok(path)
}

fn read_image(path: &Path) -> Result<Value> {
    ensure!(
        path.extension()
            .is_some_and(|ext| ["jpg", "jpeg", "bmp", "png", "webp"]
                .iter()
                .any(|format| ext.eq_ignore_ascii_case(format))),
        "Choose a local PNG, JPEG, BMP or WebP image"
    );
    let mut reader = ImageReader::open(path)?.with_guessed_format()?;
    ensure!(
        matches!(
            reader.format(),
            Some(ImageFormat::Png | ImageFormat::Jpeg | ImageFormat::Bmp | ImageFormat::WebP)
        ),
        "Choose a supported image"
    );
    let mut limits = Limits::default();
    limits.max_alloc = Some(256 * 1024 * 1024);
    reader.limits(limits);
    let mut decoder = reader.into_decoder()?;
    let (w, h) = decoder.dimensions();
    source::check_size(w, h)?;
    let orientation = decoder.orientation()?;
    let mut image = DynamicImage::from_decoder(decoder)?;
    image.apply_orientation(orientation);
    let mut rgba = image.into_rgba8();
    // Match the classic white background. Transparent pixels must not leak into OCR.
    for pixel in rgba.pixels_mut() {
        let alpha = u16::from(pixel[3]);
        if alpha != 255 {
            for v in &mut pixel.0[..3] {
                *v = ((u16::from(*v) * alpha + 255 * (255 - alpha) + 127) / 255) as u8;
            }
            pixel[3] = 255;
        }
    }
    recognize(rgba)
}

fn recognize(rgba: image::RgbaImage) -> Result<Value> {
    let (w, h) = rgba.dimensions();
    let result = ocr::recognize(&rgba)?;
    let mut text = String::new();
    for line in ocr::rows(&result.words) {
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
    if text.is_empty() {
        text = result.text;
    }
    ensure!(!text.trim().is_empty(), "No text found in this image");
    ensure!(text.len() <= 128 * 1024, "Choose a smaller selection");
    // The review must show the same oriented pixels that were sent to OCR.
    let image = DynamicImage::ImageRgba8(rgba);
    let preview = if w.max(h) > 1200 {
        image.thumbnail(1200, 1200)
    } else {
        image
    };
    let mut png = Cursor::new(Vec::new());
    preview.write_to(&mut png, ImageFormat::Png)?;
    Ok(
        json!({"text":text, "language":result.language, "width":w, "height":h,
            "preview":STANDARD.encode(png.into_inner())}),
    )
}

type Units = &'static [(&'static str, f64, f64)];
const FAMILIES: &[(&str, Units)] = &[
    (
        "Length",
        &[
            ("cm", 0.01, 0.),
            ("in", 0.0254, 0.),
            ("m", 1., 0.),
            ("ft", 0.3048, 0.),
            ("km", 1000., 0.),
            ("mi", 1609.344, 0.),
        ],
    ),
    (
        "Mass",
        &[
            ("kg", 1., 0.),
            ("lb", 0.45359237, 0.),
            ("g", 0.001, 0.),
            ("oz", 0.028349523125, 0.),
        ],
    ),
    (
        "Volume",
        &[
            ("L", 1., 0.),
            ("US gal", 3.785411784, 0.),
            ("mL", 0.001, 0.),
            ("US fl oz", 0.0295735295625, 0.),
        ],
    ),
    (
        "Temperature",
        &[
            ("Celsius", 1., 0.),
            ("Fahrenheit", 5. / 9., -32. * 5. / 9.),
            ("Kelvin", 1., -273.15),
        ],
    ),
    (
        "Time",
        &[
            ("min", 60., 0.),
            ("hours", 3600., 0.),
            ("seconds", 1., 0.),
            ("days", 86400., 0.),
        ],
    ),
    (
        "Data",
        &[
            ("GB", 1e9, 0.),
            ("GiB", 1073741824., 0.),
            ("MB", 1e6, 0.),
            ("MiB", 1048576., 0.),
            ("bytes", 1., 0.),
        ],
    ),
];

fn convert(request: &Value) -> Result<Value> {
    let family: usize = serde_json::from_value(request["family"].clone())?;
    let from: usize = serde_json::from_value(request["from"].clone())?;
    let value: f64 = text(request, "value")?
        .trim()
        .parse()
        .context("Enter a number")?;
    let (_, units) = FAMILIES.get(family).context("Choose a group")?;
    let (_, factor, offset) = units.get(from).context("Choose a unit")?;
    let mut results = Vec::new();
    for (name, divisor, origin) in *units {
        let converted = (value * factor + offset - origin) / divisor;
        ensure!(converted.is_finite(), "Number outside the supported range");
        let number = if converted != 0. && !(1e-8..=1e14).contains(&converted.abs()) {
            format!("{converted:.7e}")
        } else {
            format!("{converted:.9}")
                .trim_end_matches('0')
                .trim_end_matches('.')
                .to_owned()
        };
        results.push(json!({"unit":name,"value":number}));
    }
    Ok(json!(results))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn review_does_not_commit_and_invalid_batch_rolls_back() {
        let mut engine = Engine::default();
        let mut items = engine
            .handle(
                &json!({"op":"detect","revision":0,"text":"Cloud $5 monthly\nAdapter USD 25 once"}),
            )
            .unwrap();
        assert!(engine.doc.items.is_empty());
        items[1]["price"] = json!("bad");
        assert!(
            engine
                .handle(&json!({"op":"add","revision":0,"items":items}))
                .is_err()
        );
        assert!(engine.doc.items.is_empty());
        items[1]["price"] = json!("25");
        let data = engine
            .handle(&json!({"op":"add","revision":0,"items":items}))
            .unwrap();
        assert_eq!(data["totals"]["year"], "85.00");
        assert!(
            engine
                .handle(&json!({"op":"remove","revision":0,"index":0}))
                .is_err()
        );
        assert_eq!(engine.doc.items.len(), 2);
    }

    #[test]
    fn foreign_totals_require_rates_and_currency_change_requires_consent() {
        let mut engine = Engine::default();
        let row = Item {
            price: "10".into(),
            ..Item::blank("EUR")
        };
        let add = engine
            .handle(&json!({"op":"add","revision":0,"items":[row]}))
            .unwrap();
        assert!(add.get("totals").is_none());
        let priced = engine.handle(&json!({"op":"settings","revision":1,"currency":"USD","tax":"5","rates":{"EUR":"1.2"}})).unwrap();
        assert_eq!(priced["totals"]["year"], "12.60");
        assert!(
            engine
                .handle(&json!({"op":"settings","revision":2,"currency":"CAD","tax":"5"}))
                .is_err()
        );
        assert_eq!(engine.doc.rates["EUR"], "1.2");
    }

    #[test]
    fn selection_review_flags_repeated_costs_and_projects_exact_totals_without_applying()
    -> Result<()> {
        let mut engine = Engine::default();
        let first = Item {
            name: "Plan".into(),
            price: "5.25".into(),
            period: Period::Month,
            ..Item::blank("USD")
        };
        engine.handle(&json!({"op":"add","revision":0,"items":[first]}))?;
        let repeat = Item {
            name: " PLAN ".into(),
            price: "5,25".into(),
            ..first
        };
        let other = Item {
            period: Period::Year,
            ..repeat.clone()
        };
        let request = json!({"op":"review_prices","revision":1,"items":[repeat,other,other]});
        let preview = engine.handle(&request)?;
        assert_eq!(preview["similar"], json!([0, 2]));
        assert_eq!(preview["totals"]["year"], "136.50");
        assert_eq!(engine.summary()["totals"]["year"], "63.00");
        let mut commit = request.clone();
        commit["op"] = json!("add");
        assert_eq!(engine.handle(&commit)?["totals"], preview["totals"]);
        assert!(engine.handle(&request).is_err());
        Ok(())
    }

    #[test]
    fn converter_applies_offsets_and_rejects_nonfinite_values() {
        let values = convert(&json!({"family":3,"from":1,"value":"212"})).unwrap();
        assert_eq!(values[2]["value"], "373.15");
        assert!(convert(&json!({"family":3,"from":1,"value":"NaN"})).is_err());
    }

    #[test]
    fn exclusions_and_restore_preserve_position_and_source_until_replacement() -> Result<()> {
        let mut engine = Engine::default();
        let items = engine.handle(
            &json!({"op":"detect","text":"Setup USD 10 once\nPlan USD 5 monthly","revision":0}),
        )?;
        let first = engine.handle(&json!({"op":"add","revision":0,"items":items}))?;
        let marked = engine.handle(
            &json!({"op":"mark","revision":1,"index":0,"included":false,"taxable":false}),
        )?;
        assert_eq!(marked["totals"]["year"], "60.00");
        engine.handle(&json!({"op":"remove","revision":2,"index":0}))?;
        assert!(
            engine
                .handle(&json!({"op":"undo_remove","revision":2}))
                .is_err()
        );
        let restored = engine.handle(&json!({"op":"undo_remove","revision":3}))?;
        assert_eq!(restored["doc"], marked["doc"]);
        assert_eq!(
            restored["doc"]["items"][0]["source"],
            first["doc"]["items"][0]["source"]
        );
        engine.handle(&json!({"op":"remove","revision":4,"index":1}))?;
        engine.handle(&json!({"op":"new","revision":5}))?;
        assert!(
            engine
                .handle(&json!({"op":"undo_remove","revision":6}))
                .is_err()
        );
        Ok(())
    }

    #[test]
    fn saves_reopen_without_overwriting_an_earlier_estimate() -> Result<()> {
        let file = std::env::current_dir()?.join(format!(".tally-{}.json", std::process::id()));
        let mut engine = Engine::default();
        let items =
            engine.handle(&json!({"op":"detect","revision":0,"text":"Plan USD 12.50 monthly"}))?;
        let original = engine.handle(&json!({"op":"add","revision":0,"items":items}))?;
        engine.handle(&json!({"op":"save","revision":1,"path":file}))?;
        let conflict = engine
            .handle(&json!({"op":"new","revision":1}))
            .and_then(|_| engine.handle(&json!({"op":"save","revision":2,"path":file})));
        let bad = engine.handle(&json!({"op":"open","revision":2,"paths":[file,file]}));
        assert!(bad.is_err());
        assert_eq!(engine.revision, 2);
        let restored = engine.handle(&json!({"op":"open","revision":2,"paths":[file]}));
        fs::remove_file(file)?;
        assert!(conflict.is_err());
        assert_eq!(restored?["doc"], original["doc"]);
        Ok(())
    }
}
