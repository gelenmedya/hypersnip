//! Text for the file, drawn by Windows' own GDI into a coverage mask (grey anti-aliasing, no ClearType: the mask is laid over any
//! colour, so it must not carry sub-pixel colour fringes). The picture is written by `raster.rs`, which is pure Rust; the only thing it
//! asks the system for is this mask. Why GDI and not a font crate: the machine already has the font the overlay writes in (the overlay
//! asks GPUI for the same family), a font crate would need a font file shipped with the program and a shaping engine for the scripts
//! the interface speaks, and the program is Windows-only anyway.
//!
//! Nothing here keeps a handle: every call makes its device context, font and bitmap and deletes them again.

use std::borrow::Cow;
use std::ffi::c_void;
use std::sync::Once;

use windows::Win32::Foundation::SIZE;
use windows::Win32::Graphics::Gdi::{
    ANTIALIASED_QUALITY, AddFontMemResourceEx, BI_RGB, BITMAPINFO, BITMAPINFOHEADER, CLIP_DEFAULT_PRECIS, CreateCompatibleDC, CreateDIBSection, CreateFontW, DEFAULT_CHARSET, DIB_RGB_COLORS, DeleteDC,
    DeleteObject, GetTextExtentPoint32W, GetTextMetricsW, HGDIOBJ, OUT_TT_PRECIS, SelectObject, SetBkMode, SetTextColor, TEXTMETRICW, TRANSPARENT, TextOutW,
};
use windows::core::PCWSTR;

use super::model::LINE_HEIGHT;

const FONT_AMATIC_REGULAR: &[u8] = include_bytes!("../../assets/fonts/AmaticSC-Regular.ttf");
const FONT_AMATIC_BOLD: &[u8] = include_bytes!("../../assets/fonts/AmaticSC-Bold.ttf");
const FONT_DOSIS_LIGHT: &[u8] = include_bytes!("../../assets/fonts/Dosis-Light.ttf");
const FONT_MONTSERRAT_REGULAR: &[u8] = include_bytes!("../../assets/fonts/Montserrat-Regular.ttf");
const FONT_MONTSERRAT_BOLD: &[u8] = include_bytes!("../../assets/fonts/Montserrat-Bold.ttf");

const BUNDLED_FONTS: [&[u8]; 5] = [FONT_AMATIC_REGULAR, FONT_AMATIC_BOLD, FONT_DOSIS_LIGHT, FONT_MONTSERRAT_REGULAR, FONT_MONTSERRAT_BOLD];

/// Bytes of the bundled fonts for registration with GPUI's text system at startup.
pub fn gpui_font_bytes() -> Vec<Cow<'static, [u8]>> {
    BUNDLED_FONTS.into_iter().map(Cow::Borrowed).collect()
}

/// Registers the bundled fonts with GDI in-process (once). The handles stay alive for the process lifetime so `CreateFontW` can resolve them.
pub fn register_gdi_fonts() {
    static INIT: Once = Once::new();
    INIT.call_once(|| {
        for data in BUNDLED_FONTS {
            let mut installed = 0u32;
            let _ = unsafe { AddFontMemResourceEx(data.as_ptr() as *const c_void, data.len() as u32, None, &mut installed) };
        }
    });
}

/// The family both the overlay and the file write annotations in.
pub const FAMILY: &str = "Segoe UI";
/// The weight of the text (semi-bold reads on any picture).
const WEIGHT: i32 = 600;

/// Coverage of a text: `a[y * w + x]` is how much of the pixel the glyphs cover, 0 to 255.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Mask {
    pub w: u32,
    pub h: u32,
    pub a: Vec<u8>,
}

struct Dc {
    dc: windows::Win32::Graphics::Gdi::HDC,
}

impl Dc {
    fn new() -> Option<Dc> {
        let dc = unsafe { CreateCompatibleDC(None) };
        (!dc.is_invalid()).then_some(Dc { dc })
    }
}

