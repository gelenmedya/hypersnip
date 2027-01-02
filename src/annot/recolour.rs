//! Recolouring a background in a snip's pixels: which pixels match the one clicked, and how the soft edges of whatever stands on
//! that background follow it to the new colour. Pure.

use crate::annot::model::Color;
use crate::rect::Rect;

/// How far a channel may lie from the clicked pixel and still be the same colour. Small, because UI greys lie close together and
/// screenshots are lossless.
pub const TOLERANCE: u8 = 4;

/// How far from a filled pixel a soft edge is looked for, even through a thin stem or wall (so that the insides of letters a click
/// leaves get no coloured rim).
const EDGE_REACH: u8 = 2;
/// The same in ClearType text: in tightly set text ("ill") every pixel between the stems is tinted, so the nearest one in the plain
/// background colour can be this far away.
const TEXT_EDGE_REACH: u8 = 6;
/// How far from an edge pixel the colour it is blended with is looked for.
const INK_REACH: i32 = 3;
/// How far across and down it is looked for in ClearType text where only parts of it are nearer: a few letters, and the height of one.
const TEXT_INK_REACH: (i32, i32) = (12, 8);
/// A channel in which the ink lies no further than this from the background says too little about how much ink covers a pixel.
const NARROW_SPAN: f32 = 32.0;
/// The same in ClearType text. Smaller, because blue text on light grey is only some 30 apart in blue, and ClearType still covers
/// that channel on its own.
const TEXT_NARROW_SPAN: f32 = 16.0;
/// How far across and down a pixel's surroundings are looked at to tell whether it is ClearType text.
const TEXT_BLOCK: (i32, i32) = (4, 1);
/// It is where the coverage changes across the border of two pixels at most by this share of what it changes from one pixel to the
/// next. In ClearType text it is about a third, in everything else (photos, icons, text smoothed in grey) about all of it.
const TEXT_BORDER_SHARE: f32 = 0.7;
/// Less change than this, in whole coverages, is no text.
const TEXT_LEAST_CHANGE: f32 = 0.5;

/// The pixels a fill changes.
pub struct Recoloured {
    /// Of the buffer: the smallest rectangle holding every changed pixel.
    pub area: Rect,
    /// `area`-sized B G R A: alpha 255 changed, 0 not (those keep the source's colour, so a smoothed zoom has no dark fringe).
    pub bgra: Vec<u8>,
}

