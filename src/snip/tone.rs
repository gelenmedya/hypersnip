//! From an HDR monitor's picture to the 8-bit sRGB one a snip is, pure.
//!
//! Windows composes an HDR desktop in scRGB: linear light with the sRGB primaries, half floats, 1.0 = 80 nits. "SDR content brightness"
//! puts the white of ordinary windows above that (2.5 at 200 nits). GDI's 8-bit picture does not take that into account for everything
//! on the screen: a plain GDI window comes out right, but an HDR game beside it is cut off at 1.0 and blown out. Here all the light is
//! divided by that white first, so an ordinary window gets back exactly the sRGB values its program drew.
//!
//! HIGHLIGHTS. An HDR video or game is brighter than that white in places, and cut off there it loses what is in them. A region with
//! such pixels in it is drawn a second time when it is cut (`roll_off`): its bright end is pressed together so that its brightest pixel
//! is white. That makes the white of an ordinary window in the same region a light grey, so a region without real highlights is left
//! alone, and so is everything below the bend of the curve.

use super::frame::Frame;
use crate::rect::Rect;

/// Where the bend starts, in linear light with 1.0 = white (0.6 is sRGB 203).
const KNEE: f32 = 0.6;
/// A pixel is a highlight from here (white itself, rounded in a half float, is not).
const HIGHLIGHT: f32 = 1.02;
/// One pixel in this many must be a highlight: a few sparks do not grey the whole region.
const ONE_IN: usize = 1000;

/// A rectangle of the desktop in scRGB.
#[derive(Clone, Debug, PartialEq)]
pub struct Linear {
    pub width: u32,
    pub height: u32,
    /// What the white of ordinary (SDR) windows is in these pixels.
    pub white: f32,
    /// `width * height * 4` half floats, R G B A, top row first.
    pub rgba: Vec<u16>,
}

/// The number a half float's bits stand for.
fn from_half(bits: u16) -> f32 {
    let v = match bits & 0x7FFF {
        0x7C00 => f32::INFINITY,
        0x7C01.. => f32::NAN,
        // (the same bits as an f32, whose exponent counts from 127 and not from 15)
        b => f32::from_bits(u32::from(b) << 13) * 2f32.powi(112),
    };
    if bits & 0x8000 != 0 { -v } else { v }
}

/// The curve of the roll-off: `v` up to the knee, from there bent (without a corner) to reach 1.0 at `peak`.
fn bend(v: f32, peak: f32) -> f32 {
    if v <= KNEE {
        return v;
    }
    let (t, top) = ((v - KNEE) / (1.0 - KNEE), (peak - KNEE) / (1.0 - KNEE));
    KNEE + (1.0 - KNEE) * t * (1.0 + t / (top * top)) / (1.0 + t)
}

/// Linear light (1.0 = white) as an sRGB byte. Out of range is cut off; not a number is black.
fn to_srgb(v: f32) -> u8 {
    let v = v.clamp(0.0, 1.0);
    let s = if v <= 0.003_130_8 { v * 12.92 } else { 1.055 * v.powf(1.0 / 2.4) - 0.055 };
    (s * 255.0).round() as u8
}

/// The sRGB byte of every half float for one white level: a screen has millions of pixels, a half float only 65536 values.
pub struct Table(Vec<u8>);

impl Table {
    pub fn new(white: f32) -> Table {
        Table((0..=u16::MAX).map(|b| to_srgb(from_half(b) / white)).collect())
    }
}

impl Linear {
    /// The picture as B G R A, opaque; what is brighter than white is white.
    pub fn to_bgra(&self, table: &Table) -> Vec<u8> {
        let at = |v: u16| table.0[usize::from(v)];
        self.rgba.as_chunks::<4>().0.iter().flat_map(|&[r, g, b, _]| [at(b), at(g), at(r), 255]).collect()
    }

    /// Whether any pixel is brighter than white.
    pub fn has_highlights(&self) -> bool {
        self.rgba.as_chunks::<4>().0.iter().any(|p| max(self.light(p)) > HIGHLIGHT)
    }

    /// A pixel as R G B with 1.0 = white, without what sRGB has no colour for (at most the 10000 nits HDR ends at).
    fn light(&self, p: &[u16; 4]) -> [f32; 3] {
        [p[0], p[1], p[2]].map(|v| from_half(v).clamp(0.0, 125.0) / self.white)
    }

    /// Draws `cut` (px of this picture) into `out` at `at` again with its highlights rolled off, when it has real ones. `out` holds the
    /// cut already: only the pixels above the knee change, their colour kept.
    pub fn roll_off(&self, cut: Rect, out: &mut Frame, at: (i32, i32)) {
        let row = |y: i32| {
            let start = y as usize * self.width as usize;
            &self.rgba.as_chunks::<4>().0[start + cut.left as usize..start + cut.right as usize]
        };
        let (mut peak, mut highlights) = (0f32, 0usize);
        for p in (cut.top..cut.bottom).flat_map(row) {
            let m = max(self.light(p));
            peak = peak.max(m);
            highlights += usize::from(m > HIGHLIGHT);
        }
        if highlights * ONE_IN < cut.width() as usize * cut.height() as usize || highlights == 0 {
            return;
        }
        for y in cut.top..cut.bottom {
            let start = (at.1 + y - cut.top) as usize * out.width as usize + at.0 as usize;
            for (p, d) in row(y).iter().zip(&mut out.bgra.as_chunks_mut::<4>().0[start..]) {
                let rgb = self.light(p);
                let m = max(rgb);
                if m > KNEE {
                    let k = bend(m, peak) / m;
                    let [r, g, b] = rgb.map(|v| to_srgb(v * k));
                    *d = [b, g, r, 255];
                }
            }
        }
    }
}

