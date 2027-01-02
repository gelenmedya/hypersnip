//! Authentic Windows system cursor bitmaps loaded via `LoadImageW` and rasterized with `DrawIconEx`
//! so `Tool::Cursor` renders exact OS cursors in both live GPUI overlays and exported PNGs.

use std::sync::{Arc, OnceLock};

use gpui_kit::RenderImage;
use image::{Frame as ImgFrame, ImageBuffer, Rgba};
use windows::Win32::Graphics::Gdi::{
    BI_RGB, BITMAPINFO, BITMAPINFOHEADER, CreateCompatibleDC, CreateDIBSection, DIB_RGB_COLORS, DeleteDC, DeleteObject, SelectObject,
};
use windows::Win32::UI::WindowsAndMessaging::{
    DI_NORMAL, DrawIconEx, GetIconInfo, HICON, IDC_ARROW, IDC_CROSS, IDC_HAND, IDC_HELP, IDC_IBEAM, IDC_NO, IDC_SIZEALL, IDC_SIZENS, IDC_SIZENWSE, IDC_SIZEWE, IDC_WAIT,
    IMAGE_CURSOR, LR_DEFAULTSIZE, LR_SHARED, LoadImageW,
};

use crate::annot::model::CursorStyle;

const BITMAP_SIZE: u32 = 64;

#[derive(Clone)]
pub struct CursorBitmap {
    pub w: u32,
    pub h: u32,
    /// Hotspot fraction inside `[0.0, 1.0]` along X/Y.
    pub hot_x: f32,
    pub hot_y: f32,
    /// Premultiplied/straight RGBA bytes (`tiny-skia` export).
    pub rgba: Vec<u8>,
    /// Cached GPUI `RenderImage` (BGRA) for live overlay rendering.
    pub image: Arc<RenderImage>,
}

fn idc_for(style: CursorStyle) -> windows::core::PCWSTR {
    match style {
        CursorStyle::Arrow => IDC_ARROW,
        CursorStyle::Hand => IDC_HAND,
        CursorStyle::Crosshair => IDC_CROSS,
        CursorStyle::IBeam => IDC_IBEAM,
        CursorStyle::Move => IDC_SIZEALL,
        CursorStyle::Wait => IDC_WAIT,
        CursorStyle::Help => IDC_HELP,
        CursorStyle::No => IDC_NO,
        CursorStyle::ResizeNS => IDC_SIZENS,
        CursorStyle::ResizeEW => IDC_SIZEWE,
        CursorStyle::ResizeNWSE => IDC_SIZENWSE,
    }
}

/// Loads and caches the authentic Windows system cursor bitmap for `style`.
pub fn get(style: CursorStyle) -> Option<&'static CursorBitmap> {
    static CACHE: [OnceLock<Option<CursorBitmap>>; 11] = [
        OnceLock::new(),
        OnceLock::new(),
        OnceLock::new(),
        OnceLock::new(),
        OnceLock::new(),
        OnceLock::new(),
        OnceLock::new(),
        OnceLock::new(),
        OnceLock::new(),
        OnceLock::new(),
        OnceLock::new(),
    ];
    let idx = match style {
        CursorStyle::Arrow => 0,
        CursorStyle::Hand => 1,
        CursorStyle::Crosshair => 2,
        CursorStyle::IBeam => 3,
        CursorStyle::Move => 4,
        CursorStyle::Wait => 5,
        CursorStyle::Help => 6,
        CursorStyle::No => 7,
        CursorStyle::ResizeNS => 8,
        CursorStyle::ResizeEW => 9,
        CursorStyle::ResizeNWSE => 10,
    };
    CACHE[idx].get_or_init(|| load_cursor_bitmap(style)).as_ref()
}

fn render_on_bg(hicon: HICON, size: u32, bg: u8) -> Option<Vec<u8>> {
    unsafe {
        let hdc = CreateCompatibleDC(None);
        if hdc.0.is_null() {
            return None;
        }
        let bmi = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: core::mem::size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: size as i32,
                biHeight: -(size as i32), // top-down
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB.0,
                ..Default::default()
            },
            ..Default::default()
        };
        let mut bits: *mut core::ffi::c_void = core::ptr::null_mut();
        let Ok(hbm) = CreateDIBSection(Some(hdc), &bmi, DIB_RGB_COLORS, &mut bits, None, 0) else {
            let _ = DeleteDC(hdc);
            return None;
        };
        if hbm.0.is_null() || bits.is_null() {
            if !hbm.0.is_null() {
                let _ = DeleteObject(hbm.into());
            }
            let _ = DeleteDC(hdc);
            return None;
        }
        let old = SelectObject(hdc, hbm.into());
        let len = (size * size * 4) as usize;
        let slice = core::slice::from_raw_parts_mut(bits as *mut u8, len);
        for px in slice.chunks_exact_mut(4) {
            px[0] = bg;
            px[1] = bg;
            px[2] = bg;
            px[3] = 255;
        }
        let ok = DrawIconEx(hdc, 0, 0, hicon, size as i32, size as i32, 0, None, DI_NORMAL).is_ok();
        let _ = windows::Win32::Graphics::Gdi::GdiFlush();
        let out = ok.then(|| slice.to_vec());
        let _ = SelectObject(hdc, old);
        let _ = DeleteObject(hbm.into());
        let _ = DeleteDC(hdc);
        out
    }
}