/// The pixels that change when the background at `seed` of a `w` x `h` B G R A buffer becomes `to`: the area connected to the
/// seed, or with `within` every pixel of that colour inside it. `None` if nothing would change.
pub fn recolour(bgra: &[u8], w: u32, h: u32, seed: (i32, i32), within: Option<Rect>, to: Color) -> Option<Recoloured> {
    if bgra.len() != (w as usize).checked_mul(h as usize)?.checked_mul(4)? {
        return None;
    }
    let (width, height) = (i32::try_from(w).ok()?, i32::try_from(h).ok()?);
    let picture = Rect::new(0, 0, width, height);
    if !picture.contains(seed.0, seed.1) {
        return None;
    }
    let bounds = within.map_or(picture, |r| r.intersect(&picture));
    if bounds.is_empty() {
        return None;
    }

    let index = |x: i32, y: i32| y as usize * w as usize + x as usize;
    let pixel = |x: i32, y: i32| {
        let i = index(x, y) * 4;
        [bgra[i], bgra[i + 1], bgra[i + 2]]
    };
    let alike = |a: [u8; 3], b: [u8; 3]| (0..3).all(|c| a[c].abs_diff(b[c]) <= TOLERANCE);
    // (compared with the seed only, never with the neighbour, so that a gradient does not run away)
    let from = pixel(seed.0, seed.1);
    let to = [to.2, to.1, to.0];

    let mut matched = vec![false; w as usize * h as usize];
    if within.is_some() {
        for y in bounds.top..bounds.bottom {
            for x in bounds.left..bounds.right {
                matched[index(x, y)] = alike(pixel(x, y), from);
            }
        }
    } else {
        let mut todo = vec![seed];
        matched[index(seed.0, seed.1)] = true;
        while let Some((x, y)) = todo.pop() {
            for (x, y) in [(x - 1, y), (x + 1, y), (x, y - 1), (x, y + 1)] {
                if picture.contains(x, y) && !matched[index(x, y)] && alike(pixel(x, y), from) {
                    matched[index(x, y)] = true;
                    todo.push((x, y));
                }
            }
        }
    }

    // the pixels within `across` and `down` of (x, y), those inside the picture
    let block = |x: i32, y: i32, across: i32, down: i32| {
        let r = Rect::new(x - across, y - down, x + across + 1, y + down + 1).intersect(&picture);
        (r.top..r.bottom).flat_map(move |y| (r.left..r.right).map(move |x| (x, y)))
    };
    let around = |x: i32, y: i32, reach: i32| block(x, y, reach, reach);
    // inside a flat area, or on its rim
    let flat = |x: i32, y: i32| around(x, y, 1).filter(|&n| n != (x, y) && alike(pixel(n.0, n.1), pixel(x, y))).count() >= 4;

    // How many steps (diagonal ones too) each pixel is from the nearest one that `is` true for, 255 beyond the edge reach. The first
    // steps go anywhere, the others only on from a soft pixel: text on a panel does not stand on the page beside the panel.
    let steps_from = |is: &[bool]| {
        let mut steps: Vec<u8> = is.iter().map(|&is| if is { 0 } else { u8::MAX }).collect();
        // (the four sides are enough: of two pixels that touch by a corner only, one has the other kind at its side)
        let beside = |x: i32, y: i32| {
            let sides = [(x - 1, y), (x + 1, y), (x, y - 1), (x, y + 1)];
            sides.into_iter().any(|(x, y)| picture.contains(x, y) && !is[index(x, y)])
        };
        let all = (0..height).flat_map(|y| (0..width).map(move |x| (x, y)));
        let mut last: Vec<_> = all.filter(|&(x, y)| is[index(x, y)] && beside(x, y)).collect();
        for step in 1..=TEXT_EDGE_REACH {
            let mut next = Vec::new();
            for (x, y) in last {
                if step > EDGE_REACH && flat(x, y) {
                    continue;
                }
                for (x, y) in around(x, y, 1) {
                    if steps[index(x, y)] == u8::MAX {
                        steps[index(x, y)] = step;
                        next.push((x, y));
                    }
                }
            }
            last = next;
        }
        steps
    };
    let to_filled = steps_from(&matched);
    // the background's colour that a click did not reach: walled off, as the inside of an "o" is (a box reaches all of it)
    let to_walled = within.is_none().then(|| {
        let walled: Vec<bool> = matched.iter().zip(bgra.chunks_exact(4)).map(|(&m, p)| !m && alike([p[0], p[1], p[2]], from)).collect();
        steps_from(&walled)
    });
    // how much further than `b` the colour `a` lies from the background in a channel, seen in the direction of `b`
    let beyond = |a: [u8; 3], b: [u8; 3], c: usize| (i32::from(a[c]) - i32::from(b[c])) * (i32::from(b[c]) - i32::from(from[c])).signum();
    let slack = i32::from(TOLERANCE);

    // Whether (x, y) is in ClearType text whose channels reach `ink`. There the blue of a pixel and the red of the next one lie side by
    // side on the screen, a third of a pixel apart, and so are covered almost alike, while each channel changes a lot from one pixel
    // to the next. Elsewhere the channels of a pixel change together.
    let cleartype = |x: i32, y: i32, ink: [u8; 3]| {
        let span = |c: usize| f32::from(ink[c]) - f32::from(from[c]);
        let tells = |c: &usize| span(*c).abs() > TEXT_NARROW_SPAN;
        // (B G R in memory, red to blue on the screen)
        let (Some(left), Some(right)) = ([2, 1, 0].into_iter().find(tells), [0, 1, 2].into_iter().find(tells)) else { return false };
        let change = |a: u8, of: usize, b: u8, to: usize| {
            ((f32::from(b) - f32::from(from[to])) / span(to) - (f32::from(a) - f32::from(from[of])) / span(of)).abs()
        };
        let (mut border, mut pixels) = (0.0, 0.0);
        for (x, y) in block(x, y, TEXT_BLOCK.0, TEXT_BLOCK.1).filter(|(x, _)| x + 1 < width) {
            let (p, next) = (pixel(x, y), pixel(x + 1, y));
            border += change(p[right], right, next[left], left);
            pixels += (change(p[left], left, next[left], left) + change(p[right], right, next[right], right)) / 2.0;
        }
        pixels >= TEXT_LEAST_CHANGE && border <= TEXT_BORDER_SHARE * pixels
    };

    // the new colour of a pixel on the soft edge of the fill, `None` if it is not one
    let blended = |x: i32, y: i32| -> Option<[u8; 3]> {
        // (what stands nearer to a walled-off patch is the edge of that one, which keeps the old colour)
        let steps = to_filled[index(x, y)];
        if steps > TEXT_EDGE_REACH || (steps > EDGE_REACH && to_walled.as_ref().is_some_and(|w| w[index(x, y)] < steps)) {
            return None;
        }
        let p = pixel(x, y);
        // (in the background's colour but not connected to the seed: walled off, so it stays)
        if alike(p, from) {
            return None;
        }
        // the rim of another flat area or a corner of it, not an edge (a corner in exactly its colour: the rounded corner of a panel
        // that is hardly lighter than the page has soft pixels close to it)
        if flat(x, y) || around(x, y, 1).any(|(i, j)| pixel(i, j) == p && flat(i, j)) {
            return None;
        }
        // each channel's value nearby that is furthest from the background
        let parts: [u8; 3] = std::array::from_fn(|c| {
            around(x, y, INK_REACH).map(|(x, y)| pixel(x, y)[c]).max_by_key(|v| v.abs_diff(from[c])).unwrap_or(p[c])
        });
        // (only text gets the long reach and the wide search for its ink: they would eat into a photo and take an icon's colours apart)
        let text = cleartype(x, y, parts);
        if steps > EDGE_REACH && !text {
            return None;
        }
        // what the edge is blended with: the colour nearby that is furthest from the background
        let distance = |q: [u8; 3]| (0..3).map(|c| u16::from(q[c].abs_diff(from[c]))).sum::<u16>();
        let furthest = around(x, y, INK_REACH).map(|(x, y)| pixel(x, y)).max_by_key(|&q| distance(q))?;
        // A thin ClearType stem has no pixel of the pure ink, only an orange and a blue one beside each other that each hold a part of
        // it. Then no pixel nearby is as far from the background as the others in every channel, and the ink is the one from the
        // letters around that is. Of several the colour closest to the background, so that red text beside black text stays red, and
        // if possible one no neighbour goes beyond, because others are only partly covered themselves.
        let whole = |q: [u8; 3]| (0..3).all(|c| beyond(q, parts, c) >= -slack);
        // (or two colours lie side by side, each with a pure ink of its own. Around a stroke that is crisp or smoothed in grey, each
        // pixel is an even mix of its ink and the background in all channels, which it never is around a ClearType stem)
        let even = |x: i32, y: i32| {
            let q = pixel(x, y);
            let span = |c: usize| f32::from(q[c]) - f32::from(from[c]);
            let widest = (0..3).fold(0, |a, b| if span(b).abs() > span(a).abs() { b } else { a });
            !alike(q, from)
                && around(x, y, 1).map(|(x, y)| pixel(x, y)).all(|n| {
                    let share = (f32::from(n[widest]) - f32::from(from[widest])) / span(widest);
                    share <= 1.0 && (0..3).all(|c| (f32::from(from[c]) + share * span(c) - f32::from(n[c])).abs() <= f32::from(TOLERANCE))
                })
        };
        let ink = if whole(furthest) {
            furthest
        } else if let Some((x, y)) = around(x, y, 1).filter(|&(x, y)| even(x, y)).max_by_key(|&(x, y)| distance(pixel(x, y))) {
            pixel(x, y)
        } else if !text {
            furthest
        } else {
            let partly = |x: i32, y: i32| around(x, y, 1).any(|(i, j)| (0..3).any(|c| beyond(pixel(i, j), pixel(x, y), c) > slack));
            block(x, y, TEXT_INK_REACH.0, TEXT_INK_REACH.1)
                .filter(|&(x, y)| whole(pixel(x, y)))
                .min_by_key(|&(x, y)| (partly(x, y), distance(pixel(x, y))))
                .map_or(parts, |(x, y)| pixel(x, y))
        };
        let between = |c: usize| {
            let (low, high) = (from[c].min(ink[c]), from[c].max(ink[c]));
            (low.saturating_sub(TOLERANCE)..=high.saturating_add(TOLERANCE)).contains(&p[c])
        };
        if !(0..3).all(between) {
            return None;
        }
        // each channel on its own, because ClearType colours each on its own. Where the ink shares (nearly) the background's value,
        // as red ink on white does in red, the channel with the widest span tells the coverage instead, or the ink's colour is lost.
        let span = |c: usize| f32::from(ink[c]) - f32::from(from[c]);
        let coverage = |c: usize| if span(c) == 0.0 { 0.0 } else { ((f32::from(p[c]) - f32::from(from[c])) / span(c)).clamp(0.0, 1.0) };
        let widest = (0..3).max_by(|&a, &b| span(a).abs().total_cmp(&span(b).abs()))?;
        Some(std::array::from_fn(|c| {
            let a = coverage(if span(c).abs() <= if text { TEXT_NARROW_SPAN } else { NARROW_SPAN } { widest } else { c });
            (f32::from(p[c]) + (1.0 - a) * (f32::from(to[c]) - f32::from(from[c]))).round().clamp(0.0, 255.0) as u8
        }))
    };

    // nothing further than the edge reach from a filled pixel can change, so the rest is not looked at
    let mut filled = Rect::default();
    for y in bounds.top..bounds.bottom {
        for x in bounds.left..bounds.right {
            if matched[index(x, y)] {
                filled = filled.union(&Rect::new(x, y, x + 1, y + 1));
            }
        }
    }
    if filled.is_empty() {
        return None;
    }
    let reach = i32::from(TEXT_EDGE_REACH);
    let near = Rect::new(filled.left - reach, filled.top - reach, filled.right + reach, filled.bottom + reach).intersect(&bounds);

    // The rows are shared out over a few threads and waited for: a 4K snip full of text takes one thread about two seconds, and the
    // keys hook gives up on an interface thread that is busy for that long. (many small chunks, as text is not spread evenly)
    let row = near.width() as usize * 4;
    let mut out = vec![0; row * near.height() as usize];
    let threads = std::thread::available_parallelism().map_or(1, |n| n.get().min(8));
    let rows = (near.height() as usize).div_ceil(threads * 8);
    let chunks = std::sync::Mutex::new(out.chunks_mut(row * rows).zip((near.top..near.bottom).step_by(rows)));
    let work = || {
        let mut area = Rect::default();
        loop {
            // (in a statement of its own, so that the lock is not held while the chunk is worked on)
            let chunk = chunks.lock().ok().and_then(|mut c| c.next());
            let Some((chunk, top)) = chunk else { return area };
            for (line, y) in chunk.chunks_exact_mut(row).zip(top..) {
                for (pixel_out, x) in line.chunks_exact_mut(4).zip(near.left..) {
                    let old = pixel(x, y);
                    let new = if matched[index(x, y)] { Some(to) } else { blended(x, y) };
                    let new = new.filter(|&n| n != old);
                    if new.is_some() {
                        area = area.union(&Rect::new(x, y, x + 1, y + 1));
                    }
                    let [b, g, r] = new.unwrap_or(old);
                    pixel_out.copy_from_slice(&[b, g, r, if new.is_some() { 255 } else { 0 }]);
                }
            }
        }
    };
    let area = std::thread::scope(|s| {
        let others: Vec<_> = (1..threads).map(|_| s.spawn(work)).collect();
        // (a panic in a thread goes on here, as it would without threads)
        others.into_iter().fold(work(), |area, t| area.union(&t.join().unwrap_or_else(|e| std::panic::resume_unwind(e))))
    });
    if area.is_empty() {
        return None;
    }

    // cut down to the changed pixels, in place
    let row = area.width() as usize * 4;
    for y in 0..area.height() {
        let start = ((area.top - near.top + y) * near.width() + (area.left - near.left)) as usize * 4;
        out.copy_within(start..start + row, y as usize * row);
    }
    out.truncate(area.height() as usize * row);
    out.shrink_to_fit();
    Some(Recoloured { area, bgra: out })
}

