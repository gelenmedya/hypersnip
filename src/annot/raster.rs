//! The export: the annotations drawn onto the captured pixels, on the CPU, at the capture's own pixel scale (the items are in device
//! pixels of the virtual screen, so a snip over a 150 % monitor is annotated in the pixels it is made of, not in logical ones).
//!
//! ORDER. The censors and background fills are applied FIRST, to the captured pixels (they hide what was captured; an arrow drawn over a censored area
//! stays visible, and the overlay draws its censor previews under the other items the same way). Then the other items go on in z-order,
//! with all the spotlights as one dim at the place of the lowest of them (two spotlights light two places, they do not dim twice).
//! Shapes are anti-aliased by tiny-skia; text is a coverage mask from GDI (`gdi_text`).

use tiny_skia::{FillRule, LineCap, LineJoin, Paint, PathBuilder, Pixmap, Stroke, Transform};

use super::censor;
use super::gdi_text;
use super::model::{self, CODE_GROUND, Color, FRect, Item, Kind, Link, MARKER_ALPHA, MARKER_FACTOR, PtF, SPOTLIGHT_DIM};
use super::text_layout::Layout;
use crate::rect::Rect;
use crate::snip::frame::Frame;

fn paint(c: Color, alpha: f32, aa: bool) -> Paint<'static> {
    let mut p = Paint::default();
    p.set_color_rgba8(c.0, c.1, c.2, (alpha.clamp(0.0, 1.0) * 255.0).round() as u8);
    p.anti_alias = aa;
    p
}

fn stroke(width: f32, cap: LineCap, join: LineJoin) -> Stroke {
    Stroke { width: width.max(0.5), line_cap: cap, line_join: join, ..Default::default() }
}

/// Draws `items` onto `frame`, which is the pixels of the virtual-screen rectangle whose top-left is `origin`. Returns false when the
/// frame is not consistent (nothing is touched).
pub fn render(frame: &mut Frame, origin: (i32, i32), items: &[Item], connect_steps: bool) -> bool {
    let links = if connect_steps { model::step_links(items) } else { Vec::new() };
    let order = model::paint_order(items);
    let links = model::place_links(&links, &order);
    let order: Vec<Item> = order.into_iter().cloned().collect();
    render_ordered(frame, origin, &order, &links)
}

