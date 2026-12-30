//! A frozen desktop and picker on one per-monitor-aware worker thread.
use anyhow::{Context, Result, bail, ensure};
use image::RgbaImage;
use std::{
    cell::Cell,
    io,
    ptr::{null, null_mut},
    thread,
    time::{Duration, Instant},
};
use windows_sys::{
    Win32::{
        Foundation::*,
        Graphics::{Dwm::DwmFlush, Gdi::*},
        System::LibraryLoader::GetModuleHandleW,
        UI::{HiDpi::*, Input::KeyboardAndMouse::*, WindowsAndMessaging::*},
    },
    core::w,
};

#[derive(Clone, Copy)]
struct Desktop {
    left: i32,
    top: i32,
    width: i32,
    height: i32,
}

impl Desktop {
    fn bounds() -> Result<Self> {
        unsafe {
            let area = Self {
                left: GetSystemMetrics(SM_XVIRTUALSCREEN),
                top: GetSystemMetrics(SM_YVIRTUALSCREEN),
                width: GetSystemMetrics(SM_CXVIRTUALSCREEN),
                height: GetSystemMetrics(SM_CYVIRTUALSCREEN),
            };
            ensure!(
                area.width > 0
                    && area.height > 0
                    && i64::from(area.width) * i64::from(area.height) <= 80_000_000,
                "The desktop is unavailable or larger than 80 megapixels."
            );
            Ok(area)
        }
    }

    // The mouse endpoints are inclusive screen pixels. GDI rectangles are half-open.
    fn region(self, a: POINT, b: POINT) -> RECT {
        let x = |v: i32| (v - self.left).clamp(0, self.width - 1);
        let y = |v: i32| (v - self.top).clamp(0, self.height - 1);
        RECT {
            left: x(a.x.min(b.x)),
            top: y(a.y.min(b.y)),
            right: x(a.x.max(b.x)) + 1,
            bottom: y(a.y.max(b.y)) + 1,
        }
    }

    fn event_position(self, lp: LPARAM) -> Option<POINT> {
        // Use the queued event's client coordinates even if the cursor has moved
        // since the press. Very wide desktops exceed a signed 16-bit LPARAM axis.
        if self.width > i16::MAX as i32 || self.height > i16::MAX as i32 {
            return cursor();
        }
        Some(POINT {
            x: self.left + (lp as i16) as i32,
            y: self.top + ((lp >> 16) as i16) as i32,
        })
    }
}

struct Bitmap {
    dc: HDC,
    object: HBITMAP,
    previous: HGDIOBJ,
    pixels: *const u8,
    area: Desktop,
}