#[cfg(test)]
mod tests {
    use super::{Color, Rect, Recoloured, recolour};
    use crate::annot::model::{Item, Kind};
    use crate::annot::raster;
    use crate::snip::frame::Frame;

    const PAGE: [u8; 3] = [245, 245, 245];
    const NEW: Color = Color(30, 40, 50);

    /// A picture of `PAGE` with the rectangles painted on it, colours as R G B.
    fn picture(w: i32, h: i32, marks: &[(Rect, [u8; 3])]) -> Vec<u8> {
        let mut b = Vec::new();
        for y in 0..h {
            for x in 0..w {
                let c = marks.iter().rev().find(|(r, _)| r.contains(x, y)).map_or(PAGE, |(_, c)| *c);
                b.extend([c[2], c[1], c[0], 255]);
            }
        }
        b
    }

    /// The colour (R G B) a buffer pixel changed to, `None` if it did not.
    fn at(r: &Recoloured, x: i32, y: i32) -> Option<[u8; 3]> {
        if !r.area.contains(x, y) {
            return None;
        }
        let i = (((y - r.area.top) * r.area.width() + (x - r.area.left)) * 4) as usize;
        (r.bgra[i + 3] == 255).then(|| [r.bgra[i + 2], r.bgra[i + 1], r.bgra[i]])
    }

