//! Text for the file, drawn by Windows' own GDI into a coverage mask (grey anti-aliasing, no ClearType: the mask is laid over any
//! colour, so it must not carry sub-pixel colour fringes). The picture is written by `raster.rs`, which is pure Rust; the only thing it
//! asks the system for is this mask. Why GDI and not a font crate: the machine already has the font the overlay writes in (the overlay
//! asks GPUI for the same family), a font crate would need a font file shipped with the program and a shaping engine for the scripts
//! the interface speaks, and the program is Windows-only anyway.
//!
//! GDI is asked to behave like the screen's engine, which four things are needed for (measured: see the change `rich-text-tool`,
//! design decision 3): widths are measured at 64 times the size and divided (at the size itself every letter is rounded to whole
//! pixels, and a long word drifts by tens of pixels); letters are drawn at 4 times the size, each at its own place, and averaged
//! down (no grid-fitting); semi-bold is the face "Segoe UI Semibold" ("Segoe UI" at 600 is another, narrower one); and the screen
//! switches kerning and ligatures off.
//!
//! Handles live as long as one [`Gdi`].

use std::collections::HashMap;
use std::ffi::c_void;

use windows::Win32::Foundation::COLORREF;
use windows::Win32::Graphics::Gdi::{
    ANTIALIASED_QUALITY, BI_RGB, BITMAPINFO, BITMAPINFOHEADER, CLIP_DEFAULT_PRECIS, CreateCompatibleDC, CreateDIBSection, CreateFontW, DEFAULT_CHARSET, DIB_RGB_COLORS, DeleteDC, DeleteObject,
    ETO_OPTIONS, ExtTextOutW, GdiFlush, GetTextExtentExPointW, GetTextMetricsW, HDC, HFONT, HGDIOBJ, OUT_TT_PRECIS, SelectObject, SetBkMode, SetTextAlign, SetTextColor, TA_BASELINE, TEXTMETRICW,
    TRANSPARENT,
};
use windows::core::PCWSTR;

use super::markup;
use super::text_layout::{Face, Layout, Measure, Run, Setting, TextFont, layout};

/// The family both the overlay and the file write annotations in.
pub const FAMILY: &str = "Segoe UI";
/// Measured this many times larger (less for a text so large that the font would pass 8192 px).
const MEASURE: i32 = 64;
/// Drawn this many times larger.
const SUPER: i32 = 4;
/// The brightness markdown signs are drawn with: dimmed, as on the screen.
const DIMMED: u32 = 115;

/// Coverage of a text: `a[y * w + x]` is how much of the pixel the glyphs cover, 0 to 255.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Mask {
    pub w: u32,
    pub h: u32,
    pub a: Vec<u8>,
    /// The mask begins this many pixels left of the text's box (an italic letter may lean out of it).
    pub left: i32,
    /// And this many pixels above its top: some fonts reach well past their line.
    pub up: i32,
}

/// A device context with the fonts asked for so far.
pub struct Gdi {
    dc: HDC,
    /// By face, height in pixels and strikethrough.
    fonts: HashMap<(Face, i32, bool), HFONT>,
}

impl Drop for Gdi {
    fn drop(&mut self) {
        unsafe {
            // (the context goes first: a font still selected into it could not be deleted)
            let _ = DeleteDC(self.dc);
            for f in self.fonts.values() {
                let _ = DeleteObject(HGDIOBJ(f.0));
            }
        }
    }
}

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().collect()
}

impl Gdi {
    pub fn new() -> Option<Gdi> {
        let dc = unsafe { CreateCompatibleDC(None) };
        (!dc.is_invalid()).then(|| Gdi { dc, fonts: HashMap::new() })
    }

    /// The font is selected into the context.
    fn select(&mut self, face: Face, height: i32, strike: bool) {
        let font = *self.fonts.entry((face, height, strike)).or_insert_with(|| {
            // (semi-bold is only asked for in the screen's own font)
            let name = if !face.mono && face.weight == 600 { "Segoe UI Semibold" } else { face.family() };
            let name: Vec<u16> = name.encode_utf16().chain(Some(0)).collect();
            let weight = face.weight;
            // (pitch and family 0: any; the face name decides)
            unsafe { CreateFontW(-height, 0, 0, 0, i32::from(weight), u32::from(face.italic), 0, u32::from(strike), DEFAULT_CHARSET, OUT_TT_PRECIS, CLIP_DEFAULT_PRECIS, ANTIALIASED_QUALITY, 0, PCWSTR(name.as_ptr())) }
        });
        unsafe {
            SelectObject(self.dc, HGDIOBJ(font.0));
        }
    }