impl Drop for Dc {
    fn drop(&mut self) {
        unsafe {
            let _ = DeleteDC(self.dc);
        }
    }
}

fn font_for_styled(em: f32, family: &str, bold: bool, italic: bool, underline: bool, strike: bool) -> windows::Win32::Graphics::Gdi::HFONT {
    register_gdi_fonts();
    let h = -(em.round().max(1.0) as i32);
    let weight = if bold { 700 } else { WEIGHT };
    let mut face_w: Vec<u16> = family.encode_utf16().collect();
    face_w.push(0);
    unsafe {
        CreateFontW(
            h,
            0,
            0,
            0,
            weight,
            u32::from(italic),
            u32::from(underline),
            u32::from(strike),
            DEFAULT_CHARSET,
            OUT_TT_PRECIS,
            CLIP_DEFAULT_PRECIS,
            ANTIALIASED_QUALITY,
            0,
            PCWSTR(face_w.as_ptr()),
        )
    }
}

fn font_for(em: f32, family: &str) -> windows::Win32::Graphics::Gdi::HFONT {
    font_for_styled(em, family, false, false, false, false)
}

/// Renders a multi-line rich-span styled coverage mask (`spans` override `base` over char ranges).
pub fn render_font_spans(
    text: &str,
    em: f32,
    family: &str,
    base: crate::annot::model::TextStyleFlags,
    spans: &[crate::annot::model::TextSpan],
    align: u8,
    box_w: Option<f32>,
) -> Option<Mask> {
    if spans.is_empty() {
        return render_font_styled(text, em, family, base.bold, base.italic, base.underline, base.strike, align, box_w);
    }
    if text.trim().is_empty() || !em.is_finite() || em <= 0.0 {
        return None;
    }
    let any_bold = base.bold || spans.iter().any(|sp| sp.style.bold);
    let any_italic = base.italic || spans.iter().any(|sp| sp.style.italic);
    let measured = measure_font_styled(text, em, family, any_bold, any_italic)?;
    let wf = box_w.filter(|v| v.is_finite() && *v > 0.0).map_or(measured, |bw| bw.max(measured).max(em));
    let hf = text.split('\n').count() as f32 * em * LINE_HEIGHT;
    if !wf.is_finite() || !hf.is_finite() {
        return None;
    }
    let (w, h) = ((wf.ceil() as i32 + 8).max(1), (hf.ceil() as i32 + 2).max(1));
    let dc = Dc::new()?;
    let bmi = BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER { biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32, biWidth: w, biHeight: -h, biPlanes: 1, biBitCount: 32, biCompression: BI_RGB.0, ..Default::default() },
        ..Default::default()
    };
    let mut bits: *mut c_void = std::ptr::null_mut();
    let bmp = unsafe { CreateDIBSection(Some(dc.dc), &bmi, DIB_RGB_COLORS, &mut bits, None, 0) }.ok()?;
    if bits.is_null() {
        unsafe { let _ = DeleteObject(HGDIOBJ(bmp.0)); }
        return None;
    }
    let old_bmp = unsafe { SelectObject(dc.dc, HGDIOBJ(bmp.0)) };
    unsafe {
        SetBkMode(dc.dc, TRANSPARENT);
        SetTextColor(dc.dc, windows::Win32::Foundation::COLORREF(0x00FF_FFFF));
    }
    let eff = crate::annot::model::effective_text_spans(text, base, spans);
    let line_h = em * LINE_HEIGHT;
    let mut char_cursor = 0usize;
    for (li, line) in text.split('\n').enumerate() {
        let line_len = line.chars().count();
        let line_start = char_cursor;
        let line_end = line_start + line_len;
        char_cursor = line_end + 1; // skip '\n'
        if line_len == 0 {
            continue;
        }
        // Collect styled runs intersecting this line and measure total line width.
        let mut runs: Vec<(String, crate::annot::model::TextStyleFlags, i32, i32)> = Vec::new();
        let mut total_w = 0i32;
        let mut max_tm_h = 0i32;
        for sp in &eff {
            let s = sp.start.max(line_start);
            let e = sp.end.min(line_end);
            if s >= e {
                continue;
            }
            let (bs, be) = crate::annot::model::char_range_to_bytes(line, s - line_start, e - line_start);
            let slice = &line[bs..be];
            let font = font_for_styled(em, family, sp.style.bold, sp.style.italic, sp.style.underline, sp.style.strike);
            let old_font = unsafe { SelectObject(dc.dc, HGDIOBJ(font.0)) };
            let mut sz = SIZE::default();
            let rw = if unsafe { GetTextExtentPoint32W(dc.dc, &wide(slice), &mut sz) }.as_bool() { sz.cx } else { 0 };
            let mut tm = TEXTMETRICW::default();
            unsafe {
                let _ = GetTextMetricsW(dc.dc, &mut tm);
                SelectObject(dc.dc, old_font);
                let _ = DeleteObject(HGDIOBJ(font.0));
            }
            max_tm_h = max_tm_h.max(tm.tmHeight);
            total_w += rw;
            runs.push((slice.to_string(), sp.style, rw, tm.tmHeight));
        }
        let mut x = match align {
            1 => ((wf - total_w as f32) * 0.5).round().max(0.0) as i32,
            2 => (wf - total_w as f32).round().max(0.0) as i32,
            _ => 0,
        };
        let y = (li as f32 * line_h + (line_h - max_tm_h as f32) / 2.0).round() as i32;
        for (slice, st, rw, _) in runs {
            let font = font_for_styled(em, family, st.bold, st.italic, st.underline, st.strike);
            let old_font = unsafe { SelectObject(dc.dc, HGDIOBJ(font.0)) };
            let u = wide(&slice);
            unsafe {
                let _ = TextOutW(dc.dc, x, y, &u);
                SelectObject(dc.dc, old_font);
                let _ = DeleteObject(HGDIOBJ(font.0));
            }
            x += rw;
        }
    }
    let n = w as usize * h as usize;
    let px = unsafe { std::slice::from_raw_parts(bits as *const u8, n * 4) };
    let a: Vec<u8> = px.chunks_exact(4).map(|p| p[1]).collect();
    unsafe {
        SelectObject(dc.dc, old_bmp);
        let _ = DeleteObject(HGDIOBJ(bmp.0));
    }
    Some(Mask { w: w as u32, h: h as u32, a })
}