    /// A black ring (a letter "o") on the page, its hole showing the page.
    fn ring() -> Vec<u8> {
        picture(20, 20, &[(Rect::new(5, 5, 15, 15), [0, 0, 0]), (Rect::new(8, 8, 12, 12), PAGE)])
    }

    #[test]
    fn a_click_fills_only_the_connected_area() {
        let r = recolour(&ring(), 20, 20, (0, 0), None, NEW).unwrap();
        assert_eq!(at(&r, 19, 19), Some([30, 40, 50]));
        assert_eq!(at(&r, 6, 6), None, "the ring keeps its colour");
        assert_eq!(at(&r, 10, 10), None, "the hole is walled off");
    }

    #[test]
    fn a_box_replaces_the_colour_inside_it_holes_too() {
        let r = recolour(&ring(), 20, 20, (3, 3), Some(Rect::new(3, 3, 17, 17)), NEW).unwrap();
        assert_eq!(at(&r, 10, 10), Some([30, 40, 50]));
        assert_eq!(at(&r, 2, 2), None, "outside the box");
    }

    #[test]
    fn a_nearly_equal_neighbour_is_another_colour() {
        let b = picture(20, 10, &[(Rect::new(10, 0, 20, 10), [255, 255, 255])]);
        let r = recolour(&b, 20, 10, (0, 0), None, NEW).unwrap();
        assert_eq!(r.area, Rect::new(0, 0, 10, 10));
    }