impl Bitmap {
    fn new(area: Desktop) -> Result<Self> {
        let info = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: area.width,
                biHeight: -area.height, // top-down, 4 bytes per pixel without padding
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB,
                ..Default::default()
            },
            ..Default::default()
        };
        unsafe {
            let mut ptr = null_mut();
            let dc = CreateCompatibleDC(null_mut());
            ensure!(!dc.is_null(), "Could not create a desktop drawing context.");
            let object = CreateDIBSection(dc, &info, DIB_RGB_COLORS, &mut ptr, null_mut(), 0);
            if object.is_null() || ptr.is_null() {
                DeleteDC(dc);
                bail!("Could not allocate the desktop bitmap.");
            }
            let previous = SelectObject(dc, object);
            if previous.is_null() {
                DeleteObject(object);
                DeleteDC(dc);
                bail!("Could not select the desktop bitmap.");
            }
            Ok(Self {
                dc,
                object,
                previous,
                pixels: ptr.cast(),
                area,
            })
        }
    }

    fn capture(area: Desktop) -> Result<Self> {
        let bitmap = Self::new(area)?;
        unsafe {
            let screen = GetDC(null_mut());
            ensure!(!screen.is_null(), "Could not access this desktop.");
            let ok = BitBlt(
                bitmap.dc,
                0,
                0,
                area.width,
                area.height,
                screen,
                area.left,
                area.top,
                SRCCOPY | CAPTUREBLT,
            );
            ReleaseDC(null_mut(), screen);
            ensure!(ok != 0, "Windows could not capture the desktop.");
        }
        Ok(bitmap)
    }

    fn dim(&self) -> Result<Self> {
        let dimmed = Self::new(self.area)?;
        let (w, h) = (self.area.width, self.area.height);
        let blend = BLENDFUNCTION {
            SourceConstantAlpha: 142,
            ..Default::default()
        };
        unsafe {
            ensure!(
                PatBlt(dimmed.dc, 0, 0, w, h, BLACKNESS) != 0
                    && AlphaBlend(dimmed.dc, 0, 0, w, h, self.dc, 0, 0, w, h, blend) != 0,
                "Could not prepare the region selector."
            );
        }
        Ok(dimmed)
    }

    fn crop(&self, r: RECT) -> Result<RgbaImage> {
        let width = (r.right - r.left) as u32;
        let height = (r.bottom - r.top) as u32;
        crate::source::check_size(width, height)?;
        let stride = self.area.width as usize * 4;
        // Synchronize GDI first. This DIB stays selected and alive for the entire read.
        let pixels = unsafe {
            ensure!(GdiFlush() != 0, "Could not read the desktop.");
            std::slice::from_raw_parts(self.pixels, stride * self.area.height as usize)
        };
        let mut result = RgbaImage::new(width, height);
        for (y, row) in result
            .as_mut()
            .chunks_exact_mut(width as usize * 4)
            .enumerate()
        {
            let offset = (y + r.top as usize) * stride + r.left as usize * 4;
            row.copy_from_slice(&pixels[offset..offset + row.len()]);
            for p in row.as_chunks_mut::<4>().0 {
                p.swap(0, 2);
                p[3] = 255;
            }
        }
        Ok(result)
    }
}

impl Drop for Bitmap {
    fn drop(&mut self) {
        unsafe {
            SelectObject(self.dc, self.previous);
            DeleteObject(self.object);
            DeleteDC(self.dc);
        }
    }
}

struct Picker {
    source: Bitmap,
    shade: Bitmap,
    start: Cell<Option<POINT>>,
    selected: Cell<Option<RECT>>,
}

fn cursor() -> Option<POINT> {
    let mut point = POINT::default();
    (unsafe { GetCursorPos(&mut point) } != 0).then_some(point)
}

impl Picker {
    fn paint(&self, hwnd: HWND) {
        let area = self.source.area;
        unsafe {
            let mut paint = PAINTSTRUCT::default();
            let dc = BeginPaint(hwnd, &mut paint);
            BitBlt(
                dc,
                0,
                0,
                area.width,
                area.height,
                self.shade.dc,
                0,
                0,
                SRCCOPY,
            );
            if let Some(point) = cursor() {
                let message = if let Some(start) = self.start.get() {
                    let r = area.region(start, point);
                    let (w, h) = (r.right - r.left, r.bottom - r.top);
                    BitBlt(
                        dc,
                        r.left,
                        r.top,
                        w,
                        h,
                        self.source.dc,
                        r.left,
                        r.top,
                        SRCCOPY,
                    );
                    SetDCBrushColor(dc, 0x00C4E660);
                    FrameRect(dc, &r, GetStockObject(DC_BRUSH));
                    format!("{w} × {h} px    ·    Release to capture")
                } else {
                    "Drag to select    ·    Esc or right-click to cancel".to_owned()
                };
                let mut info = MONITORINFO {
                    cbSize: size_of::<MONITORINFO>() as u32,
                    ..Default::default()
                };
                if GetMonitorInfoW(MonitorFromPoint(point, MONITOR_DEFAULTTONEAREST), &mut info)
                    != 0
                {
                    let monitor = info.rcMonitor;
                    let x = (monitor.left + monitor.right) / 2 - area.left;
                    let y = if point.y < monitor.top + 96 {
                        monitor.bottom - area.top - 64
                    } else {
                        monitor.top - area.top + 24
                    };
                    let mut label = RECT {
                        left: x - 200,
                        top: y,
                        right: x + 200,
                        bottom: y + 40,
                    };
                    SetDCBrushColor(dc, 0x00281A11);
                    FillRect(dc, &label, GetStockObject(DC_BRUSH));
                    SetBkMode(dc, TRANSPARENT as i32);
                    SetTextColor(dc, 0x00FFFFFF);
                    let text: Vec<_> = message.encode_utf16().collect();
                    DrawTextW(
                        dc,
                        text.as_ptr(),
                        text.len() as i32,
                        &mut label,
                        DT_CENTER | DT_VCENTER | DT_SINGLELINE,
                    );
                }
            }
            EndPaint(hwnd, &paint);
        }
    }