/// Renders a multi-line styled coverage mask with alignment (`0`=left, `1`=center, `2`=right) and optional bold/italic/underline/strike.
pub fn render_font_styled(text: &str, em: f32, family: &str, bold: bool, italic: bool, underline: bool, strike: bool, align: u8, box_w: Option<f32>) -> Option<Mask> {
    if text.trim().is_empty() || !em.is_finite() || em <= 0.0 {
        return None;
    }
    let measured = measure_font_styled(text, em, family, bold, italic)?;
    let wf = box_w.map_or(measured, |bw| bw.max(measured).max(em));
    let hf = text.split('\n').count() as f32 * em * LINE_HEIGHT;
    let (w, h) = ((wf.ceil() as i32 + 4).max(1), (hf.ceil() as i32 + 2).max(1));
    let dc = Dc::new()?;
    let bmi = BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER { biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32, biWidth: w, biHeight: -h, biPlanes: 1, biBitCount: 32, biCompression: BI_RGB.0, ..Default::default() },
        ..Default::default()
    };
    let mut bits: *mut c_void = std::ptr::null_mut();
    let bmp = unsafe { CreateDIBSection(Some(dc.dc), &bmi, DIB_RGB_COLORS, &mut bits, None, 0) }.ok()?;
    if bits.is_null() {
        unsafe {
            let _ = DeleteObject(HGDIOBJ(bmp.0));
        }
        return None;
    }
    let font = font_for_styled(em, family, bold, italic, underline, strike);
    let old_bmp = unsafe { SelectObject(dc.dc, HGDIOBJ(bmp.0)) };
    let old_font = unsafe { SelectObject(dc.dc, HGDIOBJ(font.0)) };
    let mut tm = TEXTMETRICW::default();
    unsafe {
        let _ = GetTextMetricsW(dc.dc, &mut tm);
        SetBkMode(dc.dc, TRANSPARENT);
        SetTextColor(dc.dc, windows::Win32::Foundation::COLORREF(0x00FF_FFFF));
    }
    let line_h = em * LINE_HEIGHT;
    for (i, line) in text.split('\n').enumerate() {
        let u = wide(line);
        if u.is_empty() {
            continue;
        }
        let mut sz = SIZE::default();
        let lw = if unsafe { GetTextExtentPoint32W(dc.dc, &u, &mut sz) }.as_bool() { sz.cx } else { 0 };
        let x = match align {
            1 => ((wf - lw as f32) * 0.5).round().max(0.0) as i32,
            2 => (wf - lw as f32).round().max(0.0) as i32,
            _ => 0,
        };
        let y = (i as f32 * line_h + (line_h - tm.tmHeight as f32) / 2.0).round() as i32;
        unsafe {
            let _ = TextOutW(dc.dc, x, y, &u);
        }
    }
    let n = w as usize * h as usize;
    let px = unsafe { std::slice::from_raw_parts(bits as *const u8, n * 4) };
    let a: Vec<u8> = px.chunks_exact(4).map(|p| p[1]).collect();
    unsafe {
        SelectObject(dc.dc, old_font);
        SelectObject(dc.dc, old_bmp);
        let _ = DeleteObject(HGDIOBJ(font.0));
        let _ = DeleteObject(HGDIOBJ(bmp.0));
    }
    Some(Mask { w: w as u32, h: h as u32, a })
}

