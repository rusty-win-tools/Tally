//! Offline Windows OCR. All returned rectangles refer to the input's physical pixels.
use anyhow::{Context, Result, ensure};
use image::{GrayImage, Luma, RgbaImage, imageops};
use windows::{
    Foundation::Rect,
    Graphics::Imaging::{BitmapPixelFormat, SoftwareBitmap},
    Media::Ocr::OcrEngine,
    Storage::Streams::DataWriter,
    Win32::System::WinRT::{RO_INIT_MULTITHREADED, RoInitialize, RoUninitialize},
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PixelRect {
    pub left: u32,
    pub top: u32,
    pub right: u32,
    pub bottom: u32,
}

impl PixelRect {
    pub fn width(self) -> u32 {
        self.right - self.left
    }

    pub fn height(self) -> u32 {
        self.bottom - self.top
    }

    fn middle_y(self) -> u32 {
        (self.top + self.bottom) / 2
    }
}

pub struct Word {
    pub text: String,
    pub rect: PixelRect,
}

pub struct Readout {
    pub language: String,
    pub text: String,
    pub words: Vec<Word>,
}

// OCR can report separate lines for adjacent columns. Reunite words by baseline.
pub fn rows(words: &[Word]) -> Vec<Vec<&Word>> {
    let mut ordered: Vec<_> = words.iter().collect();
    ordered.sort_by_key(|w| w.rect.middle_y());
    let mut rows: Vec<Vec<&Word>> = Vec::new();
    for word in ordered {
        if let Some(line) = rows.last_mut() {
            let first = line[0].rect;
            let distance = word.rect.middle_y().abs_diff(first.middle_y());
            if distance * 2 <= first.height().max(word.rect.height()) {
                line.push(word);
                continue;
            }
        }
        rows.push(vec![word]);
    }
    for row in &mut rows {
        row.sort_by_key(|w| w.rect.left);
    }
    rows
}

struct Apartment;

impl Drop for Apartment {
    fn drop(&mut self) {
        unsafe { RoUninitialize() };
    }
}

const PAD: u32 = 20;

struct Layout {
    source: (u32, u32),
    scaled: (u32, u32),
}

impl Layout {
    fn new(source: (u32, u32), max: u32) -> Result<Self> {
        ensure!(max > PAD * 2, "Invalid Windows OCR image limit.");
        let edge = source.0.max(source.1);
        let scale =
            (f64::from(max - 2 * PAD) / f64::from(edge)).min(if edge <= 1800 { 2. } else { 1. });
        let fit = |n| (f64::from(n) * scale).round().max(1.) as u32;
        Ok(Self {
            source,
            scaled: (fit(source.0), fit(source.1)),
        })
    }

    fn prepare(&self, image: &RgbaImage) -> GrayImage {
        let mut grey = imageops::grayscale(image);
        let samples = grey.as_raw().iter().step_by((grey.len() / 4096).max(1));
        if samples.clone().filter(|&&v| v < 110).count() > samples.count() / 2 {
            imageops::invert(&mut grey);
        }
        let (w, h) = self.scaled;
        if self.scaled != self.source {
            grey = imageops::resize(&grey, w, h, imageops::FilterType::Triangle);
        }
        let mut padded = GrayImage::from_pixel(w + PAD * 2, h + PAD * 2, Luma([255]));
        imageops::replace(&mut padded, &grey, PAD.into(), PAD.into());
        padded
    }

    fn map(&self, box_: Rect, angle: f64) -> Option<PixelRect> {
        let (w, h) = (f64::from(self.scaled.0), f64::from(self.scaled.1));
        let (sw, sh) = (f64::from(self.source.0), f64::from(self.source.1));
        let (sin, cos) = angle.to_radians().sin_cos();
        let (mut left, mut top, mut right, mut bottom) = (sw, sh, 0_f64, 0_f64);
        // TextAngle is clockwise about the bitmap centre. Bound all four rotated corners.
        for x in [box_.X, box_.X + box_.Width] {
            for y in [box_.Y, box_.Y + box_.Height] {
                let dx = f64::from(x) - f64::from(PAD) - w / 2.;
                let dy = f64::from(y) - f64::from(PAD) - h / 2.;
                let px = ((dx * cos - dy * sin + w / 2.) * sw / w).clamp(0., sw);
                let py = ((dx * sin + dy * cos + h / 2.) * sh / h).clamp(0., sh);
                left = left.min(px);
                top = top.min(py);
                right = right.max(px);
                bottom = bottom.max(py);
            }
        }
        (right > left && bottom > top).then_some(PixelRect {
            left: left.floor() as u32,
            top: top.floor() as u32,
            right: right.ceil() as u32,
            bottom: bottom.ceil() as u32,
        })
    }
}

pub fn recognize(image: &RgbaImage) -> Result<Readout> {
    unsafe { RoInitialize(RO_INIT_MULTITHREADED) }.context("Could not start Windows Runtime")?;
    let _apartment = Apartment;
    let engine = OcrEngine::TryCreateFromUserProfileLanguages()
        .context("Windows OCR unavailable. Install an OCR language for your Windows profile")?;
    let language = engine.RecognizerLanguage()?.LanguageTag()?.to_string();
    let layout = Layout::new(image.dimensions(), OcrEngine::MaxImageDimension()?)?;
    let bitmap = {
        let grey = layout.prepare(image);
        let writer = DataWriter::new()?;
        writer.WriteBytes(grey.as_raw())?;
        SoftwareBitmap::CreateCopyFromBuffer(
            &writer.DetachBuffer()?,
            BitmapPixelFormat::Gray8,
            grey.width() as i32,
            grey.height() as i32,
        )?
    };
    let result = engine
        .RecognizeAsync(&bitmap)?
        .get()
        .context("Windows could not recognize this image")?;
    bitmap.Close()?;
    let angle = result
        .TextAngle()
        .and_then(|a| a.Value())
        .unwrap_or_default();
    let mut lines = Vec::new();
    let mut words = Vec::new();
    for line in result.Lines()? {
        lines.push(line.Text()?.to_string());
        for word in line.Words()? {
            if let Some(rect) = layout.map(word.BoundingRect()?, angle) {
                let text = word.Text()?.to_string();
                if !text.trim().is_empty() {
                    words.push(Word { text, rect });
                }
            }
        }
    }
    Ok(Readout {
        language,
        text: lines.join("\n"),
        words,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn maps_padded_scaled_boxes_outward_and_clips_to_source() {
        let layout = Layout::new((300, 100), 10_000).unwrap();
        let bounds = Rect {
            X: 21.,
            Y: 17.,
            Width: 300.,
            Height: 91.,
        };
        assert_eq!(
            layout.map(bounds, 0.),
            Some(PixelRect {
                left: 0,
                top: 0,
                right: 151,
                bottom: 44
            })
        );
        let downsampled = Layout::new((20_000, 1000), 10_040).unwrap();
        let bounds = Rect {
            X: 5020.,
            Y: 120.,
            Width: 5000.,
            Height: 450.,
        };
        assert_eq!(
            downsampled.map(bounds, 0.),
            Some(PixelRect {
                left: 10_000,
                top: 200,
                right: 20_000,
                bottom: 1000
            })
        );
    }

    #[test]
    fn rotates_about_padded_image_center_before_mapping() {
        let layout = Layout::new((100, 100), 10_000).unwrap();
        let bounds = Rect {
            X: 120.,
            Y: 80.,
            Width: 60.,
            Height: 40.,
        };
        let rotated = layout.map(bounds, 90.).unwrap();
        assert_eq!(
            (rotated.left, rotated.top, rotated.right, rotated.bottom),
            (50, 50, 70, 80)
        );
    }
}