    fn pick(&self) -> Result<Option<RECT>> {
        unsafe {
            let class = WNDCLASSW {
                lpfnWndProc: Some(dispatch),
                hInstance: GetModuleHandleW(null()),
                hCursor: LoadCursorW(null_mut(), IDC_CROSS),
                lpszClassName: w!("RustyRegionPicker"),
                ..Default::default()
            };
            if RegisterClassW(&class) == 0 && GetLastError() != ERROR_CLASS_ALREADY_EXISTS {
                return Err(io::Error::last_os_error()).context("Could not register the selector");
            }
            let area = self.source.area;
            let hwnd = CreateWindowExW(
                WS_EX_TOPMOST | WS_EX_TOOLWINDOW,
                class.lpszClassName,
                w!("Select a region"),
                WS_POPUP,
                area.left,
                area.top,
                area.width,
                area.height,
                null_mut(),
                null_mut(),
                class.hInstance,
                null(),
            );
            if hwnd.is_null() {
                return Err(io::Error::last_os_error()).context("Could not create the selector");
            }
            // The window is created, pumped and destroyed synchronously inside this borrow.
            SetWindowLongPtrW(hwnd, GWLP_USERDATA, self as *const Self as isize);
            ShowWindow(hwnd, SW_SHOW);
            SetForegroundWindow(hwnd);
            SetFocus(hwnd);
            UpdateWindow(hwnd);
            let mut msg = MSG::default();
            let ok = loop {
                let status = GetMessageW(&mut msg, null_mut(), 0, 0);
                if status <= 0 {
                    break status == 0;
                }
                DispatchMessageW(&msg);
            };
            SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0);
            DestroyWindow(hwnd);
            ensure!(ok, "The region selector stopped unexpectedly.");
        }
        Ok(self.selected.get())
    }
}

unsafe extern "system" fn dispatch(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    unsafe {
        let state = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *const Picker;
        let Some(picker) = state.as_ref() else {
            return DefWindowProcW(hwnd, msg, wp, lp);
        };
        match msg {
            WM_PAINT => picker.paint(hwnd),
            WM_LBUTTONDOWN => {
                picker.start.set(picker.source.area.event_position(lp));
                SetCapture(hwnd);
                InvalidateRect(hwnd, null(), 0);
            }
            WM_MOUSEMOVE => {
                InvalidateRect(hwnd, null(), 0);
            }
            WM_LBUTTONUP => {
                if let (Some(a), Some(b)) =
                    (picker.start.take(), picker.source.area.event_position(lp))
                    && (a.x, a.y) != (b.x, b.y)
                {
                    picker.selected.set(Some(picker.source.area.region(a, b)));
                    PostQuitMessage(0);
                }
                ReleaseCapture();
                InvalidateRect(hwnd, null(), 0);
            }
            WM_KEYDOWN if wp == VK_ESCAPE as usize => PostQuitMessage(0),
            WM_CLOSE | WM_RBUTTONDOWN | WM_DISPLAYCHANGE | WM_KILLFOCUS => PostQuitMessage(0),
            WM_CAPTURECHANGED if picker.start.get().is_some() => PostQuitMessage(0),
            _ => return DefWindowProcW(hwnd, msg, wp, lp),
        }
        0
    }
}

struct Restore(HWND);

impl Drop for Restore {
    fn drop(&mut self) {
        unsafe {
            ShowWindowAsync(self.0, SW_SHOW);
            pulse_ui::native::activate(self.0 as isize);
        }
    }
}