/// [`render`] for items that are already in the order of [`model::paint_order`], drawn exactly as they stand, and the arrows between
/// the numbered markers, each before the item at its index. A PART of a document must be drawn with this: ordered again without the
/// rest, a drawing could come out from under its censor (it may lie there only because of a glass that is not in the part).
pub fn render_ordered(frame: &mut Frame, origin: (i32, i32), order: &[Item], links: &[(usize, Link)]) -> bool {
    if !frame.is_consistent() {
        return false;
    }
    if order.is_empty() {
        return true;
    }
    let (w, h) = (frame.width, frame.height);
    let local = |p: PtF| (p.0 - origin.0 as f32, p.1 - origin.1 as f32);
    let local_rect = |r: &FRect| FRect { l: r.l - origin.0 as f32, t: r.t - origin.1 as f32, r: r.r - origin.0 as f32, b: r.b - origin.1 as f32 };

    // the picture as a pixmap, then everything in its order
    let Some(mut pm) = Pixmap::new(w, h) else { return false };
    for (d, s) in pm.data_mut().chunks_exact_mut(4).zip(frame.bgra.chunks_exact(4)) {
        d.copy_from_slice(&[s[2], s[1], s[0], 255]);
    }
    let dim_at = model::dim_at(&order.iter().collect::<Vec<_>>());
    let whole = FRect { l: 0.0, t: 0.0, r: w as f32, b: h as f32 };
    // (one more turn than there are items: the dim or the connectors may go after the last)
    for ix in 0..=order.len() {
        for (_, link) in links.iter().filter(|(at, _)| *at == ix) {
            let (color, sw) = (link.color, link.width);
            let (start, end) = (local(link.start), local(link.end));
            let shape = model::arrow_shape(start, end, sw);
            let p = paint(color, 1.0, true);
            let st = stroke(sw, LineCap::Round, LineJoin::Round);
            for (d0, d1) in model::dashed_segments(start, shape.shaft_end, sw * 3.0, sw * 2.0) {
                let mut pb = PathBuilder::new();
                pb.move_to(d0.0, d0.1);
                pb.line_to(d1.0, d1.1);
                if let Some(path) = pb.finish() {
                    pm.stroke_path(&path, &p, &st, Transform::identity(), None);
                }
            }
            let mut hb = PathBuilder::new();
            hb.move_to(shape.tip.0, shape.tip.1);
            hb.line_to(shape.left.0, shape.left.1);
            hb.line_to(shape.right.0, shape.right.1);
            hb.close();
            if let Some(path) = hb.finish() {
                pm.fill_path(&path, &p, FillRule::Winding, Transform::identity(), None);
            }
        }
        if dim_at == Some(ix) {
            let holes: Vec<FRect> = order.iter().filter_map(|i| if let Kind::Spotlight(r) = &i.kind { Some(local_rect(r)) } else { None }).collect();
            let p = paint(Color(0, 0, 0), SPOTLIGHT_DIM, false);
            for piece in model::subtract_rects(whole, &holes) {
                if let Some(r) = tiny_skia::Rect::from_ltrb(piece.l, piece.t, piece.r, piece.b) {
                    pm.fill_rect(r, &p, Transform::identity(), None);
                }
            }
        }
        let Some(it) = order.get(ix) else { break };
        match &it.kind {
            Kind::Spotlight(_) => {}
            Kind::Censor { r, mode } => {
                // (the pixmap is R G B A and the censor works on B G R A: only the solid block's colour can tell, so it is swapped)
                let px = local_rect(r).to_rect(&Rect::new(0, 0, w as i32, h as i32));
                censor::apply(pm.data_mut(), w, h, px, *mode, it.width, Color(it.color.2, it.color.1, it.color.0));
            }
            Kind::Piece { at, bitmap } => {
                let at = local(*at);
                blit(&mut pm, bitmap, (at.0.round() as i32, at.1.round() as i32));
            }
            Kind::Recolour { at, bitmap } => {
                let at = local(*at);
                blit_changed(&mut pm, bitmap, (at.0.round() as i32, at.1.round() as i32));
            }
            Kind::Fill(r) => {
                let r = local_rect(r);
                if let Some(rect) = tiny_skia::Rect::from_ltrb(r.l, r.t, r.r, r.b) {
                    pm.fill_rect(rect, &paint(it.color, 1.0, false), Transform::identity(), None);
                }
            }
            Kind::Lens { at } => {
                // (see `Kind::hides`)
                let mut seen = pm.clone();
                for later in order[ix + 1..].iter().filter(|i| i.kind.hides()) {
                    match &later.kind {
                        Kind::Censor { r, mode } => {
                            let px = local_rect(r).to_rect(&Rect::new(0, 0, w as i32, h as i32));
                            censor::apply(seen.data_mut(), w, h, px, *mode, later.width, Color(later.color.2, later.color.1, later.color.0));
                        }
                        Kind::Piece { at, bitmap } => {
                            let at = local(*at);
                            blit(&mut seen, bitmap, (at.0.round() as i32, at.1.round() as i32));
                        }
                        Kind::Recolour { at, bitmap } => {
                            let at = local(*at);
                            blit_changed(&mut seen, bitmap, (at.0.round() as i32, at.1.round() as i32));
                        }
                        Kind::Fill(r) => {
                            let r = local_rect(r);
                            if let Some(rect) = tiny_skia::Rect::from_ltrb(r.l, r.t, r.r, r.b) {
                                seen.fill_rect(rect, &paint(later.color, 1.0, false), Transform::identity(), None);
                            }
                        }
                        Kind::Erase(v) => stroke_points(&mut seen, v.iter().map(|p| local(*p)).collect(), later.width, &paint(later.color, 1.0, true)),
                        _ => {}
                    }
                }
                lens(&mut pm, &seen, local(*at), it.width, it.color);
            }
            Kind::Erase(v) => stroke_points(&mut pm, v.iter().map(|p| local(*p)).collect(), it.width, &paint(it.color, 1.0, true)),
            Kind::Line { a, b } => {
                let (a, b) = (local(*a), local(*b));
                let mut pb = PathBuilder::new();
                pb.move_to(a.0, a.1);
                pb.line_to(b.0, b.1);
                if let Some(path) = pb.finish() {
                    pm.stroke_path(&path, &paint(it.color, 1.0, true), &stroke(it.width, LineCap::Round, LineJoin::Round), Transform::identity(), None);
                }
            }
            Kind::Arrow { a, b } => {
                let (a, b) = (local(*a), local(*b));
                let shape = model::arrow_shape(a, b, it.width);
                let mut pb = PathBuilder::new();
                pb.move_to(a.0, a.1);
                pb.line_to(shape.shaft_end.0, shape.shaft_end.1);
                if let Some(path) = pb.finish() {
                    pm.stroke_path(&path, &paint(it.color, 1.0, true), &stroke(it.width, LineCap::Round, LineJoin::Round), Transform::identity(), None);
                }
                let mut hb = PathBuilder::new();
                hb.move_to(shape.tip.0, shape.tip.1);
                hb.line_to(shape.left.0, shape.left.1);
                hb.line_to(shape.right.0, shape.right.1);
                hb.close();
                if let Some(path) = hb.finish() {
                    let p = paint(it.color, 1.0, true);
                    pm.fill_path(&path, &p, FillRule::Winding, Transform::identity(), None);
                    // (a stroke of the same colour rounds the head's corners and keeps a thin one visible)
                    pm.stroke_path(&path, &p, &stroke(it.width * 0.5, LineCap::Round, LineJoin::Round), Transform::identity(), None);
                }
            }
            Kind::Rect(r) => {
                let r = local_rect(r);
                if let Some(rect) = tiny_skia::Rect::from_ltrb(r.l, r.t, r.r, r.b) {
                    let path = PathBuilder::from_rect(rect);
                    pm.stroke_path(&path, &paint(it.color, 1.0, true), &stroke(it.width, LineCap::Butt, LineJoin::Miter), Transform::identity(), None);
                }
            }
            Kind::Ellipse(r) => {
                let r = local_rect(r);
                if let Some(path) = tiny_skia::Rect::from_ltrb(r.l, r.t, r.r, r.b).and_then(PathBuilder::from_oval) {
                    pm.stroke_path(&path, &paint(it.color, 1.0, true), &stroke(it.width, LineCap::Butt, LineJoin::Round), Transform::identity(), None);
                }
            }
            Kind::Pencil(v) => stroke_points(&mut pm, v.iter().map(|p| local(*p)).collect(), it.width, &paint(it.color, 1.0, true)),
            Kind::Marker(v) => stroke_points(&mut pm, v.iter().map(|p| local(*p)).collect(), it.width * MARKER_FACTOR, &paint(it.color, MARKER_ALPHA, true)),
            Kind::Number { at, n, arrow, label, layout, .. } => {
                let c = local(*at);
                let pill = model::step_label_pill(*at, it.width, label, layout.width, false);
                if let Some(tip) = arrow
                    && ((tip.0 - at.0).powi(2) + (tip.1 - at.1).powi(2)).sqrt() > it.width
                {
                    let tip = local(*tip);
                    let aw = model::number_arrow_width(it.width);
                    let shape = model::arrow_shape(c, tip, aw);
                    let mut pb = PathBuilder::new();
                    pb.move_to(c.0, c.1);
                    pb.line_to(shape.shaft_end.0, shape.shaft_end.1);
                    if let Some(path) = pb.finish() {
                        pm.stroke_path(&path, &paint(it.color, 1.0, true), &stroke(aw, LineCap::Round, LineJoin::Round), Transform::identity(), None);
                    }
                    let mut hb = PathBuilder::new();
                    hb.move_to(shape.tip.0, shape.tip.1);
                    hb.line_to(shape.left.0, shape.left.1);
                    hb.line_to(shape.right.0, shape.right.1);
                    hb.close();
                    if let Some(path) = hb.finish() {
                        let p = paint(it.color, 1.0, true);
                        pm.fill_path(&path, &p, FillRule::Winding, Transform::identity(), None);
                        pm.stroke_path(&path, &p, &stroke(aw * 0.5, LineCap::Round, LineJoin::Round), Transform::identity(), None);
                    }
                }
                let mut pb = PathBuilder::new();
                if let Some(pill) = pill {
                    let pr = local_rect(&pill);
                    let r = it.width;
                    pb.push_circle(c.0, c.1, r);
                    pb.push_circle(pr.r - r, c.1, r);
                    if let Some(mid) = tiny_skia::Rect::from_ltrb(c.0, pr.t, pr.r - r, pr.b) {
                        pb.push_rect(mid);
                    }
                } else {
                    pb.push_circle(c.0, c.1, it.width);
                }
                if let Some(path) = pb.finish() {
                    pm.fill_path(&path, &paint(it.color, 1.0, true), FillRule::Winding, Transform::identity(), None);
                }
                let digits = gdi_text::plain(&n.to_string(), it.width * 1.15);
                if let Some(mask) = gdi_text::render(&digits) {
                    // (the box of the digits, not the mask's padding)
                    let (x, y) = ((c.0 - digits.width / 2.0).round() as i32, (c.1 - mask.h as f32 / 2.0 + 1.0).round() as i32);
                    blend_mask(&mut pm, &mask, (x - mask.left, y), it.color.contrast());
                }
                if pill.is_some() && !label.is_empty() {
                    let at = (c.0 + it.width + it.width * 0.35, c.1 - layout.height / 2.0);
                    draw_text(&mut pm, layout, at, it.color.contrast());
                }
            }
            Kind::Text { at, bg, layout, .. } => {
                let mut ink = it.color;
                if *bg {
                    rounded(&mut pm, local_rect(&it.bounds()), it.width * 0.25, &paint(it.color, 1.0, true));
                    ink = it.color.contrast();
                }
                let at = local(*at);
                draw_text(&mut pm, layout, at, ink);
            }
        }
    }

    for (s, d) in pm.data().chunks_exact(4).zip(frame.bgra.chunks_exact_mut(4)) {
        d.copy_from_slice(&[s[2], s[1], s[0], 255]);
    }
    true
}

