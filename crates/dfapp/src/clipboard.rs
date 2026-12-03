//! Figures on the clipboard.
//!
//! The clipboard holds one content in several formats at once, and the
//! program that pastes picks the best one it reads. An image (bitmap) has a
//! format every program reads; a vector drawing has none that all share. On
//! Windows the figure goes on the clipboard as an enhanced metafile (EMF,
//! what Word, PowerPoint and Visio paste as a vector picture), as SVG
//! (`image/svg+xml`, read by Inkscape and recent Office versions), as PNG
//! and as a device-independent bitmap. Elsewhere it goes as an image.

use crate::figure::{self, Figure};
use eframe::egui;

/// Largest side of a copied image, in pixels.
const MAX_PX: f32 = 6000.0;

fn image_scale(fig: &Figure, dpi: f32) -> f32 {
    let s = dpi / 72.0;
    s.min(MAX_PX / fig.w.max(fig.h).max(1.0))
}

/// Copy a figure: as vector drawing and image where the system allows it
/// (`vector`), else as an image. Returns what was copied.
pub fn copy(ctx: &egui::Context, fig: &Figure, dpi: f32, vector: bool) -> Result<&'static str, String> {
    #[cfg(windows)]
    if vector {
        win::copy(fig, dpi, image_scale(fig, dpi))?;
        return Ok("Figure copied as a vector drawing (EMF, SVG) and an image: paste it into Word, PowerPoint, Inkscape…");
    }
    let _ = vector;
    let r = figure::rasterize(fig, image_scale(fig, dpi)).ok_or("could not draw the figure")?;
    ctx.copy_image(egui::ColorImage::from_rgba_unmultiplied([r.width as usize, r.height as usize], &r.rgba));
    Ok(if cfg!(windows) { "Figure copied as an image" } else { "Figure copied as an image (vector copy is available on Windows; use Export for SVG, PDF or EMF)" })
}

/// Whether [`copy`] puts a vector drawing on the clipboard here.
pub const VECTOR: bool = cfg!(windows);

#[cfg(windows)]
mod win {
    use super::*;
    use windows_sys::Win32::Foundation::{GlobalFree, HANDLE};
    use windows_sys::Win32::Graphics::Gdi::SetEnhMetaFileBits;
    use windows_sys::Win32::System::DataExchange::{CloseClipboard, EmptyClipboard, OpenClipboard, RegisterClipboardFormatW, SetClipboardData};
    use windows_sys::Win32::System::Memory::{GlobalAlloc, GlobalLock, GlobalUnlock, GMEM_MOVEABLE};
    use windows_sys::Win32::System::Ole::{CF_DIB, CF_ENHMETAFILE};

    fn wide(s: &str) -> Vec<u16> {
        s.encode_utf16().chain([0]).collect()
    }

    /// Bitmap with a BITMAPINFOHEADER, 32 bits, bottom-up rows, on white.
    fn dib(r: &figure::Raster, dpi: f32) -> Vec<u8> {
        let (w, h) = (r.width, r.height);
        let ppm = (dpi / 0.0254).round() as i32;
        let mut b = Vec::with_capacity(40 + (w * h * 4) as usize);
        for v in [40i32, w as i32, h as i32] {
            b.extend_from_slice(&v.to_le_bytes());
        }
        b.extend_from_slice(&1u16.to_le_bytes());
        b.extend_from_slice(&32u16.to_le_bytes());
        for v in [0i32, (w * h * 4) as i32, ppm, ppm, 0, 0] {
            b.extend_from_slice(&v.to_le_bytes());
        }
        for row in (0..h as usize).rev() {
            for p in r.rgba[row * w as usize * 4..(row + 1) * w as usize * 4].chunks_exact(4) {
                let a = p[3] as u32;
                let mix = |c: u8| ((c as u32 * a + 255 * (255 - a)) / 255) as u8;
                b.extend_from_slice(&[mix(p[2]), mix(p[1]), mix(p[0]), 255]);
            }
        }
        b
    }

    unsafe fn put(format: u32, data: &[u8]) {
        let g = GlobalAlloc(GMEM_MOVEABLE, data.len());
        if g.is_null() {
            return;
        }
        let p = GlobalLock(g) as *mut u8;
        if p.is_null() {
            GlobalFree(g);
            return;
        }
        std::ptr::copy_nonoverlapping(data.as_ptr(), p, data.len());
        GlobalUnlock(g);
        if SetClipboardData(format, g as HANDLE).is_null() {
            GlobalFree(g);
        }
    }

    pub fn copy(fig: &Figure, dpi: f32, scale: f32) -> Result<(), String> {
        let emf = figure::to_emf(fig);
        let svg = figure::to_svg(fig);
        let r = figure::rasterize(fig, scale).ok_or("could not draw the figure")?;
        let png = figure::png_bytes(&r, scale * 72.0)?;
        let bmp = dib(&r, dpi);
        unsafe {
            if OpenClipboard(std::ptr::null_mut()) == 0 {
                return Err("the clipboard is in use by another program".into());
            }
            EmptyClipboard();
            let h = SetEnhMetaFileBits(emf.len() as u32, emf.as_ptr());
            if !h.is_null() {
                SetClipboardData(CF_ENHMETAFILE as u32, h as HANDLE);
            }
            put(RegisterClipboardFormatW(wide("PNG").as_ptr()), &png);
            put(RegisterClipboardFormatW(wide("image/svg+xml").as_ptr()), svg.as_bytes());
            put(CF_DIB as u32, &bmp);
            CloseClipboard();
        }
        Ok(())
    }
}