pub fn select(hwnd: isize) -> Result<Option<RgbaImage>> {
    let hwnd = hwnd as HWND;
    ensure!(!hwnd.is_null(), "The main window is unavailable.");
    let _restore = Restore(hwnd);
    unsafe {
        // This short-lived capture thread must never mix DPI-virtualized and physical pixels.
        ensure!(
            !SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2).is_null(),
            "Per-monitor DPI support is required for accurate capture."
        );
        ShowWindowAsync(hwnd, SW_HIDE);
        let start = Instant::now();
        while IsWindowVisible(hwnd) != 0 {
            ensure!(
                start.elapsed() < Duration::from_secs(2),
                "Could not hide the main window."
            );
            thread::sleep(Duration::from_millis(10));
        }
        DwmFlush();
    }
    let source = Bitmap::capture(Desktop::bounds()?)?;
    let picker = Picker {
        shade: source.dim()?,
        source,
        start: Cell::new(None),
        selected: Cell::new(None),
    };
    picker.pick()?.map(|r| picker.source.crop(r)).transpose()
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    #[test]
    fn reversed_selection_spans_negative_and_primary_display_origins() {
        let area = Desktop {
            left: -1920,
            top: -200,
            width: 4480,
            height: 1640,
        };
        let start = area.event_position(2079 | (299 << 16)).unwrap();
        let r = area.region(start, POINT { x: -100, y: -50 });
        assert_eq!((r.left, r.top, r.right, r.bottom), (1820, 150, 2080, 300));
        let r = area.region(POINT { x: -2100, y: -500 }, POINT { x: 3500, y: 2000 });
        assert_eq!((r.left, r.top, r.right, r.bottom), (0, 0, 4480, 1640));
    }

    #[test]
    fn crop_reads_opaque_top_down_pixels_at_physical_offsets() {
        let area = Desktop {
            left: -2,
            top: 0,
            width: 3,
            height: 2,
        };
        let bitmap = Bitmap::new(area).unwrap();
        unsafe {
            SetPixel(bitmap.dc, 1, 0, 0x00332211);
            SetPixel(bitmap.dc, 1, 1, 0x00665544);
        }
        let r = area.region(POINT { x: -1, y: 1 }, POINT { x: -1, y: 0 });
        assert_eq!(
            bitmap.crop(r).unwrap().as_raw(),
            &[17, 34, 51, 255, 68, 85, 102, 255]
        );
    }

    pub fn sample() -> RgbaImage {
        let area = Desktop {
            left: 0,
            top: 0,
            width: 1000,
            height: 200,
        };
        let bitmap = Bitmap::new(area).unwrap();
        unsafe {
            PatBlt(bitmap.dc, 0, 0, area.width, area.height, WHITENESS);
            let font = CreateFontW(
                -54,
                0,
                0,
                0,
                FW_NORMAL as i32,
                0,
                0,
                0,
                DEFAULT_CHARSET.into(),
                0,
                0,
                ANTIALIASED_QUALITY.into(),
                0,
                w!("Segoe UI"),
            );
            let previous = SelectObject(bitmap.dc, font);
            TextOutW(bitmap.dc, 100, 20, w!("1234567890"), 10);
            TextOutW(bitmap.dc, 620, 20, w!("1234567890"), 10);
            TextOutW(bitmap.dc, 100, 110, w!("3456"), 4);
            TextOutW(bitmap.dc, 620, 110, w!("7890"), 4);
            SelectObject(bitmap.dc, previous);
            DeleteObject(font);
        }
        bitmap
            .crop(RECT {
                left: 0,
                top: 0,
                right: area.width,
                bottom: area.height,
            })
            .unwrap()
    }

    #[test]
    #[ignore = "requires an installed Windows OCR language using Latin digits"]
    fn installed_ocr_reads_synthetic_gdi_bitmap_and_locates_text() {
        let image = sample();
        let result = crate::ocr::recognize(&image).unwrap();
        let digits: String = result.text.chars().filter(char::is_ascii_digit).collect();
        assert!(
            digits.contains("34567"),
            "Unexpected synthetic reading: {digits}"
        );
        let first = result.words[0].rect;
        assert!((90..120).contains(&first.left) && (15..50).contains(&first.top));
        assert!(first.bottom > 55 && first.bottom < 100);
    }
}
