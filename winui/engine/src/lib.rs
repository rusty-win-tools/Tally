use anyhow::{Result, ensure};
use windows_sys::Win32::UI::WindowsAndMessaging::{GetForegroundWindow, GetWindowThreadProcessId};

// Reuse the native picker without linking the classic UI. It only needs the
// activation callback below and the same image limit as the file importer.
extern crate self as pulse_ui;
#[path = r"..\..\..\src\capture.rs"]
mod capture;
#[path = r"..\..\..\src\estimate.rs"]
pub mod estimate;
#[path = r"..\..\..\src\ocr.rs"]
pub mod ocr;
#[path = r"..\..\..\src\prices.rs"]
pub mod prices;

mod native {
    use windows_sys::Win32::UI::WindowsAndMessaging::SetForegroundWindow;

    pub(super) fn activate(hwnd: isize) {
        unsafe { SetForegroundWindow(hwnd as _) };
    }
}

pub mod source {
    use anyhow::{Result, ensure};

    pub fn check_size(width: u32, height: u32) -> Result<()> {
        ensure!(
            width.min(height) > 0
                && width.max(height) <= 32_768
                && u64::from(width) * u64::from(height) <= 40_000_000,
            "Use an image or region up to 40 megapixels and 32,768 pixels per side"
        );
        Ok(())
    }
}

pub fn select_region(owner: isize, pid: u32) -> Result<Option<image::RgbaImage>> {
    std::thread::spawn(move || {
        let mut process = 0;
        let foreground = unsafe { GetForegroundWindow() };
        ensure!(
            !foreground.is_null()
                && foreground as isize == owner
                && unsafe { GetWindowThreadProcessId(foreground, &mut process) } != 0
                && process == pid,
            "Bring Tally to the foreground before selecting a region"
        );
        capture::select(owner)
    })
    .join()
    .map_err(|_| anyhow::anyhow!("The region picker stopped unexpectedly"))?
}