/// A laid out text with its letters' box at `at`: the tinted ground of the code in it, then the letters. Both sit on whole pixels, as
/// on the screen.
fn draw_text(pm: &mut Pixmap, text: &Layout, at: PtF, ink: Color) {
    let at = (at.0.round(), at.1.round());
    for row in &text.rows {
        for run in row.runs.iter().filter(|r| r.style.code) {
            if let Some(r) = tiny_skia::Rect::from_ltrb(at.0 + run.x, at.1 + row.top, at.0 + run.x + run.width(), at.1 + row.top + row.height) {
                pm.fill_rect(r, &paint(ink, CODE_GROUND, false), Transform::identity(), None);
            }
        }
    }
    if let Some(mask) = gdi_text::render(text) {
        blend_mask(pm, &mask, (at.0 as i32 - mask.left, at.1 as i32), ink);
    }
}

/// A filled rectangle with rounded corners.
fn rounded(pm: &mut Pixmap, r: FRect, radius: f32, paint: &Paint) {
    let radius = radius.min(r.width() / 2.0).min(r.height() / 2.0).max(0.0);
    let mut pb = PathBuilder::new();
    pb.move_to(r.l + radius, r.t);
    pb.line_to(r.r - radius, r.t);
    pb.quad_to(r.r, r.t, r.r, r.t + radius);
    pb.line_to(r.r, r.b - radius);
    pb.quad_to(r.r, r.b, r.r - radius, r.b);
    pb.line_to(r.l + radius, r.b);
    pb.quad_to(r.l, r.b, r.l, r.b - radius);
    pb.line_to(r.l, r.t + radius);
    pb.quad_to(r.l, r.t, r.l + radius, r.t);
    pb.close();
    if let Some(path) = pb.finish() {
        pm.fill_path(&path, paint, FillRule::Winding, Transform::identity(), None);
    }
}