    #[test]
    fn a_soft_edge_is_blended_into_the_new_colour() {
        // page | half page, half black | black
        let b = picture(12, 5, &[(Rect::new(4, 0, 5, 5), [122, 122, 122]), (Rect::new(5, 0, 12, 5), [0, 0, 0])]);
        let r = recolour(&b, 12, 5, (0, 0), None, Color(45, 45, 45)).unwrap();
        // 122 + half of (45 - 245)
        assert!(at(&r, 4, 2).unwrap()[0].abs_diff(23) <= 2, "{:?}", at(&r, 4, 2));
        assert_eq!(at(&r, 5, 2), None);
    }

    #[test]
    fn the_rim_of_another_flat_area_is_not_taken_for_a_soft_edge() {
        let b = picture(20, 20, &[(Rect::new(10, 0, 20, 20), [255, 255, 255]), (Rect::new(12, 8, 14, 12), [0, 0, 0])]);
        let r = recolour(&b, 20, 20, (0, 0), None, NEW).unwrap();
        assert_eq!(at(&r, 10, 10), None);
    }

    #[test]
    fn recoloured_text_looks_like_text_drawn_on_the_new_colour() {
        // (white to navy under mid-coloured small text: the case where a left-over fringe shows most)
        let text_on = |bg: [u8; 3]| {
            let mut f = Frame::filled(120, 24, [bg[2], bg[1], bg[0], 255]);
            let kind = Kind::text((4.0, 4.0), "good eel 8", 1000.0);
            let item = Item { id: 1, kind, color: Color(110, 110, 120), width: 13.0 };
            assert!(raster::render(&mut f, (0, 0), &[item], false));
            f.bgra
        };
        let (old, want) = (text_on([255, 255, 255]), text_on([20, 30, 60]));
        let r = recolour(&old, 120, 24, (0, 0), Some(Rect::new(0, 0, 120, 24)), Color(20, 30, 60)).unwrap();
        for y in 0..24 {
            for x in 0..120 {
                let i = ((y * 120 + x) * 4) as usize;
                let got = at(&r, x, y).unwrap_or([old[i + 2], old[i + 1], old[i]]);
                for c in 0..3 {
                    assert!(got[c].abs_diff(want[i + 2 - c]) <= 24, "({x}, {y}): {got:?}");
                }
            }
        }
    }

    #[test]
    fn nothing_to_change_is_nothing() {
        assert!(recolour(&ring(), 20, 20, (0, 0), None, Color(245, 245, 245)).is_none());
        assert!(recolour(&ring(), 20, 20, (-1, 0), None, NEW).is_none(), "a start outside");
        assert!(recolour(&[0; 8], 20, 20, (0, 0), None, NEW).is_none(), "a buffer of the wrong size");
    }

    /// What the middle of a 1 px upright line of `line` on `ground` becomes when the ground turns `to`; `None` if it stays.
    fn line_on(ground: [u8; 3], line: [u8; 3], to: Color) -> Option<[u8; 3]> {
        let b = picture(11, 5, &[(Rect::new(0, 0, 11, 5), ground), (Rect::new(5, 0, 6, 5), line)]);
        at(&recolour(&b, 11, 5, (0, 0), None, to).unwrap(), 5, 2)
    }

