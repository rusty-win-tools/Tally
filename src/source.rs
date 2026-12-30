use anyhow::{Context, Result, ensure};
use image::{DynamicImage, ImageDecoder, ImageReader, Limits, RgbaImage, imageops};
use pulse_ui::{Latest, egui};
use std::{
    fs::File,
    io::Write,
    path::{Path, PathBuf},
    sync::Arc,
    thread,
};

pub enum Source {
    Region,
    Browse,
    File(PathBuf),
}

impl Source {
    pub fn read(self, hwnd: isize) -> Result<Option<RgbaImage>> {
        let path = match self {
            Self::Region => return crate::capture::select(hwnd),
            Self::File(path) => path,
            Self::Browse => {
                let Some(path) = rfd::FileDialog::new()
                    .add_filter("Image", &["png", "jpg", "jpeg", "bmp", "webp"])
                    .pick_file()
                else {
                    return Ok(None);
                };
                path
            }
        };
        load(&path).context("Could not open the image").map(Some)
    }
}

pub fn check_size(width: u32, height: u32) -> Result<()> {
    ensure!(
        width.min(height) != 0
            && width.max(height) <= 32_768
            && u64::from(width) * u64::from(height) <= 40_000_000,
        "Choose a smaller image or region (up to 40 megapixels and 32,768 px per side)."
    );
    Ok(())
}

fn load(path: &Path) -> Result<RgbaImage> {
    let mut reader = ImageReader::open(path)?.with_guessed_format()?;
    let mut limits = Limits::default();
    limits.max_alloc = Some(256 * 1024 * 1024);
    reader.limits(limits);
    let mut decoder = reader.into_decoder()?;
    let (width, height) = decoder.dimensions();
    check_size(width, height)?;
    let orientation = decoder.orientation()?;
    let mut image = DynamicImage::from_decoder(decoder)?;
    image.apply_orientation(orientation);
    let mut rgba = image.into_rgba8();
    make_opaque(&mut rgba);
    Ok(rgba)
}

pub(crate) fn make_opaque(image: &mut RgbaImage) {
    // Composite before OCR or display: never carry hidden RGB through transparent input.
    for p in image.as_mut().as_chunks_mut::<4>().0 {
        let alpha = u16::from(p[3]);
        if alpha != 255 {
            for v in &mut p[..3] {
                *v = ((u16::from(*v) * alpha + 255 * (255 - alpha) + 127) / 255) as u8;
            }
            p[3] = 255;
        }
    }
}

pub fn preview(image: &RgbaImage, limit: usize) -> egui::ColorImage {
    let (w, h) = image.dimensions();
    let scale = limit as f64 / w.max(h) as f64;
    let resized;
    let image = if scale < 1. {
        let fit = |v| (f64::from(v) * scale).round().max(1.) as u32;
        resized = imageops::thumbnail(image, fit(w), fit(h));
        &resized
    } else {
        image
    };
    egui::ColorImage::from_rgba_premultiplied(
        [image.width() as usize, image.height() as usize],
        image.as_raw(),
    )
}

pub fn save_new(name: &str, extension: &str, bytes: &[u8]) -> Result<bool> {
    let Some(mut path) = rfd::FileDialog::new()
        .add_filter(extension.to_ascii_uppercase(), &[extension])
        .set_file_name(name)
        .save_file()
    else {
        return Ok(false);
    };
    if !path
        .extension()
        .is_some_and(|s| s.eq_ignore_ascii_case(extension))
    {
        path = path.with_added_extension(extension);
    }
    let mut file = File::create_new(path).context(
        "Choose an unused filename in a writable folder. Existing files are not replaced",
    )?;
    file.write_all(bytes)?;
    file.sync_all()?;
    Ok(true)
}

pub struct Task<T> {
    pub label: &'static str,
    result: Arc<Latest<Result<Option<T>>>>,
}

impl<T: Send + 'static> Task<T> {
    pub fn start(
        ctx: &egui::Context,
        label: &'static str,
        work: impl FnOnce() -> Result<Option<T>> + Send + 'static + std::panic::UnwindSafe,
    ) -> Self {
        let result = Latest::new(ctx);
        let out = result.clone();
        if let Err(e) = thread::Builder::new()
            .name("Image worker".into())
            .spawn(move || {
                let value = std::panic::catch_unwind(work).unwrap_or_else(|_| {
                    Err(anyhow::anyhow!("Processing failed. Try a smaller region."))
                });
                out.post(value);
            })
        {
            result.post(Err(e.into()));
        }
        Self { label, result }
    }

    pub fn take(&self) -> Option<Result<Option<T>>> {
        self.result.take()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn transparent_pixels_do_not_reveal_hidden_colour() {
        let mut image = RgbaImage::from_raw(2, 1, vec![5, 10, 15, 0, 0, 0, 255, 128]).unwrap();
        make_opaque(&mut image);
        assert_eq!(image.as_raw(), &[255, 255, 255, 255, 127, 127, 255, 255]);
    }
}