    fn measure_scale(px: f32) -> i32 {
        (8192 / (px.round().max(1.0) as i32)).clamp(1, MEASURE)
    }
}

impl Measure for Gdi {
    fn ends(&mut self, text: &str, face: Face, px: f32) -> Vec<f32> {
        let u = wide(text);
        if u.is_empty() {
            return Vec::new();
        }
        let k = Self::measure_scale(px);
        self.select(face, px.round().max(1.0) as i32 * k, false);
        let mut sums = vec![0i32; u.len()];
        let mut size = windows::Win32::Foundation::SIZE::default();
        let ok = unsafe { GetTextExtentExPointW(self.dc, PCWSTR(u.as_ptr()), u.len() as i32, 0, None, Some(sums.as_mut_ptr()), &mut size) }.as_bool();
        let mut unit = 0;
        text.chars()
            .enumerate()
            .map(|(i, c)| {
                unit += c.len_utf16();
                // (with no answer from GDI the letters still get room, half the size each)
                if ok { sums[unit - 1] as f32 / k as f32 } else { (i + 1) as f32 * px * 0.55 }
            })
            .collect()
    }

    fn ascent_descent(&mut self, face: Face, px: f32) -> (f32, f32) {
        let k = Self::measure_scale(px);
        self.select(face, px.round().max(1.0) as i32 * k, false);
        let mut tm = TEXTMETRICW::default();
        if unsafe { GetTextMetricsW(self.dc, &mut tm) }.as_bool() { (tm.tmAscent as f32 / k as f32, tm.tmDescent as f32 / k as f32) } else { (px * 1.08, px * 0.25) }
    }
}

/// A text as typed, in one style and never wrapped: a marker's digits, and what the tests need.
pub fn plain(text: &str, em: f32) -> Layout {
    let Some(mut gdi) = Gdi::new() else { return Layout::default() };
    layout(text, &markup::plain(text), Setting { em: em.round().max(1.0), width: None, markdown: false, font: TextFont::Normal }, &mut gdi)
}

/// A bitmap of one row at [`SUPER`] times the size, white on black, so any channel is the coverage.
struct Band {
    bmp: windows::Win32::Graphics::Gdi::HBITMAP,
    bits: *mut u8,
}

impl Band {
    fn new(dc: HDC, w: i32, h: i32) -> Option<Band> {
        let bmi = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER { biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32, biWidth: w, biHeight: -h, biPlanes: 1, biBitCount: 32, biCompression: BI_RGB.0, ..Default::default() },
            ..Default::default()
        };
        let mut bits: *mut c_void = std::ptr::null_mut();
        let bmp = unsafe { CreateDIBSection(Some(dc), &bmi, DIB_RGB_COLORS, &mut bits, None, 0) }.ok()?;
        if bits.is_null() {
            unsafe {
                let _ = DeleteObject(HGDIOBJ(bmp.0));
            }
            return None;
        }
        Some(Band { bmp, bits: bits.cast() })
    }
}

/// Where each UTF-16 unit of the run moves the pen, at [`SUPER`] times the size. Rounding the places, not the widths, keeps the
/// error from adding up.
fn advances(run: &Run) -> Vec<i32> {
    let mut out = Vec::new();
    let mut last = 0;
    for (c, end) in run.text.chars().zip(&run.ends) {
        let at = (end * SUPER as f32).round() as i32;
        out.push(at - last);
        out.extend(std::iter::repeat_n(0, c.len_utf16() - 1));
        last = at;
    }
    out
}