pub fn measure_font_styled(text: &str, em: f32, family: &str, bold: bool, italic: bool) -> Option<f32> {
    let dc = Dc::new()?;
    let font = font_for_styled(em, family, bold, italic, false, false);
    if font.is_invalid() {
        return None;
    }
    let old = unsafe { SelectObject(dc.dc, HGDIOBJ(font.0)) };
    let mut widest = 0i32;
    for line in text.split('\n') {
        let u = wide(line);
        if u.is_empty() {
            continue;
        }
        let mut size = SIZE::default();
        if unsafe { GetTextExtentPoint32W(dc.dc, &u, &mut size) }.as_bool() {
            widest = widest.max(size.cx);
        }
    }
    unsafe {
        SelectObject(dc.dc, old);
        let _ = DeleteObject(HGDIOBJ(font.0));
    }
    Some(widest as f32)
}

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().collect()
}

/// The width of the widest line of `text` at `em` pixels using `family`, or `None` when GDI could not be set up.
pub fn measure_font(text: &str, em: f32, family: &str) -> Option<f32> {
    let dc = Dc::new()?;
    let font = font_for(em, family);
    if font.is_invalid() {
        return None;
    }
    let old = unsafe { SelectObject(dc.dc, HGDIOBJ(font.0)) };
    let mut widest = 0i32;
    for line in text.split('\n') {
        let u = wide(line);
        if u.is_empty() {
            continue;
        }
        let mut size = SIZE::default();
        if unsafe { GetTextExtentPoint32W(dc.dc, &u, &mut size) }.as_bool() {
            widest = widest.max(size.cx);
        }
    }
    unsafe {
        SelectObject(dc.dc, old);
        let _ = DeleteObject(HGDIOBJ(font.0));
    }
    Some(widest as f32)
}

/// The width of the widest line of `text` at `em` pixels, or `None` when GDI could not be set up.
pub fn measure(text: &str, em: f32) -> Option<f32> {
    measure_font(text, em, FAMILY)
}

