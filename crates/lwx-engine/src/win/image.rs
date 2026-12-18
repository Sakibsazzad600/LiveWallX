//! Static images (and frozen frames) decoded with Windows Imaging Component and
//! scaled once to the screen size, then painted with GDI. A 1080p image costs
//! ~8 MB, no GPU context and no video decoder.

use lwx_common::config::{Fit, WallpaperSettings};
use std::path::Path;
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::Graphics::Imaging::*;
use windows::Win32::System::Com::*;
use windows::core::HSTRING;

pub struct Picture {
    bmp: HBITMAP,
    /// Where to draw it inside the host (may be partly off-screen for Fill).
    x: i32,
    y: i32,
    w: i32,
    h: i32,
}

impl Picture {
    pub fn paint(&self, hdc: HDC, rc: &RECT) {
        unsafe {
            let black = GetStockObject(BLACK_BRUSH);
            // Black around letterboxed images.
            if self.x > 0 || self.y > 0 || self.x + self.w < rc.right || self.y + self.h < rc.bottom {
                FillRect(hdc, rc, HBRUSH(black.0));
            }
            let mem = CreateCompatibleDC(Some(hdc));
            let old = SelectObject(mem, HGDIOBJ(self.bmp.0));
            let _ = BitBlt(hdc, self.x, self.y, self.w, self.h, Some(mem), 0, 0, SRCCOPY);
            SelectObject(mem, old);
            let _ = DeleteDC(mem);
        }
    }
}

impl Drop for Picture {
    fn drop(&mut self) {
        unsafe {
            let _ = DeleteObject(HGDIOBJ(self.bmp.0));
        }
    }
}

/// Decode `path`, scale it for a `sw` x `sh` screen with the given settings.
pub fn load(path: &Path, sw: i32, sh: i32, s: &WallpaperSettings) -> Result<Picture, String> {
    unsafe { load_inner(path, sw, sh, s).map_err(|e| format!("{}: {e}", path.display())) }
}

unsafe fn load_inner(path: &Path, sw: i32, sh: i32, s: &WallpaperSettings) -> windows::core::Result<Picture> {
    unsafe {
        let factory: IWICImagingFactory = CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)?;
        let decoder = factory.CreateDecoderFromFilename(
            &HSTRING::from(path.as_os_str()),
            None,
            GENERIC_READ,
            WICDecodeMetadataCacheOnDemand,
        )?;
        let frame = decoder.GetFrame(0)?;
        let (mut iw, mut ih) = (0u32, 0u32);
        frame.GetSize(&mut iw, &mut ih)?;
        let conv = factory.CreateFormatConverter()?;
        conv.Initialize(
            &frame,
            &GUID_WICPixelFormat32bppPBGRA,
            WICBitmapDitherTypeNone,
            None,
            0.0,
            WICBitmapPaletteTypeCustom,
        )?;

        let (sw_f, sh_f, iw_f, ih_f) = (sw as f64, sh as f64, iw.max(1) as f64, ih.max(1) as f64);
        let (tw, th) = match s.fit {
            Fit::Fill => {
                let k = (sw_f / iw_f).max(sh_f / ih_f);
                ((iw_f * k).round(), (ih_f * k).round())
            }
            Fit::Fit => {
                let k = (sw_f / iw_f).min(sh_f / ih_f);
                ((iw_f * k).round(), (ih_f * k).round())
            }
            Fit::Stretch => (sw_f, sh_f),
            Fit::Center => (iw_f, ih_f),
        };
        let (tw, th) = (tw.max(1.0) as u32, th.max(1.0) as u32);
        let scaler = factory.CreateBitmapScaler()?;
        scaler.Initialize(&conv, tw, th, WICBitmapInterpolationModeHighQualityCubic)?;

        let stride = tw * 4;
        let mut buf = vec![0u8; (stride * th) as usize];
        scaler.CopyPixels(std::ptr::null(), stride, &mut buf)?;
        adjust(&mut buf, tw as usize, th as usize, s);

        let bi = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: tw as i32,
                biHeight: -(th as i32), // top-down
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB.0,
                ..Default::default()
            },
            ..Default::default()
        };
        let mut bits: *mut core::ffi::c_void = std::ptr::null_mut();
        let bmp = CreateDIBSection(None, &bi, DIB_RGB_COLORS, &mut bits, None, 0)?;
        std::ptr::copy_nonoverlapping(buf.as_ptr(), bits as *mut u8, buf.len());

        // Alignment: -1 = left/top, 0 = center, 1 = right/bottom.
        let free_x = sw - tw as i32;
        let free_y = sh - th as i32;
        let x = (free_x as f32 * (s.align_x.clamp(-1.0, 1.0) + 1.0) / 2.0).round() as i32;
        let y = (free_y as f32 * (s.align_y.clamp(-1.0, 1.0) + 1.0) / 2.0).round() as i32;
        Ok(Picture { bmp, x, y, w: tw as i32, h: th as i32 })
    }
}

/// Brightness / contrast / saturation / gamma / mirror, applied once at load time.
fn adjust(buf: &mut [u8], w: usize, h: usize, s: &WallpaperSettings) {
    if s.mirror {
        for row in buf.chunks_exact_mut(w * 4).take(h) {
            for x in 0..w / 2 {
                for c in 0..4 {
                    row.swap(x * 4 + c, (w - 1 - x) * 4 + c);
                }
            }
        }
    }
    if s.brightness == 0 && s.contrast == 0 && s.saturation == 0 && s.gamma == 0 {
        return;
    }
    let b = s.brightness as f32 / 100.0 * 255.0 * 0.5;
    let c = 1.0 + s.contrast as f32 / 100.0;
    let sat = 1.0 + s.saturation as f32 / 100.0;
    let g = (1.0 - s.gamma as f32 / 200.0).clamp(0.2, 3.0);
    // Lookup table for brightness/contrast/gamma.
    let mut lut = [0u8; 256];
    for (i, v) in lut.iter_mut().enumerate() {
        let mut f = (i as f32 - 128.0) * c + 128.0 + b;
        f = (f / 255.0).clamp(0.0, 1.0).powf(g) * 255.0;
        *v = f.round().clamp(0.0, 255.0) as u8;
    }
    for px in buf.chunks_exact_mut(4) {
        let (mut bl, mut gr, mut rd) = (px[0] as f32, px[1] as f32, px[2] as f32);
        if sat != 1.0 {
            let l = 0.114 * bl + 0.587 * gr + 0.299 * rd;
            bl = l + (bl - l) * sat;
            gr = l + (gr - l) * sat;
            rd = l + (rd - l) * sat;
        }
        px[0] = lut[bl.clamp(0.0, 255.0) as usize];
        px[1] = lut[gr.clamp(0.0, 255.0) as usize];
        px[2] = lut[rd.clamp(0.0, 255.0) as usize];
    }
}