/// The coverage mask of a laid out text, its top `up` pixels above the box's. `None` when there is nothing to see or GDI failed (the caller
/// then leaves the text out).
pub fn render(text: &Layout) -> Option<Mask> {
    if text.rows.iter().all(|r| r.runs.iter().all(|r| r.text.trim().is_empty() && !r.style.strike)) {
        return None;
    }
    let mut gdi = Gdi::new()?;
    let largest = text.rows.iter().flat_map(|r| &r.runs).map(|r| r.size).fold(0.0, f32::max);
    let pad = (largest * 0.25).ceil() as i32 + 2;
    let widest = text.rows.iter().flat_map(|r| &r.runs).map(|r| r.x + r.width()).fold(text.width, f32::max);
    // (Segoe Print hangs a quarter of its size and more below its line)
    let up = (largest * 0.5).ceil() as i32;
    let (w, h) = (widest.ceil() as i32 + 2 * pad, text.height.ceil() as i32 + 2 * up + 2);
    // (a text far beyond any screen is cut rather than taking all the memory)
    let (w, h) = (w.clamp(1, 16_384), h.clamp(1, 16_384));
    let mut a = vec![0u8; w as usize * h as usize];
    for row in &text.rows {
        // (a little more than the row, for what hangs below or leans above)
        let margin = (row.height * 0.4).ceil() as i32;
        let top = row.top.floor() as i32 - margin;
        let band_h = row.height.ceil() as i32 + 2 * margin + 1;
        let (bw, bh) = (w * SUPER, band_h * SUPER);
        let band = Band::new(gdi.dc, bw, bh)?;
        let old = unsafe { SelectObject(gdi.dc, HGDIOBJ(band.bmp.0)) };
        unsafe {
            SetBkMode(gdi.dc, TRANSPARENT);
            SetTextAlign(gdi.dc, TA_BASELINE);
        }
        for run in &row.runs {
            let u = wide(&run.text);
            if u.is_empty() {
                continue;
            }
            let dx = advances(run);
            gdi.select(run.face, run.size as i32 * SUPER, run.style.strike);
            let grey = if run.style.marker { DIMMED } else { 255 };
            let x = ((run.x + pad as f32) * SUPER as f32).round() as i32;
            let y = ((row.baseline - top as f32) * SUPER as f32).round() as i32;
            unsafe {
                SetTextColor(gdi.dc, COLORREF(grey * 0x0001_0101));
                let _ = ExtTextOutW(gdi.dc, x, y, ETO_OPTIONS(0), None, PCWSTR(u.as_ptr()), u.len() as u32, Some(dx.as_ptr()));
            }
        }
        unsafe {
            let _ = GdiFlush();
        }
        // (the DIB is B G R x, zeroed by the system)
        let px = unsafe { std::slice::from_raw_parts(band.bits, bw as usize * bh as usize * 4) };
        for y in 0..band_h {
            let to = top + up + y;
            if to < 0 || to >= h {
                continue;
            }
            for x in 0..w {
                let mut sum = 0u32;
                for sy in 0..SUPER {
                    let line = ((y * SUPER + sy) * bw + x * SUPER) as usize * 4;
                    sum += (0..SUPER as usize).map(|sx| u32::from(px[line + sx * 4 + 1])).sum::<u32>();
                }
                let cover = (sum / (SUPER * SUPER) as u32) as u8;
                let at = &mut a[(to * w + x) as usize];
                *at = (*at).max(cover);
            }
        }
        unsafe {
            SelectObject(gdi.dc, old);
            let _ = DeleteObject(HGDIOBJ(band.bmp.0));
        }
    }
    Some(Mask { w: w as u32, h: h as u32, a, left: pad, up })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::annot::markup::{LineKind, SourceLine, Span, Style};
    use crate::annot::model::LINE_HEIGHT;

    fn ink(m: &Mask) -> usize {
        m.a.iter().filter(|&&v| v > 128).count()
    }

    #[test]
    fn a_text_has_a_width_that_grows_with_its_length_and_its_size() {
        let width = |t: &str, em| plain(t, em).width;
        let a = width("Hi", 20.0);
        assert!(width("Hi there", 20.0) > a && width("Hi", 40.0) > a, "{a}");
        assert_eq!(width("", 20.0), 0.0);
        assert_eq!(width("one\ntwo is longer", 20.0), width("two is longer", 20.0), "the widest line");
    }

    #[test]
    fn long_words_are_not_rounded_letter_by_letter() {
        // at 64 times the size the width of forty letters is forty times one letter's, to a fraction of a pixel
        let (one, forty) = (plain("m", 16.0).width, plain(&"m".repeat(40), 16.0).width);
        assert!((forty - 40.0 * one).abs() < 1.0, "{forty} {one}");
        let mut gdi = Gdi::new().unwrap();
        let face = Face { weight: 400, italic: false, mono: false, font: TextFont::Normal };
        assert_eq!(gdi.ends("a\u{1F600}b", face, 20.0).len(), 3, "one end per char, also beyond UTF-16's first plane");
    }

    #[test]
    fn the_mask_has_ink_inside_its_box_and_none_for_empty_text() {
        let m = render(&plain("Hello", 24.0)).unwrap();
        assert!(m.w > 20 && m.h >= 30, "{}x{}", m.w, m.h);
        assert_eq!(m.a.len(), (m.w * m.h) as usize);
        assert!(ink(&m) > 30, "glyphs covered {} pixels fully", ink(&m));
        assert!(m.a.iter().any(|&v| v > 0 && v < 255), "the edges are anti-aliased");
        assert!(render(&plain("   ", 24.0)).is_none());
        assert!(render(&plain("", 24.0)).is_none());
    }

    /// Left, top, right and bottom of the ink, from the text box's top-left.
    fn bounds(w: i32, a: &[u8], left: i32, up: i32) -> [i32; 4] {
        let mut b = [i32::MAX, i32::MAX, i32::MIN, i32::MIN];
        for (i, _) in a.iter().enumerate().filter(|(_, v)| **v > 96) {
            let (x, y) = (i as i32 % w - left, i as i32 / w - up);
            b = [b[0].min(x), b[1].min(y), b[2].max(x), b[3].max(y)];
        }
        b
    }

    /// A short plain text stands where and as large as it did when the file drew it line by line with `TextOutW` at its own size
    /// (in the screen's face, semi-bold).
    #[test]
    fn a_short_plain_text_stands_where_it_did() {
        for em in [16.0f32, 22.0, 32.0] {
            let mut gdi = Gdi::new().unwrap();
            let face = Face { weight: 600, italic: false, mono: false, font: TextFont::Normal };
            let (w, h) = (300, 60);
            gdi.select(face, em as i32, false);
            let band = Band::new(gdi.dc, w, h).unwrap();
            let old = unsafe { SelectObject(gdi.dc, HGDIOBJ(band.bmp.0)) };
            let mut tm = TEXTMETRICW::default();
            let u = wide("OK label");
            unsafe {
                let _ = GetTextMetricsW(gdi.dc, &mut tm);
                SetBkMode(gdi.dc, TRANSPARENT);
                SetTextColor(gdi.dc, COLORREF(0x00FF_FFFF));
                let y = ((em * LINE_HEIGHT - tm.tmHeight as f32) / 2.0).round() as i32;
                let _ = ExtTextOutW(gdi.dc, 0, y, ETO_OPTIONS(0), None, PCWSTR(u.as_ptr()), u.len() as u32, None);
                let _ = GdiFlush();
            }
            let px = unsafe { std::slice::from_raw_parts(band.bits, (w * h * 4) as usize) };
            let before = bounds(w, &px.chunks_exact(4).map(|p| p[1]).collect::<Vec<_>>(), 0, 0);
            unsafe {
                SelectObject(gdi.dc, old);
                let _ = DeleteObject(HGDIOBJ(band.bmp.0));
            }
            let now = render(&plain("OK label", em)).unwrap();
            let now = bounds(now.w as i32, &now.a, now.left, now.up);
            for (a, b) in before.iter().zip(now) {
                assert!((a - b).abs() <= 2, "at {em}: {before:?} and {now:?}");
            }
        }
    }

    #[test]
    fn two_lines_make_a_taller_mask() {
        let one = render(&plain("ab", 20.0)).unwrap();
        let two = render(&plain("ab\ncd", 20.0)).unwrap();
        assert!(two.h as f32 >= one.h as f32 + 20.0 * LINE_HEIGHT - 1.0);
    }

    #[test]
    fn each_style_draws_differently() {
        let draw = |style: Style| {
            let lines = [SourceLine { range: 0..6, kind: LineKind::Plain, spans: vec![Span { range: 0..6, style }] }];
            let mut gdi = Gdi::new().unwrap();
            render(&layout("mile i", &lines, Setting { em: 32.0, width: None, markdown: true, font: TextFont::Normal }, &mut gdi)).unwrap()
        };
        let regular = draw(Style::default());
        for (name, style) in [
            ("bold", Style { bold: true, ..Style::default() }),
            ("italic", Style { italic: true, ..Style::default() }),
            ("strike", Style { strike: true, ..Style::default() }),
            ("code", Style { code: true, ..Style::default() }),
            ("marker", Style { marker: true, ..Style::default() }),
        ] {
            let m = draw(style);
            assert_ne!(m, regular, "{name}");
            assert!(m.a.iter().any(|&v| v > 60), "{name} has ink");
        }
        assert!(ink(&draw(Style { bold: true, ..Style::default() })) > ink(&regular));
        assert!(ink(&draw(Style { strike: true, ..Style::default() })) > ink(&regular));
    }

    #[test]
    fn a_hand_drawn_descender_is_not_cut_off() {
        let mut gdi = Gdi::new().unwrap();
        let set = Setting { em: 44.0, width: None, markdown: false, font: TextFont::Hand };
        let text = layout("gjpqy", &markup::plain("gjpqy"), set, &mut gdi);
        let m = render(&text).unwrap();
        let inked = |y: u32| (0..m.w).any(|x| m.a[(y * m.w + x) as usize] > 32);
        let lowest = (0..m.h).rev().find(|&y| inked(y)).unwrap();
        assert!(lowest as f32 - m.up as f32 > text.height - 1.0 && lowest + 1 < m.h, "{lowest} of {} up {} height {}", m.h, m.up, text.height);
    }
}