    /// The same for the half-covered pixel between `ground` on the left and `ink` on the right.
    fn edge_of(ground: [u8; 3], half: [u8; 3], ink: [u8; 3], to: Color) -> [u8; 3] {
        let b = picture(12, 5, &[(Rect::new(0, 0, 4, 5), ground), (Rect::new(4, 0, 5, 5), half), (Rect::new(5, 0, 12, 5), ink)]);
        at(&recolour(&b, 12, 5, (0, 0), None, to).unwrap(), 4, 2).unwrap()
    }

    fn close(got: [u8; 3], want: [u8; 3]) {
        assert!((0..3).all(|c| got[c].abs_diff(want[c]) <= 2), "got {got:?}, want {want:?}");
    }

    const WHITE: [u8; 3] = [255, 255, 255];
    const NAVY: Color = Color(20, 30, 60);

    #[test]
    fn a_thin_red_line_keeps_its_red() {
        assert_eq!(line_on(WHITE, [255, 0, 0], NAVY), None);
    }

    #[test]
    fn a_soft_red_edge_keeps_its_red() {
        close(edge_of(WHITE, [255, 127, 127], [255, 0, 0], NAVY), [137, 15, 30]);
    }

    #[test]
    fn a_soft_blue_edge_keeps_its_blue() {
        close(edge_of(WHITE, [127, 127, 255], [0, 0, 255], NAVY), [10, 15, 157]);
        close(edge_of([0, 0, 255], [127, 127, 255], WHITE, Color(200, 0, 0)), [227, 127, 127]);
    }

    #[test]
    fn a_channel_the_ink_nearly_shares_with_the_background_follows_the_others() {
        close(edge_of(WHITE, [255, 127, 127], [254, 0, 0], NAVY), [137, 15, 30]);
    }

    #[test]
    fn a_thin_wall_keeps_the_inside_untouched() {
        // a 1 px outline: the inside corners lie within reach of the fill and are not a flat area's rim
        let b = picture(20, 20, &[(Rect::new(5, 5, 15, 15), [0, 0, 0]), (Rect::new(6, 6, 14, 14), PAGE)]);
        let r = recolour(&b, 20, 20, (0, 0), None, NEW).unwrap();
        for y in 6..14 {
            for x in 6..14 {
                assert_eq!(at(&r, x, y), None, "({x}, {y})");
            }
        }
    }

    /// Small text as ClearType draws it, in `ink` on `ground`: stems 1 px wide that start `shift` thirds of a pixel in, each colour
    /// channel covered on its own (a third of a pixel apart, smoothed over five thirds), so that most stems have no pixel of the pure ink.
    /// "T", "1", "illi" so tight that no pixel between the stems keeps the ground's colour, "m", and a bar with the pure ink.
    fn cleartype(ground: [u8; 3], ink: [u8; 3], shift: usize) -> Vec<u8> {
        // in thirds of a pixel: left, width; in pixels: top, bottom
        let strokes = [
            (9, 15, 3, 4), (15, 3, 4, 12), // T
            (30, 6, 4, 5), (33, 3, 3, 12), // 1
            (51, 3, 5, 12), (51, 3, 3, 4), (61, 3, 3, 12), (71, 3, 3, 12), (81, 3, 5, 12), (81, 3, 3, 4), // illi
            (102, 24, 5, 6), (102, 3, 5, 12), (114, 3, 6, 12), (126, 3, 6, 12), // m
        ];
        let inked = |third: i32, y: i32| {
            let third = third - shift as i32;
            strokes.iter().any(|&(x, w, top, bottom)| (x..x + w).contains(&third) && (top..bottom).contains(&y))
        };
        let mut b = Vec::new();
        for y in 0..16 {
            for x in 0..50 {
                let channel = |c: i32| {
                    let covered: i32 = [1, 2, 3, 2, 1].iter().zip(-2..).map(|(weight, d)| weight * i32::from(inked(x * 3 + c + d, y))).sum();
                    let (g, i) = (i32::from(ground[c as usize]), i32::from(ink[c as usize]));
                    (g + (i - g) * covered / 9) as u8
                };
                b.extend([channel(2), channel(1), channel(0), 255]);
            }
        }
        b
    }