fn max([r, g, b]: [f32; 3]) -> f32 {
    r.max(g).max(b)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The nearest half float (positive, normal range).
    fn to_half(v: f32) -> u16 {
        (0..0x7C00u16).min_by(|a, b| (from_half(*a) - v).abs().total_cmp(&(from_half(*b) - v).abs())).unwrap()
    }

    fn to_linear(b: u8) -> f32 {
        let s = f32::from(b) / 255.0;
        if s <= 0.04045 { s / 12.92 } else { ((s + 0.055) / 1.055).powf(2.4) }
    }

    #[test]
    fn half_floats_are_read() {
        assert_eq!([0x0000, 0x3C00, 0x4100, 0xC000, 0x0001, 0x7BFF].map(from_half), [0.0, 1.0, 2.5, -2.0, 2f32.powi(-24), 65504.0]);
        assert_eq!(from_half(0x7C00), f32::INFINITY);
        assert!(from_half(0x7E00).is_nan());
    }

    #[test]
    fn every_srgb_value_comes_back_at_any_brightness() {
        for white in [1.0, 2.25, 6.0] {
            let table = Table::new(white);
            for v in 0..=255u8 {
                assert_eq!(table.0[usize::from(to_half(to_linear(v) * white))], v, "white at {white}");
            }
        }
    }

    #[test]
    fn what_srgb_cannot_show_is_cut_off() {
        let table = Table::new(2.5);
        // (2.5 is white, 65504 far over it, -2 a colour outside sRGB, and not a number is nothing)
        assert_eq!([0x4100, 0x7BFF, 0x7C00, 0xC000, 0x7E00].map(|b: u16| table.0[usize::from(b)]), [255, 255, 255, 0, 0]);
    }

    /// A 100 x 20 picture of one grey whose first `n` pixels are red light of `bright` times white.
    fn lit(grey: f32, n: usize, bright: f32) -> (Linear, Frame) {
        let (g, b) = (to_half(grey * 2.0), to_half(bright * 2.0));
        let rgba = (0..2000).flat_map(|i| if i < n { [b, g, g, 0] } else { [g, g, g, 0] }).collect();
        let l = Linear { width: 100, height: 20, white: 2.0, rgba };
        let f = Frame { width: 100, height: 20, bgra: l.to_bgra(&Table::new(2.0)) };
        (l, f)
    }

    #[test]
    fn the_curve_leaves_the_dark_alone_never_falls_and_ends_at_white() {
        for peak in [1.1, 4.0, 50.0] {
            assert_eq!(bend(0.5, peak), 0.5);
            assert!((bend(peak, peak) - 1.0).abs() < 1e-5);
            let v: Vec<f32> = (0..=1000).map(|i| bend(peak * i as f32 / 1000.0, peak)).collect();
            assert!(v.is_sorted(), "peak {peak}");
        }
    }

    #[test]
    fn highlights_are_rolled_off_and_the_rest_stays() {
        let (l, before) = lit(0.3, 200, 4.0);
        assert!(l.has_highlights());
        let mut f = before.clone();
        l.roll_off(Rect::new(0, 0, 100, 20), &mut f, (0, 0));
        // (the peak is at the top of its channel, with the others pressed down by the same factor: it stays red)
        let [b, g, r, _] = f.pixel(0, 0);
        assert!(r == 255 && g == b && g < before.pixel(0, 0)[1]);
        assert_eq!(f.pixel(50, 10), before.pixel(50, 10));
    }

    #[test]
    fn a_region_without_real_highlights_is_left_alone() {
        // plain white, a single spark, and a cut beside the highlights
        for (l, before, cut) in [(lit(1.0, 0, 0.0), Rect::new(0, 0, 100, 20)), (lit(0.9, 1, 4.0), Rect::new(0, 0, 100, 20)), (lit(0.9, 200, 4.0), Rect::new(0, 2, 100, 20))]
            .map(|((l, f), cut)| (l, f, cut))
        {
            let mut f = before.clone();
            l.roll_off(cut, &mut f, (cut.left, cut.top));
            assert_eq!(f, before);
        }
        assert!(!lit(1.0, 0, 0.0).0.has_highlights(), "white itself is no highlight");
    }

    #[test]
    fn the_picture_is_bgra_and_opaque() {
        let l = Linear { width: 1, height: 1, white: 1.0, rgba: vec![0x3C00, 0, 0xC000, 0] };
        assert_eq!(l.to_bgra(&Table::new(1.0)), [0, 0, 255, 255]);
    }
}
