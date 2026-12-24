//! From an HDR monitor's picture to the 8-bit sRGB one a snip is, pure.
//!
//! Windows composes an HDR desktop in scRGB: linear light with the sRGB primaries, half floats, 1.0 = 80 nits. "SDR content brightness"
//! puts the white of ordinary windows above that (2.5 at 200 nits), and the 8-bit picture GDI gives of such a desktop cuts everything
//! over 1.0 off, which is why it is blown out. Here the light is divided by that white first, so an ordinary window gets back exactly the
//! sRGB values its program drew.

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

    #[test]
    fn the_picture_is_bgra_and_opaque() {
        let l = Linear { width: 1, height: 1, white: 1.0, rgba: vec![0x3C00, 0, 0xC000, 0] };
        assert_eq!(l.to_bgra(&Table::new(1.0)), [0, 0, 255, 255]);
    }
}