    #[test]
    fn recoloured_cleartype_text_has_no_fringe() {
        for ink in [[17, 17, 17], [185, 28, 28], [29, 78, 216]] {
            for shift in 0..3 {
                let (old, want) = (cleartype(PAGE, ink, shift), cleartype([30, 41, 59], ink, shift));
                let r = recolour(&old, 50, 16, (0, 0), Some(Rect::new(0, 0, 50, 16)), Color(30, 41, 59)).unwrap();
                let mut worst = (0, String::new());
                for y in 0..16 {
                    for x in 0..50 {
                        let i = ((y * 50 + x) * 4) as usize;
                        let was = [old[i + 2], old[i + 1], old[i]];
                        let got = at(&r, x, y).unwrap_or(was);
                        let off = (0..3).map(|c| got[c].abs_diff(want[i + 2 - c])).max().unwrap();
                        if off > worst.0 {
                            worst = (off, format!("({x}, {y}): {was:?} became {got:?}"));
                        }
                    }
                }
                // (a left-over pixel of the old page is up to 215 off; a stem's own ink can only be guessed from the text around it)
                assert!(worst.0 <= 80, "ink {ink:?}, shift {shift}: {} off at {}", worst.0, worst.1);
            }
        }
    }

    #[test]
    fn the_corners_of_solid_areas_side_by_side_keep_their_colours() {
        let (red, blue) = ([242, 80, 34], [0, 80, 234]);
        let b = picture(24, 12, &[(Rect::new(5, 3, 10, 8), red), (Rect::new(10, 3, 15, 8), blue)]);
        let r = recolour(&b, 24, 12, (0, 0), None, NEW).unwrap();
        for (x, y) in [(5, 3), (9, 3), (10, 3), (14, 3), (9, 7), (10, 7)] {
            assert_eq!(at(&r, x, y), None, "({x}, {y})");
        }
    }

    #[test]
    fn a_soft_edge_inside_a_thin_wall_keeps_the_inside_colour() {
        // the page inside the wall stays light after a click, and so must the soft edge of what stands on it
        let soft = (Rect::new(8, 7, 9, 13), [122, 122, 122]);
        let marks = [(Rect::new(5, 5, 15, 15), [0, 0, 0]), (Rect::new(6, 6, 14, 14), PAGE), soft, (Rect::new(9, 7, 12, 13), [0, 0, 0])];
        let r = recolour(&picture(20, 20, &marks), 20, 20, (0, 0), None, NEW).unwrap();
        for y in 7..13 {
            assert_eq!(at(&r, 8, y), None, "(8, {y})");
        }
    }

    #[test]
    fn text_on_another_panel_near_its_edge_is_left_alone() {
        // (the text stands on the white panel, not on the page that is filled four pixels away)
        let soft = (Rect::new(13, 4, 14, 12), [122, 122, 122]);
        let marks = [(Rect::new(10, 0, 30, 16), WHITE), soft, (Rect::new(14, 4, 16, 12), [0, 0, 0])];
        let r = recolour(&picture(30, 16, &marks), 30, 16, (0, 0), None, NEW).unwrap();
        for y in 4..12 {
            assert_eq!(at(&r, 13, y), None, "(13, {y})");
        }
    }

    #[test]
    fn the_rounded_rim_of_a_slightly_lighter_panel_is_blended() {
        let marks = [(Rect::new(10, 5, 30, 20), WHITE), (Rect::new(10, 5, 11, 6), [250; 3]), (Rect::new(11, 5, 12, 6), [254; 3])];
        let r = recolour(&picture(30, 20, &marks), 30, 20, (0, 0), None, NEW).unwrap();
        assert!(at(&r, 10, 5).is_some_and(|c| c[0] < 200), "{:?}", at(&r, 10, 5));
    }

    #[test]
    fn thin_lines_of_two_colours_side_by_side_keep_them() {
        let (red, blue) = ([185, 28, 28], [29, 78, 216]);
        for gap in 1..=3 {
            // (with black beside them, which is as far from the page as both together, and without)
            for black in [false, true] {
                let mut marks = vec![(Rect::new(8, 3, 9, 13), red), (Rect::new(9 + gap, 3, 10 + gap, 13), blue)];
                if black {
                    marks.push((Rect::new(18, 3, 19, 13), [17, 17, 17]));
                }
                let r = recolour(&picture(30, 16, &marks), 30, 16, (0, 0), None, Color(30, 41, 59)).unwrap();
                for y in 3..13 {
                    assert_eq!((at(&r, 8, y), at(&r, 9 + gap, y)), (None, None), "gap {gap}, black {black}, row {y}");
                }
            }
        }
    }