/// Renders the system cursor twice (on black and on white) to recover exact alpha and straight RGB
/// for both ARGB color cursors and monochrome XOR/AND cursors (`IDC_IBEAM`, `IDC_CROSS`).
fn load_cursor_bitmap(style: CursorStyle) -> Option<CursorBitmap> {
    unsafe {
        let h = LoadImageW(None, idc_for(style), IMAGE_CURSOR, 0, 0, LR_DEFAULTSIZE | LR_SHARED).ok()?;
        if h.0.is_null() {
            return None;
        }
        let hicon = HICON(h.0);
        let mut info = windows::Win32::UI::WindowsAndMessaging::ICONINFO::default();
        let (mut hot_x, mut hot_y) = (0.0f32, 0.0f32);
        if GetIconInfo(hicon, &mut info).is_ok() {
            let mut bm_w = 32.0f32;
            let mut bm_h = 32.0f32;
            if !info.hbmColor.0.is_null() {
                let mut bm = windows::Win32::Graphics::Gdi::BITMAP::default();
                if windows::Win32::Graphics::Gdi::GetObjectW(
                    info.hbmColor.into(),
                    core::mem::size_of::<windows::Win32::Graphics::Gdi::BITMAP>() as i32,
                    Some(&mut bm as *mut _ as *mut core::ffi::c_void),
                ) > 0
                {
                    bm_w = (bm.bmWidth as f32).max(1.0);
                    bm_h = (bm.bmHeight as f32).max(1.0);
                }
                let _ = DeleteObject(info.hbmColor.into());
            } else if !info.hbmMask.0.is_null() {
                let mut bm = windows::Win32::Graphics::Gdi::BITMAP::default();
                if windows::Win32::Graphics::Gdi::GetObjectW(
                    info.hbmMask.into(),
                    core::mem::size_of::<windows::Win32::Graphics::Gdi::BITMAP>() as i32,
                    Some(&mut bm as *mut _ as *mut core::ffi::c_void),
                ) > 0
                {
                    bm_w = (bm.bmWidth as f32).max(1.0);
                    // Monochrome cursors pack AND + XOR masks vertically.
                    bm_h = ((bm.bmHeight / 2).max(1) as f32).max(1.0);
                }
            }
            if !info.hbmMask.0.is_null() {
                let _ = DeleteObject(info.hbmMask.into());
            }
            hot_x = (info.xHotspot as f32 / bm_w).clamp(0.0, 1.0);
            hot_y = (info.yHotspot as f32 / bm_h).clamp(0.0, 1.0);
        }
        // Note: LR_SHARED cursors must NOT be passed to DestroyCursor/DestroyIcon.
        let black = render_on_bg(hicon, BITMAP_SIZE, 0)?;
        let white = render_on_bg(hicon, BITMAP_SIZE, 255)?;

        let n = (BITMAP_SIZE * BITMAP_SIZE) as usize;
        let mut rgba = vec![0u8; n * 4];
        let mut bgra = vec![0u8; n * 4];
        let is_mono_xor = matches!(style, CursorStyle::IBeam | CursorStyle::Crosshair);
        for i in 0..n {
            let o = i * 4;
            let (bb, bg, br) = (black[o] as f32, black[o + 1] as f32, black[o + 2] as f32);
            let (wb, wg, wr) = (white[o] as f32, white[o + 1] as f32, white[o + 2] as f32);
            // Invert-XOR detection for monochrome IBeam/Crosshair: on black it is white, on white it is black.
            if is_mono_xor && br > 180.0 && wr < 75.0 {
                // Solid dark stroke with crisp visibility.
                rgba[o..o + 4].copy_from_slice(&[20, 20, 20, 255]);
                bgra[o..o + 4].copy_from_slice(&[20, 20, 20, 255]);
                continue;
            }
            let alpha = ((255.0 - ((wr - br) + (wg - bg) + (wb - bb)) / 3.0)).clamp(0.0, 255.0);
            if alpha <= 1.0 {
                continue;
            }
            // `render_on_bg(..., 0)` already yields premultiplied RGB (`r,g,b <= a`) for `tiny_skia`.
            let pr = br.clamp(0.0, alpha).round() as u8;
            let pg = bg.clamp(0.0, alpha).round() as u8;
            let pb = bb.clamp(0.0, alpha).round() as u8;
            let r = (br * 255.0 / alpha).clamp(0.0, 255.0) as u8;
            let g = (bg * 255.0 / alpha).clamp(0.0, 255.0) as u8;
            let b = (bb * 255.0 / alpha).clamp(0.0, 255.0) as u8;
            let a = alpha.round() as u8;
            rgba[o..o + 4].copy_from_slice(&[pr, pg, pb, a]);
            bgra[o..o + 4].copy_from_slice(&[b, g, r, a]);
        }
        // Monochrome IBeam/Crosshair benefit from a subtle 1px white halo for dark backgrounds.
        if is_mono_xor {
            let src = rgba.clone();
            let s = BITMAP_SIZE as usize;
            for y in 0..s {
                for x in 0..s {
                    let o = (y * s + x) * 4;
                    if src[o + 3] > 0 {
                        continue;
                    }
                    let mut near = false;
                    for dy in -1i32..=1 {
                        for dx in -1i32..=1 {
                            let (nx, ny) = (x as i32 + dx, y as i32 + dy);
                            if nx >= 0 && ny >= 0 && nx < s as i32 && ny < s as i32 && src[(ny as usize * s + nx as usize) * 4 + 3] > 200 {
                                near = true;
                            }
                        }
                    }
                    if near {
                        rgba[o..o + 4].copy_from_slice(&[240, 240, 240, 240]);
                        bgra[o..o + 4].copy_from_slice(&[255, 255, 255, 240]);
                    }
                }
            }
        }
        let buf = ImageBuffer::<Rgba<u8>, Vec<u8>>::from_raw(BITMAP_SIZE, BITMAP_SIZE, bgra)?;
        let image = Arc::new(RenderImage::new(vec![ImgFrame::new(buf)]));
        Some(CursorBitmap { w: BITMAP_SIZE, h: BITMAP_SIZE, hot_x, hot_y, rgba, image })
    }
}
