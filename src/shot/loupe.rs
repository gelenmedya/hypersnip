//! The loupe of the region mode: the pixels around the pointer, each one large and sharp, in a box beside it, so that a corner of the
//! snip can be put exactly. Only with Settings › "Magnifying glass while choosing a region" on. It shows the pixels the snip is cut from, one quad each: a scaled picture would be smoothed.
//!
//! A corner of the region is the boundary between pixels (the right and bottom edges are left out, `geom::region`), so the cross's
//! lines lie on the left and top edge of the pointer's pixel, not through its middle. While a region is dragged, what it leaves out is
//! dimmed as on the screen.

use gpui_kit::*;

use super::finish::Source;
use super::plan;
use crate::rect::Rect;
use crate::snip::frame::{Frame, crop_parts};
use crate::snip::geom::{self, Monitor, Pt};

/// Screen pixels shown along each side; the pointer's boundary is in the middle.
pub const CELLS: i32 = 24;
/// How large one of them is drawn, logical px (made a whole number of device pixels, so that there are no seams).
const CELL: f32 = 8.0;
/// The gap between the pointer and the box.
const AWAY: f32 = 28.0;

/// The pixels around `at` (virtual screen), black where there is no monitor.
pub fn pixels(sources: &[Source], at: Pt) -> Option<Frame> {
    let parts: Vec<_> = sources.iter().map(Source::part).collect();
    let half = CELLS / 2;
    crop_parts(&parts, Rect::new(at.0 - half, at.1 - half, at.0 + half, at.1 + half))
}

/// The loupe in the window on `m`, which is `window` logical px large, for a pointer at `at` (virtual screen). `region`: what is being
/// dragged. `avoid`: the mode toolbar (virtual screen), which is a window of its own and lies over this one.
pub fn element(m: &Monitor, at: Pt, sources: &[Source], region: Option<Rect>, window: (f32, f32), avoid: Rect, accent: Hsla) -> Option<Div> {
    let frame = pixels(sources, at)?;
    let scale = if m.scale.is_finite() && m.scale > 0.0 { m.scale } else { 1.0 };
    let cell = (CELL * scale).round() / scale;
    let side = cell * CELLS as f32;
    let (x, y, ..) = geom::to_local(m, Rect::new(at.0, at.1, at.0 + 1, at.1 + 1));
    let (al, at_, aw, ah) = geom::to_local(m, avoid);
    let (l, t) = plan::beside((x, y), side, AWAY, window, (al, at_, al + aw, at_ + ah));
    // (on a device pixel, as the cells are)
    let (l, t) = ((l * scale).round() / scale, (t * scale).round() / scale);
    let first = (at.0 - CELLS / 2, at.1 - CELLS / 2);
    let line = 1.0 / scale;

    let paint = canvas(
        |_, _, _| (),
        move |_, _, window, _| {
            let rect = |x: f32, y: f32, w: f32, h: f32| Bounds::new(point(px(x), px(y)), size(px(w), px(h)));
            for row in 0..CELLS {
                for col in 0..CELLS {
                    let i = (row * CELLS + col) as usize * 4;
                    let (b, g, r) = (frame.bgra[i], frame.bgra[i + 1], frame.bgra[i + 2]);
                    let dim = region.is_some_and(|r| !r.contains(first.0 + col, first.1 + row));
                    let f = if dim { 0.45 } else { 1.0 };
                    let c = Rgba { r: f32::from(r) / 255.0 * f, g: f32::from(g) / 255.0 * f, b: f32::from(b) / 255.0 * f, a: 1.0 };
                    window.paint_quad(fill(rect(l + col as f32 * cell, t + row as f32 * cell, cell, cell), c));
                }
            }
            let mid = cell * (CELLS / 2) as f32;
            window.paint_quad(fill(rect(l, t + mid, side, line), accent));
            window.paint_quad(fill(rect(l + mid, t, line, side), accent));
        },
    )
    .absolute()
    .left_0()
    .top_0()
    .w(px(window.0))
    .h(px(window.1));

    let frame_box = div().absolute().left(px(l - 2.0)).top(px(t - 2.0)).w(px(side + 4.0)).h(px(side + 4.0)).border_2().border_color(accent);
    Some(div().absolute().top_0().left_0().child(paint).child(frame_box))
}