    #[test]
    fn softly_drawn_lines_of_two_colours_side_by_side_keep_them() {
        // each line: a half-covered pixel, a full one, a half-covered one
        let lines = |ground: [u8; 3]| {
            let half = |ink: [u8; 3]| std::array::from_fn(|c| ((u16::from(ground[c]) + u16::from(ink[c])) / 2) as u8);
            let (red, blue) = ([185, 28, 28], [29, 78, 216]);
            let upright = |x: i32, c: [u8; 3]| (Rect::new(x, 3, x + 1, 13), c);
            let marks = [(Rect::new(0, 0, 30, 16), ground), upright(8, half(red)), upright(9, red), upright(10, half(red))];
            picture(30, 16, &[&marks[..], &[upright(12, half(blue)), upright(13, blue), upright(14, half(blue))]].concat())
        };
        let (old, want) = (lines(PAGE), lines([30, 41, 59]));
        let r = recolour(&old, 30, 16, (0, 0), None, Color(30, 41, 59)).unwrap();
        for (x, y) in (7..16).flat_map(|x| (3..13).map(move |y| (x, y))) {
            let i = ((y * 30 + x) * 4) as usize;
            let got = at(&r, x, y).unwrap_or([old[i + 2], old[i + 1], old[i]]);
            // (the blue ink is 29 from the page in blue, so a rounded level there is some six on the new colour)
            assert!((0..3).all(|c| got[c].abs_diff(want[i + 2 - c]) <= 6), "({x}, {y}): {got:?}");
        }
    }

    /// How many of the pixels for which `inside` is true became another colour by more than 20 in a channel, and how many there are.
    fn damaged(old: &[u8], r: &Recoloured, w: i32, h: i32, inside: impl Fn(i32, i32) -> bool) -> (usize, usize) {
        let all: Vec<_> = (0..h).flat_map(|y| (0..w).map(move |x| (x, y))).filter(|&(x, y)| inside(x, y)).collect();
        let changed = all.iter().filter(|&&(x, y)| {
            let i = ((y * w + x) * 4) as usize;
            at(r, x, y).is_some_and(|c| (0..3).any(|k| c[k].abs_diff(old[i + 2 - k]) > 20))
        });
        (changed.count(), all.len())
    }

    #[test]
    fn a_photo_beside_the_fill_keeps_all_but_its_rim() {
        // noise round a base colour, mostly in brightness: grass, and a light sky
        for (base, rough) in [([90, 120, 60], 60), ([205, 215, 235], 12)] {
            let mut seed = 1u32;
            let mut noise = |by: i32| {
                seed = seed.wrapping_mul(1_103_515_245).wrapping_add(12345);
                (seed >> 16) as i32 % (2 * by + 1) - by
            };
            let photo = Rect::new(10, 10, 70, 50);
            let mut old = picture(80, 60, &[]);
            for (x, y) in (photo.top..photo.bottom).flat_map(|y| (photo.left..photo.right).map(move |x| (x, y))) {
                let light = noise(rough);
                for c in 0..3 {
                    old[((y * 80 + x) * 4) as usize + 2 - c] = (base[c] + light + noise(rough / 4)).clamp(0, 255) as u8;
                }
            }
            let r = recolour(&old, 80, 60, (0, 0), None, Color(30, 41, 59)).unwrap();
            let (bad, all) = damaged(&old, &r, 80, 60, |x, y| (12..68).contains(&x) && (12..48).contains(&y));
            assert!(bad * 50 <= all, "{base:?}: {bad} of {all} pixels changed more than two deep");
        }
    }

    #[test]
    fn a_small_icon_of_many_colours_keeps_them() {
        // a quarter of a rainbow, 15 px wide, its bands one and a half
        let bands = [[230, 60, 50], [250, 150, 40], [250, 215, 70], [60, 180, 90], [60, 120, 230], [140, 80, 200]];
        let band = |x: i32, y: i32| {
            let r = (f64::from((x - 18).pow(2) + (y - 18).pow(2))).sqrt();
            (x <= 18 && y <= 18 && r > 6.0 && r <= 15.0).then(|| bands[((15.0 - r) / 1.5) as usize])
        };
        let all = (0..24).flat_map(|y| (0..24).map(move |x| (x, y)));
        let marks: Vec<_> = all.filter_map(|(x, y)| band(x, y).map(|c| (Rect::new(x, y, x + 1, y + 1), c))).collect();
        let old = picture(24, 24, &marks);
        let r = recolour(&old, 24, 24, (0, 0), None, Color(30, 41, 59)).unwrap();
        let (bad, all) = damaged(&old, &r, 24, 24, |x, y| band(x, y).is_some());
        assert_eq!(bad, 0, "of {all} pixels");
    }
}