/// A piece's pixels copied with its top-left at `at`, cut to the pixmap.
fn blit(pm: &mut Pixmap, b: &model::Bitmap, at: (i32, i32)) {
    let (pw, ph) = (pm.width() as i32, pm.height() as i32);
    let data = pm.data_mut();
    for y in 0..b.h as i32 {
        for x in 0..b.w as i32 {
            let (dx, dy) = (at.0 + x, at.1 + y);
            if dx < 0 || dy < 0 || dx >= pw || dy >= ph {
                continue;
            }
            let s = (y as usize * b.w as usize + x as usize) * 4;
            let d = (dy as usize * pw as usize + dx as usize) * 4;
            data[d..d + 4].copy_from_slice(&[b.bgra[s + 2], b.bgra[s + 1], b.bgra[s], 255]);
        }
    }
}

/// A background fill's: only the pixels it changed, those with an alpha. (Not for pieces: a captured picture's alpha is not to be
/// trusted.)
fn blit_changed(pm: &mut Pixmap, b: &model::Bitmap, at: (i32, i32)) {
    let (pw, ph) = (pm.width() as i32, pm.height() as i32);
    let data = pm.data_mut();
    for y in 0..b.h as i32 {
        for x in 0..b.w as i32 {
            let (dx, dy) = (at.0 + x, at.1 + y);
            if dx < 0 || dy < 0 || dx >= pw || dy >= ph {
                continue;
            }
            let s = (y as usize * b.w as usize + x as usize) * 4;
            if b.bgra[s + 3] == 0 {
                continue;
            }
            let d = (dy as usize * pw as usize + dx as usize) * 4;
            data[d..d + 4].copy_from_slice(&[b.bgra[s + 2], b.bgra[s + 1], b.bgra[s], 255]);
        }
    }
}

/// The magnifying glass: what is under the middle of the disc, enlarged to fill it, then the ring. It reads the picture as it is at
/// this place in the order with everything that hides applied (`seen`), so what is hidden stays hidden in the glass.
fn lens(pm: &mut Pixmap, seen: &Pixmap, c: PtF, radius: f32, ring: Color) {
    let (w, h) = (pm.width() as i32, pm.height() as i32);
    let before = seen.data();
    // (between four pixels, so that the enlarged picture has no blocks; beyond the edge: the edge's)
    let sample = |x: f32, y: f32| -> [f32; 3] {
        let (x, y) = (x - 0.5, y - 0.5);
        let (x0, y0) = (x.floor(), y.floor());
        let (fx, fy) = (x - x0, y - y0);
        let px = |dx: i32, dy: i32| {
            let ix = (x0 as i32 + dx).clamp(0, w - 1);
            let iy = (y0 as i32 + dy).clamp(0, h - 1);
            let i = (iy * w + ix) as usize * 4;
            [f32::from(before[i]), f32::from(before[i + 1]), f32::from(before[i + 2])]
        };
        let (a, b, d, e) = (px(0, 0), px(1, 0), px(0, 1), px(1, 1));
        std::array::from_fn(|k| (a[k] * (1.0 - fx) + b[k] * fx) * (1.0 - fy) + (d[k] * (1.0 - fx) + e[k] * fx) * fy)
    };
    let data = pm.data_mut();
    for y in ((c.1 - radius - 1.0).floor() as i32).max(0)..((c.1 + radius + 1.0).ceil() as i32).min(h) {
        for x in ((c.0 - radius - 1.0).floor() as i32).max(0)..((c.0 + radius + 1.0).ceil() as i32).min(w) {
            let (dx, dy) = (x as f32 + 0.5 - c.0, y as f32 + 0.5 - c.1);
            let cover = (radius + 0.5 - (dx * dx + dy * dy).sqrt()).clamp(0.0, 1.0);
            if cover <= 0.0 {
                continue;
            }
            let big = sample(c.0 + dx / model::LENS_ZOOM, c.1 + dy / model::LENS_ZOOM);
            let i = (y * w + x) as usize * 4;
            for k in 0..3 {
                data[i + k] = (f32::from(data[i + k]) * (1.0 - cover) + big[k] * cover).round() as u8;
            }
        }
    }
    let mut pb = PathBuilder::new();
    pb.push_circle(c.0, c.1, radius);
    if let Some(path) = pb.finish() {
        pm.stroke_path(&path, &paint(ring, 1.0, true), &stroke(model::lens_ring(radius), LineCap::Butt, LineJoin::Round), Transform::identity(), None);
    }
}

/// A freehand line: a smooth curve through the middle of each segment (the points of a fast stroke are far apart; straight pieces would
/// show corners).
fn stroke_points(pm: &mut Pixmap, pts: Vec<PtF>, width: f32, p: &Paint) {
    let mut pb = PathBuilder::new();
    match pts.as_slice() {
        [] => return,
        [only] => pb.push_circle(only.0, only.1, (width / 2.0).max(0.5)),
        [a, b] => {
            pb.move_to(a.0, a.1);
            pb.line_to(b.0, b.1);
        }
        _ => {
            pb.move_to(pts[0].0, pts[0].1);
            for i in 1..pts.len() - 1 {
                let mid = ((pts[i].0 + pts[i + 1].0) / 2.0, (pts[i].1 + pts[i + 1].1) / 2.0);
                pb.quad_to(pts[i].0, pts[i].1, mid.0, mid.1);
            }
            let last = pts[pts.len() - 1];
            pb.line_to(last.0, last.1);
        }
    }
    let Some(path) = pb.finish() else { return };
    if pts.len() == 1 {
        pm.fill_path(&path, p, FillRule::Winding, Transform::identity(), None);
    } else {
        pm.stroke_path(&path, p, &stroke(width, LineCap::Round, LineJoin::Round), Transform::identity(), None);
    }
}