/// The coverage mask of `text` at `em` pixels using `family`: lines split at `\n`, each `em * LINE_HEIGHT` tall.
pub fn render_font(text: &str, em: f32, family: &str) -> Option<Mask> {
    if text.trim().is_empty() {
        return None;
    }
    let (wf, hf) = (measure_font(text, em, family)?, text.split('\n').count() as f32 * em * LINE_HEIGHT);
    // (a little room right and below: italic-ish overhang of a glyph is not cut)
    let (w, h) = ((wf.ceil() as i32 + 4).max(1), (hf.ceil() as i32 + 2).max(1));
    let dc = Dc::new()?;
    let bmi = BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER { biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32, biWidth: w, biHeight: -h, biPlanes: 1, biBitCount: 32, biCompression: BI_RGB.0, ..Default::default() },
        ..Default::default()
    };
    let mut bits: *mut c_void = std::ptr::null_mut();
    let bmp = unsafe { CreateDIBSection(Some(dc.dc), &bmi, DIB_RGB_COLORS, &mut bits, None, 0) }.ok()?;
    if bits.is_null() {
        unsafe {
            let _ = DeleteObject(HGDIOBJ(bmp.0));
        }
        return None;
    }
    let font = font_for(em, family);
    let old_bmp = unsafe { SelectObject(dc.dc, HGDIOBJ(bmp.0)) };
    let old_font = unsafe { SelectObject(dc.dc, HGDIOBJ(font.0)) };
    let mut tm = TEXTMETRICW::default();
    unsafe {
        let _ = GetTextMetricsW(dc.dc, &mut tm);
        SetBkMode(dc.dc, TRANSPARENT);
        SetTextColor(dc.dc, windows::Win32::Foundation::COLORREF(0x00FF_FFFF));
    }
    let line_h = em * LINE_HEIGHT;
    for (i, line) in text.split('\n').enumerate() {
        let u = wide(line);
        if u.is_empty() {
            continue;
        }
        let y = (i as f32 * line_h + (line_h - tm.tmHeight as f32) / 2.0).round() as i32;
        unsafe {
            let _ = TextOutW(dc.dc, 0, y, &u);
        }
    }
    // (the DIB is B G R x, zeroed by the system: white text on black, so any channel is the coverage)
    let n = w as usize * h as usize;
    let px = unsafe { std::slice::from_raw_parts(bits as *const u8, n * 4) };
    let a: Vec<u8> = px.chunks_exact(4).map(|p| p[1]).collect();
    unsafe {
        SelectObject(dc.dc, old_font);
        SelectObject(dc.dc, old_bmp);
        let _ = DeleteObject(HGDIOBJ(font.0));
        let _ = DeleteObject(HGDIOBJ(bmp.0));
    }
    Some(Mask { w: w as u32, h: h as u32, a })
}

/// The coverage mask of `text` at `em` pixels: lines split at `\n`, each `em * LINE_HEIGHT` tall, the glyphs centred in their line the
/// way the overlay's text is. `None` for an empty text or when GDI failed (the caller then leaves the text out).
pub fn render(text: &str, em: f32) -> Option<Mask> {
    render_font(text, em, FAMILY)
}

/// Rotates a coverage mask around its center by `angle_rad` using bilinear interpolation.
/// Returns `(rotated_mask, center_offset)` where `center_offset` is `(rot.w/2, rot.h/2)`.
pub fn rotate_mask(mask: &Mask, angle_rad: f32) -> (Mask, (f32, f32)) {
    if !angle_rad.is_finite() || angle_rad.abs() <= 0.005 || mask.w == 0 || mask.h == 0 {
        return (mask.clone(), (mask.w as f32 * 0.5, mask.h as f32 * 0.5));
    }
    let (sw, sh) = (mask.w as f32, mask.h as f32);
    let (sin_a, cos_a) = angle_rad.sin_cos();
    let dw = ((sw * cos_a.abs()) + (sh * sin_a.abs())).ceil().max(1.0) as u32 + 2;
    let dh = ((sw * sin_a.abs()) + (sh * cos_a.abs())).ceil().max(1.0) as u32 + 2;
    let (scx, scy) = (sw * 0.5, sh * 0.5);
    let (dcx, dcy) = (dw as f32 * 0.5, dh as f32 * 0.5);
    let mut out = vec![0u8; dw as usize * dh as usize];

    for y in 0..dh {
        let dy = y as f32 + 0.5 - dcy;
        for x in 0..dw {
            let dx = x as f32 + 0.5 - dcx;
            // Inverse rotation from destination to source
            let sx = dx * cos_a + dy * sin_a + scx - 0.5;
            let sy = -dx * sin_a + dy * cos_a + scy - 0.5;
            if sx < -0.5 || sy < -0.5 || sx >= sw - 0.5 || sy >= sh - 0.5 {
                continue;
            }
            let x0 = sx.floor() as i32;
            let y0 = sy.floor() as i32;
            let fx = sx - x0 as f32;
            let fy = sy - y0 as f32;
            let sample = |ix: i32, iy: i32| -> f32 {
                if ix < 0 || iy < 0 || ix >= mask.w as i32 || iy >= mask.h as i32 {
                    0.0
                } else {
                    f32::from(mask.a[(iy as u32 * mask.w + ix as u32) as usize])
                }
            };
            let v00 = sample(x0, y0);
            let v10 = sample(x0 + 1, y0);
            let v01 = sample(x0, y0 + 1);
            let v11 = sample(x0 + 1, y0 + 1);
            let top = v00 + (v10 - v00) * fx;
            let bot = v01 + (v11 - v01) * fx;
            let val = (top + (bot - top) * fy).round().clamp(0.0, 255.0) as u8;
            out[(y * dw + x) as usize] = val;
        }
    }
    (Mask { w: dw, h: dh, a: out }, (dcx, dcy))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_text_has_a_width_that_grows_with_its_length_and_its_size() {
        let a = measure("Hi", 20.0).unwrap();
        let b = measure("Hi there", 20.0).unwrap();
        let c = measure("Hi", 40.0).unwrap();
        assert!(b > a && c > a, "{a} {b} {c}");
        assert_eq!(measure("", 20.0), Some(0.0));
        assert_eq!(measure("one\ntwo is longer", 20.0), measure("two is longer", 20.0), "the widest line");
    }

    #[test]
    fn the_mask_has_ink_inside_its_box_and_none_for_empty_text() {
        let m = render("Hello", 24.0).unwrap();
        assert!(m.w > 20 && m.h >= 30, "{}x{}", m.w, m.h);
        assert_eq!(m.a.len(), (m.w * m.h) as usize);
        let ink = m.a.iter().filter(|&&v| v > 128).count();
        assert!(ink > 30, "glyphs covered {ink} pixels fully");
        assert!(m.a.iter().any(|&v| v > 0 && v < 255), "the edges are anti-aliased");
        assert!(render("   ", 24.0).is_none());
        assert!(render("", 24.0).is_none());
    }

    #[test]
    fn two_lines_make_a_taller_mask() {
        let one = render("ab", 20.0).unwrap();
        let two = render("ab\ncd", 20.0).unwrap();
        assert!(two.h as f32 >= one.h as f32 + 20.0 * LINE_HEIGHT - 1.0);
    }

    #[test]
    fn rotate_mask_preserves_coverage_and_expands_bounds() {
        let m = render("Test", 22.0).unwrap();
        let (rot, (cx, cy)) = rotate_mask(&m, std::f32::consts::FRAC_PI_4);
        assert!(rot.w > 0 && rot.h > 0 && cx > 0.0 && cy > 0.0);
        let ink = rot.a.iter().filter(|&&v| v > 64).count();
        assert!(ink > 20, "rotated mask should retain ink coverage: {ink}");
    }
}