/// The coverage mask laid over the pixmap in `c` with its top-left at `at` (the pixmap is opaque, so a plain mix does it).
fn blend_mask(pm: &mut Pixmap, mask: &gdi_text::Mask, at: (i32, i32), c: Color) {
    let (pw, ph) = (pm.width() as i32, pm.height() as i32);
    let data = pm.data_mut();
    for my in 0..mask.h as i32 {
        let y = at.1 + my;
        if y < 0 || y >= ph {
            continue;
        }
        for mx in 0..mask.w as i32 {
            let x = at.0 + mx;
            if x < 0 || x >= pw {
                continue;
            }
            let a = u32::from(mask.a[(my as u32 * mask.w + mx as u32) as usize]);
            if a == 0 {
                continue;
            }
            let i = (y as usize * pw as usize + x as usize) * 4;
            for (k, src) in [c.0, c.1, c.2].into_iter().enumerate() {
                let dst = u32::from(data[i + k]);
                data[i + k] = ((dst * (255 - a) + u32::from(src) * a + 127) / 255) as u8;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::annot::model::{CensorMode, Doc, Tool};

    /// A frame of one colour (B G R).
    fn flat(w: u32, h: u32, bgr: [u8; 3]) -> Frame {
        Frame::filled(w, h, [bgr[0], bgr[1], bgr[2], 255])
    }

    fn at(f: &Frame, x: u32, y: u32) -> [u8; 3] {
        let p = f.pixel(x, y);
        [p[0], p[1], p[2]]
    }

    fn doc() -> Doc {
        Doc::new(Rect::new(0, 0, 200, 200), Rect::new(0, 0, 4000, 4000), 1.0, Color(255, 0, 0))
    }

    fn item(d: &mut Doc, tool: Tool, kind: Kind, width: f32) -> Item {
        d.tool = tool;
        let mut it = d.new_item(kind);
        it.width = width;
        it.relayout(false);
        it
    }

    #[test]
    fn a_rectangle_is_drawn_in_its_colour_on_its_border_only() {
        let mut d = doc();
        let it = item(&mut d, Tool::Rect, Kind::Rect(FRect { l: 20.0, t: 20.0, r: 120.0, b: 100.0 }), 4.0);
        let mut f = flat(200, 200, [10, 20, 30]);
        assert!(render(&mut f, (0, 0), &[it], false));
        assert_eq!(at(&f, 70, 20), [0, 0, 255], "the top edge: red, B G R order");
        assert_eq!(at(&f, 20, 60), [0, 0, 255], "the left edge");
        assert_eq!(at(&f, 70, 60), [10, 20, 30], "the inside is the picture");
        assert_eq!(at(&f, 150, 150), [10, 20, 30]);
    }

    #[test]
    fn annotations_follow_the_origin_of_the_snip_in_the_virtual_screen() {
        // the snip begins at (-300, 50): a monitor left of the primary one
        let mut d = Doc::new(Rect::new(-300, 50, -100, 250), Rect::new(-1000, 0, 1000, 1000), 1.0, Color(0, 255, 0));
        let it = item(&mut d, Tool::Rect, Kind::Rect(FRect { l: -280.0, t: 70.0, r: -200.0, b: 150.0 }), 4.0);
        let mut f = flat(200, 200, [0, 0, 0]);
        render(&mut f, (-300, 50), &[it], false);
        assert_eq!(at(&f, 20, 20 + 40), [0, 255, 0], "left edge at local x = 20, y = 20 + 40");
        assert_eq!(at(&f, 0, 0), [0, 0, 0]);
    }

    #[test]
    fn a_stroke_is_as_wide_as_the_item_says_in_device_pixels() {
        // at 200 % a stroke of the middle size is 8 px: the export must not halve it
        let mut d = Doc::new(Rect::new(0, 0, 200, 200), Rect::new(0, 0, 4000, 4000), 2.0, Color(255, 255, 255));
        d.tool = Tool::Line;
        let it = d.new_item(Kind::Line { a: (10.0, 100.0), b: (190.0, 100.0) });
        assert_eq!(it.width, 8.0);
        let mut f = flat(200, 200, [0, 0, 0]);
        render(&mut f, (0, 0), &[it], false);
        let white_rows = (0..200).filter(|y| at(&f, 100, *y) == [255, 255, 255]).count();
        assert!((7..=9).contains(&white_rows), "{white_rows} rows of the line");
    }

    #[test]
    fn a_censor_acts_on_the_captured_pixels_and_an_item_over_it_stays_visible() {
        let mut d = doc();
        // a picture with a vertical split: left black, right white
        let mut f = flat(200, 200, [0, 0, 0]);
        for y in 0..200 {
            for x in 100..200 {
                let i = (y * 200 + x) * 4;
                f.bgra[i..i + 4].copy_from_slice(&[255, 255, 255, 255]);
            }
        }
        let censor = item(&mut d, Tool::Censor, Kind::Censor { r: FRect { l: 40.0, t: 40.0, r: 160.0, b: 160.0 }, mode: CensorMode::Solid }, 10.0);
        let mut c = censor.clone();
        c.color = Color(200, 0, 100);
        let line = item(&mut d, Tool::Line, Kind::Line { a: (50.0, 100.0), b: (150.0, 100.0) }, 6.0);
        // the line comes BEFORE the censor in z-order and still shows: censors are applied to the captured pixels
        render(&mut f, (0, 0), &[line, c], false);
        assert_eq!(at(&f, 60, 60), [100, 0, 200], "solid block, B G R");
        assert_eq!(at(&f, 100, 100), [0, 0, 255], "the line, red, over the block");
        assert_eq!(at(&f, 30, 100), [0, 0, 0], "outside the block the picture is as it was");
        assert_eq!(at(&f, 170, 100), [255, 255, 255]);
    }

    #[test]
    fn a_spotlight_dims_everything_outside_it_and_two_of_them_do_not_dim_twice() {
        let mut d = doc();
        let a = item(&mut d, Tool::Spotlight, Kind::Spotlight(FRect { l: 20.0, t: 20.0, r: 80.0, b: 80.0 }), 3.0);
        let b = item(&mut d, Tool::Spotlight, Kind::Spotlight(FRect { l: 120.0, t: 120.0, r: 180.0, b: 180.0 }), 3.0);
        let mut f = flat(200, 200, [200, 200, 200]);
        render(&mut f, (0, 0), &[a, b], false);
        assert_eq!(at(&f, 50, 50), [200, 200, 200], "inside the first");
        assert_eq!(at(&f, 150, 150), [200, 200, 200], "inside the second");
        let dimmed = at(&f, 100, 100);
        let want = (200.0 * (1.0 - SPOTLIGHT_DIM)).round() as i32;
        assert!((i32::from(dimmed[0]) - want).abs() <= 2, "dimmed once: {dimmed:?} want {want}");
        assert_eq!(at(&f, 5, 190), dimmed, "the same dim everywhere outside");
    }

    #[test]
    fn a_numbered_marker_is_a_disc_with_its_digit_in_the_contrasting_colour() {
        let mut d = doc();
        d.color = Color(0xE5, 0x48, 0x4D);
        let it = item(&mut d, Tool::Number, Kind::number((100.0, 100.0), 7, None), 20.0);
        let mut f = flat(200, 200, [255, 255, 255]);
        render(&mut f, (0, 0), &[it], false);
        assert_eq!(at(&f, 100 - 17, 100), [0x4D, 0x48, 0xE5], "the disc's own colour near its edge");
        assert_eq!(at(&f, 100 + 40, 100), [255, 255, 255], "outside the disc");
        // the digit: some pixel inside the disc is white (the digit's colour on this red)
        let white = (80..120).flat_map(|y| (88..112).map(move |x| (x, y))).filter(|&(x, y)| at(&f, x, y) == [255, 255, 255]).count();
        assert!(white > 5, "the digit has {white} white pixels");
    }

    #[test]
    fn a_numbered_marker_with_arrow_paints_shaft_and_head_and_keeps_disc_intact() {
        let mut d = doc();
        d.color = Color(0xE5, 0x48, 0x4D);
        let it = item(&mut d, Tool::Number, Kind::number((60.0, 100.0), 2, Some((170.0, 100.0))), 20.0);
        let mut f = flat(200, 200, [255, 255, 255]);
        render(&mut f, (0, 0), &[it], false);
        let red = [0x4D, 0x48, 0xE5];
        // shaft pixel outside the disc
        assert_eq!(at(&f, 115, 100), red, "arrow shaft is painted");
        // arrowhead is wider than the shaft just behind the tip
        let head_col = (80..120).filter(|&y| at(&f, 160, y) == red).count();
        let shaft_col = (80..120).filter(|&y| at(&f, 115, y) == red).count();
        assert!(head_col > shaft_col, "arrowhead ({head_col} px) is wider than shaft ({shaft_col} px)");
        // disc and contrasting digit remain intact
        assert_eq!(at(&f, 60 - 17, 100), red);
        let white = (80..120).flat_map(|y| (48..72).map(move |x| (x, y))).filter(|&(x, y)| at(&f, x, y) == [255, 255, 255]).count();
        assert!(white > 5, "the digit has {white} white pixels");
    }

    #[test]
    fn text_puts_ink_in_its_colour_at_its_corner_and_nowhere_else() {
        let mut d = doc();
        d.color = Color(0, 0, 255);
        let it = item(&mut d, Tool::Text, Kind::text((30.0, 40.0), "Hello", 1000.0), 28.0);
        let mut f = flat(200, 200, [255, 255, 255]);
        render(&mut f, (0, 0), &[it], false);
        let blue = (0..200).flat_map(|y| (0..200).map(move |x| (x, y))).filter(|&(x, y)| at(&f, x, y) == [255, 0, 0]).collect::<Vec<_>>();
        assert!(blue.len() > 40, "{} pure blue pixels", blue.len());
        assert!(blue.iter().all(|&(x, y)| x >= 28 && (38..80).contains(&y)), "all of it at the box: {:?}", blue.iter().min());
        assert_eq!(at(&f, 5, 5), [255, 255, 255]);
    }

    #[test]
    fn an_arrow_has_a_head_at_its_end_and_a_marker_is_translucent() {
        let mut d = doc();
        let arrow = item(&mut d, Tool::Arrow, Kind::Arrow { a: (20.0, 100.0), b: (160.0, 100.0) }, 5.0);
        let mut f = flat(200, 200, [255, 255, 255]);
        render(&mut f, (0, 0), std::slice::from_ref(&arrow), false);
        let shape = model::arrow_shape((20.0, 100.0), (160.0, 100.0), 5.0);
        assert!((shape.left.1 - 100.0).abs() > 3.0 && (shape.right.1 - 100.0).abs() > 3.0, "the head is wider than the shaft");
        // just behind the tip the head is much taller than the shaft
        let col = (0..200).filter(|y| at(&f, 150, *y) == [0, 0, 255]).count();
        assert!(col >= 8, "the head is {col} px tall 10 px behind the tip");
        let shaft_col = (0..200).filter(|y| at(&f, 60, *y) == [0, 0, 255]).count();
        assert!(shaft_col <= 7, "the shaft is {shaft_col} px");
        // a marker over white is a lighter red, not the red itself
        let mut f2 = flat(200, 200, [255, 255, 255]);
        let mk = item(&mut d, Tool::Marker, Kind::Marker(vec![(20.0, 100.0), (120.0, 100.0)]), 4.0);
        render(&mut f2, (0, 0), &[mk], false);
        let p = at(&f2, 70, 100);
        assert!(p[0] > 100 && p[0] < 255 && p[2] == 255 && p[1] == p[0], "translucent: {p:?}");
    }

    #[test]
    fn a_fill_paints_only_the_pixels_it_changed() {
        // 2 x 1 bitmap: first pixel red and opaque, second with alpha 0, over a white frame
        let bitmap = model::Bitmap::new(2, 1, vec![0, 0, 255, 255, 0, 0, 0, 0]);
        let item = model::Item { id: 1, kind: Kind::Recolour { at: (1.0, 1.0), bitmap }, color: Color(0, 0, 0), width: 0.0 };
        let mut f = Frame::filled(4, 4, [255, 255, 255, 255]);
        assert!(render(&mut f, (0, 0), &[item], false));
        assert_eq!(f.pixel(1, 1), [0, 0, 255, 255]);
        assert_eq!(f.pixel(2, 1), [255, 255, 255, 255]);
    }

    #[test]
    fn a_magnifying_glass_shows_a_fill_made_after_it() {
        // a fill that changes only the 20 x 20 px around the glass's middle
        let bitmap = model::Bitmap::new(20, 20, [0, 0, 255, 255].repeat(400));
        let glass = model::Item { id: 1, kind: Kind::Lens { at: (100.0, 100.0) }, color: Color(0, 0, 0), width: 40.0 };
        let fill = model::Item { id: 2, kind: Kind::Recolour { at: (90.0, 90.0), bitmap }, color: Color(0, 0, 0), width: 0.0 };
        let mut f = flat(200, 200, [255, 255, 255]);
        assert!(render(&mut f, (0, 0), &[glass, fill], false));
        assert_eq!(at(&f, 116, 100), [0, 0, 255], "outside the fill, but the glass shows the filled middle there");
    }

    #[test]
    fn nothing_is_touched_for_an_inconsistent_frame_or_no_items() {
        let mut bad = Frame { width: 4, height: 4, bgra: vec![1; 10] };
        assert!(!render(&mut bad, (0, 0), &[], false));
        let mut f = flat(10, 10, [5, 6, 7]);
        let before = f.clone();
        assert!(render(&mut f, (0, 0), &[], false));
        assert_eq!(f, before);
    }

    #[test]
    fn a_numbered_marker_with_a_label_draws_a_pill_and_contrasting_label_text() {
        let mut d = doc();
        d.color = Color(0xE5, 0x48, 0x4D);
        let label = "Open".to_string();
        let r = 16.0;
        let it = item(&mut d, Tool::Number, Kind::Number { at: (40.0, 100.0), n: 2, arrow: None, label: label.clone(), md: false, layout: Default::default() }, r);
        let mut f = flat(200, 200, [255, 255, 255]);
        render(&mut f, (0, 0), &[it], false);
        // inside the pill to the right of the disc: red fill
        assert_eq!(at(&f, 40 + 20, 100 - 12), [0x4D, 0x48, 0xE5], "pill body is marker colour");
        // contrasting white pixels for the label text to the right of the disc
        let white_label = (88..112)
            .flat_map(|y| (60..130).map(move |x| (x, y)))
            .filter(|&(x, y)| at(&f, x, y) == [255, 255, 255])
            .count();
        assert!(white_label > 10, "label has {white_label} contrasting white pixels");
        // far right outside the pill is untouched background
        assert_eq!(at(&f, 190, 100), [255, 255, 255]);
    }

    #[test]
    fn step_connectors_paint_between_steps_only_when_enabled() {
        let mut d = doc();
        d.color = Color(255, 0, 0);
        let s1 = item(&mut d, Tool::Number, Kind::number((40.0, 100.0), 1, None), 15.0);
        let s2 = item(&mut d, Tool::Number, Kind::number((160.0, 100.0), 2, None), 15.0);
        let items = [s1, s2];

        let mut f_off = flat(200, 200, [255, 255, 255]);
        assert!(render(&mut f_off, (0, 0), &items, false));
        let painted_off = (60..140).filter(|&x| at(&f_off, x, 100) != [255, 255, 255]).count();
        assert_eq!(painted_off, 0, "space between steps untouched when connect_steps is false");

        let mut f_on = flat(200, 200, [255, 255, 255]);
        assert!(render(&mut f_on, (0, 0), &items, true));
        let painted_on = (60..140).filter(|&x| at(&f_on, x, 100) != [255, 255, 255]).count();
        assert!(painted_on > 10, "connector pixels painted between steps when connect_steps is true: {painted_on}");
    }

    #[test]
    fn the_order_a_background_fill_makes_changes_no_pixel() {
        // the same drawings with and without a fill that paints the picture it was made from, in many random snips: whatever the fill
        // moved over or left under covers and censors, now and for what is drawn later, the picture must stay the same
        fn fill_as_it_is(d: &mut Doc) {
            let items = d.items.clone();
            let under = model::split_for_fill(&items, &d.links()).0;
            let picture: Vec<Item> = under.iter().filter(|i| !matches!(i.kind, Kind::Lens { .. })).map(|i| (*i).clone()).collect();
            let mut f = flat(130, 130, [230, 220, 210]);
            assert!(render_ordered(&mut f, (0, 0), &picture, &d.links_in(&picture)));
            model::clear_glasses(&mut f.bgra, 130, (0.0, 0.0), &under);
            d.recolour((0.0, 0.0), model::Bitmap::new(130, 130, f.bgra));
        }
        let mut seed = 7u32;
        let mut pick = |n: u32| {
            seed = seed.wrapping_mul(1_103_515_245).wrapping_add(12_345);
            (seed >> 16) % n
        };
        for round in 0..300 {
            let mut plain = doc();
            let mut filled = doc();
            let connect = round % 2 == 1;
            (plain.connect_steps, filled.connect_steps) = (connect, connect);
            for _ in 0..3 + pick(9) {
                let mut p = || (pick(120) as f32, pick(120) as f32);
                let (a, b, c) = (p(), p(), p());
                let r = FRect::from_pts(a, b);
                let small = FRect::from_pts(a, (a.0 + 30.0, a.1 + 20.0));
                let pixels = (0..20 * 20).flat_map(|i| [(i % 251) as u8, 90, 200, 255]).collect();
                // (a blur over the edge of a glass mixes the glass in, and a fill leaves glasses out: only a solid censor is the same)
                let modes = if plain.items.iter().any(|i| matches!(i.kind, Kind::Lens { .. })) { 1 } else { 3 };
                let kind = match pick(16) {
                    0 => Kind::Arrow { a, b },
                    1 => Kind::Line { a, b },
                    2 => Kind::Rect(r),
                    3 => Kind::Ellipse(r),
                    4 => Kind::text(a, "ab", 1000.0),
                    5 => Kind::Pencil(vec![a, b, c]),
                    6 => Kind::Marker(vec![a, b, c]),
                    7 | 8 => Kind::number(a, plain.next_number(), None),
                    9 => Kind::Censor { r: small, mode: [CensorMode::Solid, CensorMode::Pixelate, CensorMode::Blur][pick(modes) as usize] },
                    10 => Kind::Piece { at: a, bitmap: model::Bitmap::new(20, 20, pixels) },
                    11 => Kind::Fill(small),
                    12 => Kind::Erase(vec![a, (a.0 + 15.0, a.1 + 9.0)]),
                    13 => Kind::Lens { at: a },
                    14 => Kind::Spotlight(r),
                    _ => {
                        fill_as_it_is(&mut filled);
                        continue;
                    }
                };
                let width = match kind {
                    Kind::Lens { .. } | Kind::Text { .. } => 16.0,
                    Kind::Number { .. } | Kind::Erase(_) | Kind::Censor { .. } => 8.0,
                    _ => 3.0,
                };
                let color = Color(pick(256) as u8, pick(256) as u8, pick(256) as u8);
                for d in [&mut plain, &mut filled] {
                    let mut it = d.new_item(kind.clone());
                    (it.color, it.width) = (color, width);
                    d.add(it);
                }
            }
            fill_as_it_is(&mut filled);
            let (mut f, mut g) = (flat(130, 130, [230, 220, 210]), flat(130, 130, [230, 220, 210]));
            render(&mut f, (0, 0), &plain.items, connect);
            render(&mut g, (0, 0), &filled.items, connect);
            let bad = (0..130 * 130).find(|i| at(&f, i % 130, i / 130) != at(&g, i % 130, i / 130));
            assert_eq!(bad.map(|i| (i % 130, i / 130)), None, "round {round}, connectors {connect}: {:#?}", filled.items.iter().map(|i| format!("{i:?}").chars().take(200).collect::<String>()).collect::<Vec<_>>());
        }
    }

    #[test]
    fn a_background_fills_behind_letters_that_contrast_and_stay_where_they_were() {
        let mut d = doc();
        let red = Color(220, 30, 30);
        let mut it = item(&mut d, Tool::Text, Kind::text((40.0, 40.0), "HIH", 500.0), 22.0);
        it.color = red;
        let drawn = |it: &Item| {
            let mut f = flat(200, 200, [0, 0, 0]);
            render(&mut f, (0, 0), std::slice::from_ref(it), false);
            f
        };
        let plain = drawn(&it);
        if let Kind::Text { bg, .. } = &mut it.kind {
            *bg = true;
        }
        let filled = drawn(&it);
        let b = it.bounds();
        let bgr = |c: Color| [c.2, c.1, c.0];
        assert_eq!(at(&filled, b.l as u32 + 2, ((b.t + b.b) / 2.0) as u32), bgr(red), "the box");
        // the first pixel of the letters, inside the box's rounded corners
        let first = |f: &Frame, want: [u8; 3]| {
            let (xs, ys) = (b.l.ceil() as u32 + 1..b.r as u32 - 1, b.t.ceil() as u32 + 1..b.b as u32 - 1);
            ys.flat_map(|y| xs.clone().map(move |x| (x, y))).find(|&(x, y)| at(f, x, y).iter().zip(want).all(|(a, w)| a.abs_diff(w) < 40))
        };
        let before = first(&plain, bgr(red));
        assert!(before.is_some());
        assert_eq!(before, first(&filled, bgr(red.contrast())), "switching it does not move the letters");
    }

    #[test]
    fn every_markdown_style_shows_in_the_picture() {
        let picture = |source: &str| {
            let mut d = doc();
            d.markdown = true;
            let it = item(&mut d, Tool::Text, Kind::text((20.0, 40.0), source, 170.0), 22.0);
            let mut f = flat(200, 200, [0, 0, 0]);
            render(&mut f, (0, 0), &[it], false);
            f.bgra
        };
        let plain = picture("word");
        for source in ["**word**", "*word*", "~~word~~", "`word`", "# word", "## word", "### word", "- word"] {
            assert_ne!(picture(source), plain, "{source}");
        }
    }

}
