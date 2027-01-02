//! The export: the annotations drawn onto the captured pixels, on the CPU, at the capture's own pixel scale (the items are in device
//! pixels of the virtual screen, so a snip over a 150 % monitor is annotated in the pixels it is made of, not in logical ones).
//!
//! ORDER. The censors and background fills are applied FIRST, to the captured pixels (they hide what was captured; an arrow drawn over a censored area
//! stays visible, and the overlay draws its censor previews under the other items the same way). Then the other items go on in z-order,
//! with all the spotlights as one dim at the place of the lowest of them (two spotlights light two places, they do not dim twice).
//! Shapes are anti-aliased by tiny-skia; text is a coverage mask from GDI (`gdi_text`).

use tiny_skia::{FillRule, FilterQuality, LineCap, LineJoin, Paint, PathBuilder, Pixmap, PixmapPaint, Stroke, Transform};

use super::boxed::{Boxed, Inside};
use super::censor;
use super::gdi_text;
use super::line::{self, Drawn, Head, Pieces, Shape};
use super::shapes::Form;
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
            Kind::Piece { .. } => draw_piece(&mut pm, it, origin),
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
                        Kind::Piece { .. } => draw_piece(&mut seen, later, origin),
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
                        Kind::Boxed(b) => draw_box(&mut seen, &b.translate((-origin.0 as f32, -origin.1 as f32)), later.color, later.width),
                        _ => {}
                    }
                }
                lens(&mut pm, &seen, local(*at), it.width, it.color);
            }
            Kind::Erase(v) => stroke_points(&mut pm, v.iter().map(|p| local(*p)).collect(), it.width, &paint(it.color, 1.0, true)),
            Kind::Line(s) | Kind::Arrow(s) => {
                let s = s.translate((-origin.0 as f32, -origin.1 as f32));
                draw_line(&mut pm, &line::drawn(&s, it.width), it.width, &paint(it.color, 1.0, true));
                line_text(&mut pm, &s, it.color, it.width);
            }
            Kind::Boxed(b) => {
                let b = b.translate((-origin.0 as f32, -origin.1 as f32));
                if !b.as_picture() {
                    draw_box(&mut pm, &b, it.color, it.width);
                } else if let Some((picture, at)) = box_picture(&b, it.color, it.width) {
                    let faded = PixmapPaint { opacity: f32::from(b.look.opacity) / 100.0, ..Default::default() };
                    pm.draw_pixmap(at.0, at.1, picture.as_ref(), &faded, Transform::identity(), None);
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

/// Puts a polyline on the path.
fn push_points(pb: &mut PathBuilder, points: &[PtF], closed: bool) {
    for (i, p) in points.iter().enumerate() {
        if i == 0 { pb.move_to(p.0, p.1) } else { pb.line_to(p.0, p.1) }
    }
    if closed {
        pb.close();
    }
}

/// Where [`box_picture`] has its top-left, and its size: the rectangle with its stroke and a pixel for the soft edges.
pub fn box_place(b: &Boxed, width: f32) -> ((i32, i32), (u32, u32)) {
    // (a sharp corner's miter reaches further than half the stroke, and a turned one further still; a shape's sharp point up to
    // the miter limit, four half-widths)
    let around = b.extent(width).inflate(if b.form == Form::Rect { width + 2.0 } else { width * 2.0 + 2.0 });
    let at = (around.l.floor() as i32, around.t.floor() as i32);
    (at, ((around.r.ceil() as i32 - at.0).max(1) as u32, (around.b.ceil() as i32 - at.1).max(1) as u32))
}

/// A rectangle as one picture on nothing, at full strength (premultiplied R G B A), and where its top-left goes. The file draws it
/// over the picture, the screen shows it as one (see [`Boxed::as_picture`]), so the two are the same pixels.
pub fn box_picture(b: &Boxed, color: Color, width: f32) -> Option<(Pixmap, (i32, i32))> {
    let (at, size) = box_place(b, width);
    let b = b.translate((-at.0 as f32, -at.1 as f32));
    let mut pm = box_ground(&b, color, width, size)?;
    box_text(&mut pm, &b, color, width);
    Some((pm, at))
}

/// That picture without the text, for a rectangle whose place is already the picture's. The screen keeps it while one types: a
/// pattern across a whole monitor takes a tenth of a second.
pub fn box_ground(b: &Boxed, color: Color, width: f32, size: (u32, u32)) -> Option<Pixmap> {
    let mut pm = Pixmap::new(size.0, size.1)?;
    draw_ground(&mut pm, b, color, width);
    Some(pm)
}

/// A rectangle, its pattern under its border, its text over both.
fn draw_box(pm: &mut Pixmap, b: &Boxed, color: Color, width: f32) {
    draw_ground(pm, b, color, width);
    box_text(pm, b, color, width);
}

fn draw_ground(pm: &mut Pixmap, b: &Boxed, color: Color, width: f32) {
    // (as it always was: the plain one's pixels must not change)
    if b.is_plain() {
        let rect = tiny_skia::Rect::from_ltrb(b.r.l, b.r.t, b.r.r, b.r.b);
        let (path, join) = match b.form {
            Form::Ellipse => (rect.and_then(PathBuilder::from_oval), LineJoin::Round),
            _ => (rect.map(PathBuilder::from_rect), LineJoin::Miter),
        };
        if let Some(path) = path {
            pm.stroke_path(&path, &paint(color, 1.0, true), &stroke(width, LineCap::Butt, join), Transform::identity(), None);
        }
        return;
    }
    let mut draw = |p: &Paint, add: &dyn Fn(&mut PathBuilder), edge: Option<Stroke>| {
        let mut pb = PathBuilder::new();
        add(&mut pb);
        let Some(path) = pb.finish() else { return };
        match edge {
            Some(edge) => pm.stroke_path(&path, p, &edge, Transform::identity(), None),
            None => pm.fill_path(&path, p, FillRule::Winding, Transform::identity(), None),
        }
    };
    if let Some((rings, ground)) = b.ground_area() {
        draw(&paint(ground, 1.0, true), &|pb| rings.iter().for_each(|r| push_points(pb, r, true)), None);
    }
    let fill = paint(b.look.paint.unwrap_or(color), 1.0, true);
    match b.inside(width) {
        Some(Inside::Area(rings)) => draw(&fill, &|pb| rings.iter().for_each(|r| push_points(pb, r, true)), None),
        Some(Inside::Lines { lines, width }) => draw(&fill, &|pb| lines.iter().for_each(|l| push_points(pb, l, false)), Some(stroke(width, LineCap::Round, LineJoin::Round))),
        Some(Inside::Dots { at, r }) => draw(&fill, &|pb| at.iter().for_each(|c| pb.push_circle(c.0, c.1, r)), None),
        None => {}
    }
    let ink = paint(color, 1.0, true);
    match b.border(width) {
        Pieces::Solid | Pieces::Cut(_) => {
            // (a shape's corners are sharp: dots on its joins, as lines have them, would blunt an arrow's point)
            let join = if b.radius() > 0.0 || b.form == Form::Ellipse { LineJoin::Round } else { LineJoin::Miter };
            let (rings, lines) = b.edges();
            draw(&ink, &|pb| {
                rings.iter().for_each(|r| push_points(pb, r, true));
                lines.iter().for_each(|l| push_points(pb, l, false));
            }, Some(stroke(width, LineCap::Butt, join)));
        }
        Pieces::Dashes(v) => draw(&ink, &|pb| v.iter().for_each(|dash| push_points(pb, dash, false)), Some(stroke(width, LineCap::Butt, LineJoin::Round))),
        Pieces::Dots(v) => draw(&ink, &|pb| v.iter().for_each(|c| pb.push_circle(c.0, c.1, width / 2.0)), None),
    }
}

/// A rectangle's text, over its border. Upright and with nothing behind it to stand out from, it is drawn as a text item's is. Else
/// it is rendered upright on nothing, with its edge, and that is laid on turned.
pub fn box_text(pm: &mut Pixmap, b: &Boxed, color: Color, width: f32) {
    if !b.has_text() {
        return;
    }
    let (at, ink) = (b.text_origin(width), b.ink(color));
    if b.angle == 0.0 && !b.edged() {
        draw_text(pm, &b.layout, at, ink);
        return;
    }
    let edge = if b.edged() { (b.em / 8.0).round().max(1.0) as i32 } else { 0 };
    set_text(pm, &b.layout, at, ink, b.em, edge, b.angle, b.middle());
}

/// Where [`line_picture`] has its top-left, and its size.
pub fn line_place(s: &Shape, width: f32) -> ((i32, i32), (u32, u32)) {
    // (room for the edge, and for letters that lean or hang out)
    let around = s.place_label(width).around(s.label.edge() + s.label.em * 0.5 + 2.0);
    let at = (around.l.floor() as i32, around.t.floor() as i32);
    (at, ((around.r.ceil() as i32 - at.0).max(1) as u32, (around.b.ceil() as i32 - at.1).max(1) as u32))
}

/// A line's text as one picture on nothing (premultiplied R G B A), and where its top-left goes. The screen shows it, and it is
/// made as the file's letters are, so the two are the same pixels.
pub fn line_picture(s: &Shape, color: Color, width: f32) -> Option<(Pixmap, (i32, i32))> {
    let (at, size) = line_place(s, width);
    let mut pm = Pixmap::new(size.0, size.1)?;
    line_text(&mut pm, &s.translate((-at.0 as f32, -at.1 as f32)), color, width);
    Some((pm, at))
}

/// A line's text, with its contrasting edge: a screenshot can be any colour under it.
fn line_text(pm: &mut Pixmap, s: &Shape, color: Color, width: f32) {
    if !s.label.has_text() {
        return;
    }
    let at = s.place_label(width);
    set_text(pm, &s.label.layout, at.origin(), color, s.label.em, s.label.edge() as i32, at.angle, at.centre);
}

/// Letters rendered upright on nothing, with an edge `edge` wide, and laid on with their box's top-left at `at`, then turned by
/// `angle` around `middle`.
#[allow(clippy::too_many_arguments)]
fn set_text(pm: &mut Pixmap, layout: &Layout, at: PtF, ink: Color, em: f32, edge: i32, angle: f32, middle: PtF) {
    // (room for the edge, and for letters that lean or hang out; bilinear sampling then finds nothing at the rim)
    let pad = edge + (em * 0.5).ceil() as i32 + 2;
    let size = |v: f32| (v.ceil() as i32 + 2 * pad).clamp(1, 16_384) as u32;
    // (only as wide as the letters: the layout is as wide as the box, and this runs on every key)
    let runs = || layout.rows.iter().flat_map(|r| &r.runs).filter(|r| !r.text.trim().is_empty());
    let (left, right) = runs().fold((f32::MAX, 0.0f32), |(l, r), run| (l.min(run.x), r.max(run.x + run.width())));
    let left = left.min(right).floor();
    let mut layout = layout.clone();
    layout.rows.iter_mut().flat_map(|r| &mut r.runs).for_each(|r| r.x -= left);
    layout.width = right - left;
    let Some(mut text) = Pixmap::new(size(layout.width), size(layout.height)) else { return };
    let inside = (pad as f32, pad as f32);
    if edge > 0
        && let Some(mask) = gdi_text::render(&layout)
    {
        let wide = widened(&mask, edge);
        blend_mask(&mut text, &wide, (pad - wide.left, pad - wide.up), ink.contrast());
    }
    draw_text(&mut text, &layout, inside, ink);
    let (x, y) = ((at.0 + left) as i32 - pad, at.1 as i32 - pad);
    let (turn, quality) = if angle == 0.0 { (Transform::identity(), FilterQuality::Nearest) } else { (Transform::from_rotate_at(angle.to_degrees(), middle.0, middle.1), FilterQuality::Bilinear) };
    pm.draw_pixmap(x, y, text.as_ref(), &PixmapPaint { quality, ..Default::default() }, turn, None);
}

/// The coverage grown by `r` pixels all round (the widest coverage within a disc).
fn widened(mask: &gdi_text::Mask, r: i32) -> gdi_text::Mask {
    let (w, h) = (mask.w as i32 + 2 * r, mask.h as i32 + 2 * r);
    let mut base = vec![0u8; (w * h) as usize];
    for y in 0..mask.h as i32 {
        let from = (y * mask.w as i32) as usize;
        let to = ((y + r) * w + r) as usize;
        base[to..to + mask.w as usize].copy_from_slice(&mask.a[from..from + mask.w as usize]);
    }
    // (row by row: `across[k]` is the widest coverage within k pixels to either side)
    let mut across = vec![base];
    for k in 1..=r {
        let mut next = across[k as usize - 1].clone();
        for y in 0..h {
            for x in 0..w {
                let at = |x: i32| if (0..w).contains(&x) { across[0][(y * w + x) as usize] } else { 0 };
                let i = (y * w + x) as usize;
                next[i] = next[i].max(at(x - k)).max(at(x + k));
            }
        }
        across.push(next);
    }
    let mut a = vec![0u8; (w * h) as usize];
    for dy in -r..=r {
        let reach = (((r * r - dy * dy) as f32).sqrt().round() as i32).min(r);
        let from = &across[reach as usize];
        for y in (-dy).max(0)..(h - dy).min(h) {
            for x in 0..w {
                let i = (y * w + x) as usize;
                a[i] = a[i].max(from[((y + dy) * w + x) as usize]);
            }
        }
    }
    gdi_text::Mask { w: w as u32, h: h as u32, a, left: mask.left + r, up: mask.up + r }
}

/// A line or an arrow: the stroke, then its ends over it.
fn draw_line(pm: &mut Pixmap, d: &Drawn, width: f32, p: &Paint) {
    let round = |w: f32| stroke(w, LineCap::Round, LineJoin::Round);
    let mut draw = |add: &dyn Fn(&mut PathBuilder), fill: bool, edge: Option<Stroke>| {
        let mut pb = PathBuilder::new();
        add(&mut pb);
        let Some(path) = pb.finish() else { return };
        if fill {
            pm.fill_path(&path, p, FillRule::Winding, Transform::identity(), None);
        }
        if let Some(edge) = edge {
            pm.stroke_path(&path, p, &edge, Transform::identity(), None);
        }
    };
    match &d.pieces {
        Pieces::Solid => draw(&|pb| push_points(pb, &d.shaft, false), false, Some(round(width))),
        Pieces::Cut(v) => draw(&|pb| v.iter().for_each(|part| push_points(pb, part, false)), false, Some(round(width))),
        Pieces::Dashes(v) => draw(&|pb| v.iter().for_each(|dash| push_points(pb, dash, false)), false, Some(stroke(width, LineCap::Butt, LineJoin::Round))),
        Pieces::Dots(v) => draw(&|pb| v.iter().for_each(|c| pb.push_circle(c.0, c.1, width / 2.0)), true, None),
    }
    for head in &d.heads {
        match head {
            // (a stroke of the same colour rounds the head's corners and keeps a thin one visible)
            Head::Filled(v) => draw(&|pb| push_points(pb, v, true), true, Some(round(line::rim(width)))),
            Head::Hollow(v) => draw(&|pb| push_points(pb, v, true), false, Some(round(line::thin(width)))),
            Head::Open(v) => draw(&|pb| push_points(pb, v, false), false, Some(round(width))),
            Head::Disc(c, r) => draw(&|pb| pb.push_circle(c.0, c.1, *r), true, None),
        }
    }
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
        blend_mask(pm, &mask, (at.0 as i32 - mask.left, at.1 as i32 - mask.up), ink);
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

/// A piece on the pixmap of the picture whose top-left is `origin`. Untouched, its pixels are copied as they are; else it is its
/// picture, faded as one.
fn draw_piece(pm: &mut Pixmap, it: &Item, origin: (i32, i32)) {
    let Kind::Piece { at, bitmap, look, .. } = &it.kind else { return };
    let at = ((at.0 - origin.0 as f32).round() as i32, (at.1 - origin.1 as f32).round() as i32);
    if it.kind.untouched() {
        blit(pm, bitmap, at);
    } else if let Some((picture, off)) = piece_picture(it) {
        let faded = PixmapPaint { opacity: f32::from(look.opacity) / 100.0, ..Default::default() };
        pm.draw_pixmap(at.0 + off.0, at.1 + off.1, picture.as_ref(), &faded, Transform::identity(), None);
    }
}

/// How dark a drop shadow is at its darkest, of 255.
const SHADOW_ALPHA: f32 = 100.0;

/// A piece at its shown size with its border and shadow, before its opacity, and where the picture's top-left lies from the piece's.
/// The screen and the file both show this one, so that they cannot differ.
pub fn piece_picture(it: &Item) -> Option<(Pixmap, (i32, i32))> {
    let Kind::Piece { at, size, shown, bitmap, look, .. } = &it.kind else { return None };
    let around = it.bounds().translate((-at.0, -at.1));
    let off = (around.l.floor() as i32, around.t.floor() as i32);
    let mut pm = Pixmap::new((around.r.ceil() as i32 - off.0).max(1) as u32, (around.b.ceil() as i32 - off.1).max(1) as u32)?;
    // the picture rectangle in the pixmap
    let picture = FRect { l: -off.0 as f32, t: -off.1 as f32, r: (size.0 as i32 - off.0) as f32, b: (size.1 as i32 - off.1) as f32 };
    let framed = if look.border.is_some() { picture.inflate(it.width) } else { picture };
    if let Some(unit) = look.shadow {
        shadow(&mut pm, framed.translate((model::SHADOW_OFF * unit, model::SHADOW_OFF * unit)), model::SHADOW_BLUR * unit);
    }
    if let Some(dash) = look.border {
        // (a rectangle's border, its inner edge on the picture's)
        let mut b = Boxed::new(picture.inflate(it.width / 2.0));
        b.look.dash = dash;
        draw_box(&mut pm, &b, it.color, it.width);
    }
    // (a captured picture's alpha is not to be trusted: every pixel of it is opaque)
    let rows = bitmap.bgra.chunks_exact(bitmap.w as usize * 4).skip(shown.y as usize).take(shown.h as usize);
    let cut = rows.flat_map(|row| row[shown.x as usize * 4..(shown.x + shown.w) as usize * 4].chunks_exact(4));
    let mut rgba: Vec<u8> = cut.flat_map(|p| [p[2], p[1], p[0], 255]).collect();
    if *size != (shown.w, shown.h) {
        // (a filter that widens with the reduction, so that small text stays readable)
        let full = image::RgbaImage::from_raw(shown.w, shown.h, rgba)?;
        rgba = image::imageops::resize(&full, size.0, size.1, image::imageops::FilterType::CatmullRom).into_raw();
    }
    let (pw, ph) = (pm.width() as i32, pm.height() as i32);
    let data = pm.data_mut();
    for y in 0..size.1 as i32 {
        for x in 0..size.0 as i32 {
            let (dx, dy) = (x - off.0, y - off.1);
            if dx < 0 || dy < 0 || dx >= pw || dy >= ph {
                continue;
            }
            let s = (y as usize * size.0 as usize + x as usize) * 4;
            let d = (dy as usize * pw as usize + dx as usize) * 4;
            data[d..d + 3].copy_from_slice(&rgba[s..s + 3]);
            data[d + 3] = 255;
        }
    }
    Some((pm, off))
}

/// A soft black rectangle on the empty pixmap: full inside `r`, fading out over `soft` pixels to each side of its edge.
fn shadow(pm: &mut Pixmap, r: FRect, soft: f32) {
    let ramp = |v: f32, lo: f32, hi: f32| {
        let t = ((v - lo + soft).min(hi + soft - v) / (2.0 * soft.max(0.5))).clamp(0.0, 1.0);
        t * t * (3.0 - 2.0 * t)
    };
    let w = pm.width() as usize;
    let across: Vec<f32> = (0..w).map(|x| ramp(x as f32 + 0.5, r.l, r.r)).collect();
    for (y, row) in pm.data_mut().chunks_exact_mut(w * 4).enumerate() {
        let down = ramp(y as f32 + 0.5, r.t, r.b);
        for (p, a) in row.chunks_exact_mut(4).zip(&across) {
            p[3] = (SHADOW_ALPHA * a * down).round() as u8;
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

/// The coverage mask laid over the pixmap in `c` with its top-left at `at`. (The pixels are premultiplied, so a plain mix does it,
/// on an opaque pixmap and on an empty one.)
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
            for (k, src) in [c.0, c.1, c.2, 255].into_iter().enumerate() {
                let dst = u32::from(data[i + k]);
                data[i + k] = ((dst * (255 - a) + u32::from(src) * a + 127) / 255) as u8;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::annot::model::PieceLook;
    use crate::annot::line::Dash;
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
        let it = item(&mut d, Tool::Rect, Kind::rect(FRect { l: 20.0, t: 20.0, r: 120.0, b: 100.0 }), 4.0);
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
        let it = item(&mut d, Tool::Rect, Kind::rect(FRect { l: -280.0, t: 70.0, r: -200.0, b: 150.0 }), 4.0);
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
        let it = d.new_item(Kind::line((10.0, 100.0), (190.0, 100.0)));
        assert_eq!(it.width, 8.0);
        let mut f = flat(200, 200, [0, 0, 0]);
        render(&mut f, (0, 0), &[it], false);
        let white_rows = (0..200).filter(|y| at(&f, 100, *y) == [255, 255, 255]).count();
        assert!((7..=9).contains(&white_rows), "{white_rows} rows of the line");
    }

    /// FNV-1a of the pixels: small, and the same with every version of Rust.
    fn checksum(f: &Frame) -> u64 {
        f.bgra.iter().fold(0xcbf2_9ce4_8422_2325, |h, b| (h ^ u64::from(*b)).wrapping_mul(0x0100_0000_01b3))
    }

    #[test]
    fn plain_lines_and_arrows_are_the_same_pixel_for_pixel_as_before_there_were_others() {
        // (long and slanted, level, short, and a click's length, on a snip left of and above the primary monitor)
        let ends = [((-290.5, -72.25), (-118.0, 61.75)), ((-280.0, 20.0), (-120.0, 20.0)), ((-200.0, -10.5), (-188.5, -2.0)), ((-150.0, -60.0), (-150.0, -57.0))];
        let mut sums = Vec::new();
        for width in crate::annot::model::STROKES {
            for tool in [Tool::Line, Tool::Arrow] {
                let mut d = Doc::new(Rect::new(-300, -80, -100, 80), Rect::new(-1000, -1000, 1000, 1000), 1.0, Color(229, 72, 77));
                let items: Vec<Item> = ends.iter().map(|(a, b)| item(&mut d, tool, if tool == Tool::Line { Kind::line(*a, *b) } else { Kind::arrow(*a, *b) }, width)).collect();
                let mut f = flat(200, 160, [240, 245, 250]);
                assert!(render(&mut f, (-300, -80), &items, false));
                sums.push(checksum(&f));
            }
        }
        let before: [u64; 6] = [8865848044600995046, 5428749196611842959, 8618003017692941675, 13219302637847963605, 13038110285384162314, 3966355024068258019];
        assert_eq!(sums, before);
    }

    #[test]
    fn lines_without_a_text_are_the_same_pixel_for_pixel_as_before_there_were_texts() {
        use crate::annot::line::{Dash, End, Look, Route, Shape};
        let mut sums = Vec::new();
        for (route, bends) in [(Route::Straight, vec![]), (Route::Straight, vec![(-200.0, -60.0)]), (Route::Elbow, vec![]), (Route::Curved, vec![]), (Route::Curved, vec![(-220.0, 40.0)])] {
            for (dash, start, end) in [(Dash::Solid, End::Circle, End::Triangle), (Dash::Dashed, End::Bar, End::OpenArrow), (Dash::Dotted, End::HollowDiamond, End::Diamond)] {
                let mut d = Doc::new(Rect::new(-300, -80, -100, 80), Rect::new(-1000, -1000, 1000, 1000), 1.0, Color(229, 72, 77));
                let shape = Shape { bends: bends.clone(), ..Shape::new((-285.5, -40.25), (-115.0, 55.75), Look { route, dash, start, end }) };
                let it = item(&mut d, Tool::Line, Kind::line(shape.a, shape.b), 4.0);
                let it = Item { kind: Kind::Line(shape), ..it };
                let mut f = flat(200, 160, [240, 245, 250]);
                assert!(render(&mut f, (-300, -80), &[it], false));
                sums.push(checksum(&f));
            }
        }
        let before: [u64; 15] = [11197542680302873769, 15984480045884929162, 17261140069933355822, 9398695993214233726, 4604216200397057406, 14640403684045259540, 17847020596010291387, 524184489348917170, 13183569171571156607, 8796517497840293098, 18430279833348309714, 4667386412315343166, 18128457411560214938, 10251541425784414542, 6095391854454883758];
        assert_eq!(sums, before);
    }

    #[test]
    fn plain_rectangles_are_the_same_pixel_for_pixel_as_before_there_were_other_looks() {
        // large, small and thin, between pixels, on a picture with detail and a snip left of and above the primary monitor
        let rects = [(-290.5, -72.25, -118.0, 61.75), (-200.0, -10.5, -188.5, -2.0), (-180.0, 30.0, -110.25, 33.5)];
        let mut sums = Vec::new();
        for width in crate::annot::model::STROKES {
            let mut d = Doc::new(Rect::new(-300, -80, -100, 80), Rect::new(-1000, -1000, 1000, 1000), 1.0, Color(229, 72, 77));
            let items: Vec<Item> = rects.iter().map(|&(l, t, r, b)| item(&mut d, Tool::Rect, Kind::rect(FRect { l, t, r, b }), width)).collect();
            let mut f = flat(200, 160, [240, 245, 250]);
            for (i, p) in f.bgra.chunks_exact_mut(4).enumerate() {
                p[0] = (i % 251) as u8;
            }
            assert!(render(&mut f, (-300, -80), &items, false));
            sums.push(checksum(&f));
        }
        let before: [u64; 3] = [12075523837071011320, 13873655212640737079, 1397777816149446966];
        assert_eq!(sums, before);
    }

    #[test]
    fn an_untouched_piece_is_the_same_pixel_for_pixel_as_before_there_were_looks() {
        let pixels: Vec<u8> = (0..40 * 30 * 4).map(|i| (i % 251) as u8).collect();
        let mut d = doc();
        let it = item(&mut d, Tool::Area, Kind::piece((20.0, 30.0), model::Bitmap::new(40, 30, pixels)), 4.0);
        let mut f = flat(100, 100, [10, 20, 30]);
        assert!(render(&mut f, (0, 0), &[it], false));
        assert_eq!(checksum(&f), 14621701538285384430);
    }

    /// A white piece 40 x 30 whose alpha is all zero, as a capture may give it, shown `size` large at (50, 50).
    fn formatted(size: (u32, u32), look: PieceLook) -> Item {
        let pixels: Vec<u8> = [255, 255, 255, 0].repeat(40 * 30);
        let mut d = doc();
        d.color = Color(255, 0, 0);
        let mut it = item(&mut d, Tool::Area, Kind::piece((50.0, 50.0), model::Bitmap::new(40, 30, pixels)), 4.0);
        let Kind::Piece { size: s, look: l, .. } = &mut it.kind else { unreachable!() };
        (*s, *l) = (size, look);
        it
    }

    fn shown(it: Item) -> Frame {
        let mut f = flat(200, 200, [100, 100, 100]);
        assert!(render(&mut f, (0, 0), &[it], false));
        f
    }

    #[test]
    fn a_resized_piece_is_drawn_at_its_shown_size_and_opaque() {
        let f = shown(formatted((20, 15), PieceLook::default()));
        assert_eq!((at(&f, 50, 50), at(&f, 69, 64)), ([255, 255, 255], [255, 255, 255]));
        assert_eq!((at(&f, 70, 60), at(&f, 60, 65)), ([100, 100, 100], [100, 100, 100]));
        let f = shown(formatted((80, 60), PieceLook::default()));
        assert_eq!(at(&f, 129, 109), [255, 255, 255]);
    }

    #[test]
    fn a_cropped_piece_shows_its_part_alone_resized_and_framed_too() {
        // 40 x 30, red on the left half and white on the right
        let pixels: Vec<u8> = (0..30).flat_map(|_| (0..40).flat_map(|x| if x < 20 { [0, 0, 255, 0] } else { [255, 255, 255, 0] })).collect();
        for (size, look) in [((20, 30), PieceLook::default()), ((40, 60), PieceLook { border: Some(Dash::Solid), ..PieceLook::default() })] {
            let mut d = doc();
            let mut it = item(&mut d, Tool::Area, Kind::piece((50.0, 50.0), model::Bitmap::new(40, 30, pixels.clone())), 4.0);
            let Kind::Piece { size: s, shown, look: l, .. } = &mut it.kind else { unreachable!() };
            (*s, shown.x, shown.w, *l) = (size, 20, 20, look);
            let f = self::shown(it);
            let (r, b) = (50 + size.0, 50 + size.1);
            for (x, y) in [(50, 50), (r - 1, b - 1)] {
                assert_eq!(at(&f, x, y), [255, 255, 255], "{size:?}: ({x}, {y})");
            }
            assert_eq!(at(&f, r + 8, 55), [100, 100, 100], "{size:?}");
        }
    }

    #[test]
    fn a_border_lies_around_the_picture_and_covers_none_of_it() {
        for dash in [Dash::Solid, Dash::Dashed, Dash::Dotted] {
            let f = shown(formatted((40, 30), PieceLook { border: Some(dash), ..PieceLook::default() }));
            for (x, y) in (50..80).flat_map(|y| (50..90).map(move |x| (x, y))) {
                assert_eq!(at(&f, x, y), [255, 255, 255], "{dash:?}: ({x}, {y})");
            }
            let red = (46..94).filter(|x| at(&f, *x, 47) == [0, 0, 255]).count();
            assert!(red > 8, "{dash:?}: {red}");
            assert_eq!(at(&f, 60, 44), [100, 100, 100], "no wider than its width");
        }
        let f = shown(formatted((40, 30), PieceLook { border: Some(Dash::Solid), ..PieceLook::default() }));
        assert_eq!((at(&f, 46, 60), at(&f, 93, 60), at(&f, 60, 46), at(&f, 60, 83)), ([0, 0, 255], [0, 0, 255], [0, 0, 255], [0, 0, 255]));
    }

    #[test]
    fn a_shadow_darkens_below_and_to_the_right_only() {
        let f = shown(formatted((40, 30), PieceLook { shadow: Some(1.0), ..PieceLook::default() }));
        assert!(at(&f, 92, 70)[0] < 90, "right: {:?}", at(&f, 92, 70));
        assert!(at(&f, 70, 82)[0] < 90, "below: {:?}", at(&f, 70, 82));
        assert_eq!((at(&f, 47, 60), at(&f, 70, 47)), ([100, 100, 100], [100, 100, 100]));
        assert_eq!(at(&f, 60, 60), [255, 255, 255]);
    }

    #[test]
    fn half_opacity_lets_the_background_through_picture_and_border_alike() {
        let f = shown(formatted((40, 30), PieceLook { border: Some(Dash::Solid), shadow: Some(1.0), opacity: 50 }));
        let near = |p: [u8; 3], want: [u8; 3]| p.iter().zip(want).all(|(a, b)| a.abs_diff(b) <= 2);
        assert!(near(at(&f, 60, 60), [178, 178, 178]), "{:?}", at(&f, 60, 60));
        assert!(near(at(&f, 60, 47), [50, 50, 178]), "{:?}", at(&f, 60, 47));
    }

    #[test]
    fn plain_ellipses_are_the_same_pixel_for_pixel_as_before_there_were_other_looks() {
        // large, small and thin, between pixels, on a picture with detail and a snip left of and above the primary monitor
        let ovals = [(-290.5, -72.25, -118.0, 61.75), (-200.0, -10.5, -188.5, -2.0), (-180.0, 30.0, -110.25, 33.5)];
        let mut sums = Vec::new();
        for width in crate::annot::model::STROKES {
            let mut d = Doc::new(Rect::new(-300, -80, -100, 80), Rect::new(-1000, -1000, 1000, 1000), 1.0, Color(229, 72, 77));
            let items: Vec<Item> = ovals.iter().map(|&(l, t, r, b)| item(&mut d, Tool::Ellipse, Kind::ellipse(FRect { l, t, r, b }), width)).collect();
            let mut f = flat(200, 160, [240, 245, 250]);
            for (i, p) in f.bgra.chunks_exact_mut(4).enumerate() {
                p[0] = (i % 251) as u8;
            }
            assert!(render(&mut f, (-300, -80), &items, false));
            sums.push(checksum(&f));
        }
        let before: [u64; 3] = [11327920945783666539, 8729338666473969939, 6346194816364402696];
        assert_eq!(sums, before);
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
        let line = item(&mut d, Tool::Line, Kind::line((50.0, 100.0), (150.0, 100.0)), 6.0);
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
        let arrow = item(&mut d, Tool::Arrow, Kind::arrow((20.0, 100.0), (160.0, 100.0)), 5.0);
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
                    0 => Kind::arrow(a, b),
                    1 => Kind::line(a, b),
                    2 => Kind::rect(r),
                    3 => Kind::ellipse(r),
                    4 => Kind::text(a, "ab", 1000.0),
                    5 => Kind::Pencil(vec![a, b, c]),
                    6 => Kind::Marker(vec![a, b, c]),
                    7 | 8 => Kind::number(a, plain.next_number(), None),
                    9 => Kind::Censor { r: small, mode: [CensorMode::Solid, CensorMode::Pixelate, CensorMode::Blur][pick(modes) as usize] },
                    10 => Kind::piece(a, model::Bitmap::new(20, 20, pixels)),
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

    #[test]
    fn the_picture_shows_through_a_hollow_end_and_between_dashes() {
        use crate::annot::line::{Choice, Dash, Drawn, End, Pieces, Route};
        let mut d = doc();
        // (the middle and the large size, at 100 % and at 150 %)
        for w in [4.0, 7.0, 6.0, 10.5] {
            let mut line_with = |choices: &[Choice]| {
                let mut it = item(&mut d, Tool::Line, Kind::line((20.0, 40.0), (180.0, 150.0)), w);
                let Kind::Line(s) = &mut it.kind else { panic!() };
                s.look = choices.iter().fold(s.look, |l, c| l.with(*c));
                let drawn: Drawn = line::drawn(s, w);
                let mut f = flat(200, 200, [10, 20, 30]);
                render(&mut f, (0, 0), &[it], false);
                (f, drawn)
            };
            let (f, _) = line_with(&[Choice::Route(Route::Elbow), Choice::End(End::Triangle)]);
            // (its tip at 180, 150)
            let back = 180.0 - (w * 3.4 + 8.0);
            assert!(((back + w) as u32..165).all(|x| at(&f, x, 150) == [10, 20, 30]), "nothing inside it at {w}");
            assert_eq!(at(&f, back as u32, 150), [0, 0, 255], "its back");
            assert_eq!(at(&f, 120, 150), [0, 0, 255], "the line up to it");
            let (f, drawn) = line_with(&[Choice::Route(Route::Elbow), Choice::Dash(Dash::Dashed), Choice::End(End::Arrow)]);
            let Pieces::Dashes(v) = &drawn.pieces else { panic!() };
            for w in v.windows(2) {
                let (a, b) = (w[0][w[0].len() - 1], w[1][0]);
                let on = w[0][0];
                assert_eq!(at(&f, ((on.0 + w[0][1].0) / 2.0) as u32, ((on.1 + w[0][1].1) / 2.0) as u32), [0, 0, 255], "a dash at {on:?}");
                // (a gap around a corner has its middle elsewhere)
                if a.0 == b.0 || a.1 == b.1 {
                    assert_eq!(at(&f, ((a.0 + b.0) / 2.0) as u32, ((a.1 + b.1) / 2.0) as u32), [10, 20, 30], "a gap at {a:?}");
                }
            }
            assert_eq!(at(&f, 170, 150), [0, 0, 255], "the head is solid");
        }
    }

    /// A 200 x 200 white picture with one red rectangle (20, 20)-(180, 120) of width 6 in the look `with` makes.
    fn boxed_picture(with: impl FnOnce(&mut Boxed)) -> Frame {
        let mut d = doc();
        let mut it = item(&mut d, Tool::Rect, Kind::rect(FRect { l: 20.0, t: 20.0, r: 180.0, b: 120.0 }), 6.0);
        if let Kind::Boxed(b) = &mut it.kind {
            with(b);
        }
        let mut f = flat(200, 200, [255, 255, 255]);
        assert!(render(&mut f, (0, 0), &[it], false));
        f
    }

    const RED: [u8; 3] = [0, 0, 255];
    const WHITE: [u8; 3] = [255, 255, 255];

    #[test]
    fn rounded_dashed_and_dotted_borders_show_in_the_file() {
        let round = boxed_picture(|b| b.look.radius = 30.0);
        assert_eq!(at(&round, 100, 20), RED, "the top");
        assert_eq!(at(&round, 20, 20), WHITE, "no corner");
        assert_eq!(at(&round, 29, 29), RED, "the curve: 30 - 30 / sqrt 2 in from both sides");
        for dash in [line::Dash::Dashed, line::Dash::Dotted] {
            let f = boxed_picture(|b| b.look.dash = dash);
            let red = (21..180).filter(|x| at(&f, *x, 20) == RED).count();
            assert!((30..130).contains(&red), "{dash:?}: gaps in the top side, {red} red");
        }
    }

    #[test]
    fn patterns_are_drawn_inside_in_their_own_colour_under_the_border() {
        use crate::annot::boxed::Pattern;
        let green = Color(0, 128, 0);
        for pattern in Pattern::ALL {
            let f = boxed_picture(|b| (b.look.pattern, b.look.paint) = (Some(pattern), Some(green)));
            let inside = (24..176).flat_map(|x| (24..116).map(move |y| (x, y))).filter(|&(x, y)| at(&f, x, y) != WHITE).count();
            let all = 152 * 92;
            assert!(inside > 100, "{pattern:?}: {inside}");
            assert_eq!(inside == all, pattern == Pattern::Solid, "{pattern:?}: the picture shows between");
            assert_eq!(at(&f, 100, 20), RED, "{pattern:?}: the border");
            let outside = (0..200).flat_map(|x| (0..200).map(move |y| (x, y))).filter(|&(x, y)| !(17..183).contains(&x) || !(17..123).contains(&y)).all(|(x, y)| at(&f, x, y) == WHITE);
            assert!(outside, "{pattern:?}");
        }
        let f = boxed_picture(|b| b.look.pattern = Some(Pattern::Solid));
        assert_eq!(at(&f, 100, 70), RED, "the border's colour without another");
    }

    #[test]
    fn a_glass_does_not_show_what_a_solid_rectangle_hides_also_one_drawn_after_it() {
        use crate::annot::boxed::Pattern;
        let mut d = doc();
        // black writing under the glass's middle
        let mut f = flat(200, 200, [255, 255, 255]);
        for x in 96..104 {
            let i = (100 * 200 + x) * 4;
            f.bgra[i..i + 3].copy_from_slice(&[0, 0, 0]);
        }
        let glass = item(&mut d, Tool::Lens, Kind::Lens { at: (100.0, 100.0) }, 40.0);
        let mut over = item(&mut d, Tool::Rect, Kind::rect(FRect { l: 90.0, t: 90.0, r: 110.0, b: 110.0 }), 4.0);
        over.color = Color(0, 128, 0);
        if let Kind::Boxed(b) = &mut over.kind {
            b.look.pattern = Some(Pattern::Solid);
        }
        assert!(render(&mut f, (0, 0), &[glass, over], false));
        // (beside the rectangle, inside the glass: what the glass saw there is the rectangle)
        assert_eq!(at(&f, 85, 100), [0, 128, 0]);
        assert!((64..136).all(|x| at(&f, x, 100) != [0, 0, 0]), "none of the writing");
    }

    #[test]
    fn a_see_through_rectangle_fades_as_one() {
        use crate::annot::boxed::Pattern;
        let half = boxed_picture(|b| (b.look.pattern, b.look.opacity) = (Some(Pattern::Solid), 50));
        let inside = at(&half, 100, 70);
        assert!(inside[0].abs_diff(128) <= 2 && inside[2] == 255, "the picture shows through: {inside:?}");
        assert_eq!(at(&half, 100, 22), inside, "the border over the fill is no darker");
        assert_eq!(at(&half, 100, 10), WHITE);
        // turned, it is still where the opaque one is
        let turned = |opacity| boxed_picture(|b| (b.angle, b.look.opacity) = (0.4, opacity));
        let (full, faded) = (turned(100), turned(50));
        let touched = |f: &Frame| (0..200 * 200).filter(|i| at(f, i % 200, i / 200) != WHITE).collect::<Vec<_>>();
        assert_eq!(touched(&full), touched(&faded));
    }

    #[test]
    fn a_glass_sees_through_a_see_through_solid_rectangle() {
        use crate::annot::boxed::Pattern;
        let mut d = doc();
        let mut f = flat(200, 200, [0, 0, 0]);
        let glass = item(&mut d, Tool::Lens, Kind::Lens { at: (100.0, 100.0) }, 40.0);
        let mut over = item(&mut d, Tool::Rect, Kind::rect(FRect { l: 90.0, t: 90.0, r: 110.0, b: 110.0 }), 4.0);
        if let Kind::Boxed(b) = &mut over.kind {
            (b.look.pattern, b.look.opacity) = (Some(Pattern::Solid), 50);
        }
        render(&mut f, (0, 0), &[glass, over], false);
        assert_eq!(at(&f, 75, 100), [0, 0, 0]);
    }

    fn with_text(b: &mut Boxed, em: f32, text: &str) {
        (b.em, b.text) = (em, text.to_string());
        let mut it = Item { id: 9, kind: Kind::Boxed(b.clone()), color: Color(255, 0, 0), width: 6.0 };
        it.relayout(false);
        if let Kind::Boxed(laid) = it.kind {
            *b = laid;
        }
    }

    fn count(f: &Frame, want: [u8; 3]) -> usize {
        (24..116).flat_map(|y| (24..176).map(move |x| (x, y))).filter(|&(x, y)| at(f, x, y) == want).count()
    }

    #[test]
    fn a_rectangles_text_is_white_on_a_solid_fill_of_its_own_colour() {
        use crate::annot::boxed::Pattern;
        let plain = boxed_picture(|b| with_text(b, 32.0, "HIH"));
        assert!(count(&plain, RED) > 60, "letters in the border's colour");
        let solid = boxed_picture(|b| {
            b.look.pattern = Some(Pattern::Solid);
            with_text(b, 32.0, "HIH");
        });
        assert!(count(&solid, WHITE) > 60, "white letters");
        let other = boxed_picture(|b| {
            (b.look.pattern, b.look.paint) = (Some(Pattern::Solid), Some(Color(0, 0, 0)));
            with_text(b, 32.0, "HIH");
        });
        assert!(count(&other, RED) > 60);
    }

    #[test]
    fn over_an_open_pattern_the_letters_have_an_edge_and_a_turned_text_turns() {
        use crate::annot::boxed::Pattern;
        let green = Color(0, 128, 0);
        let hatched = boxed_picture(|b| {
            (b.look.pattern, b.look.paint) = (Some(Pattern::Hachure), Some(green));
            with_text(b, 44.0, "HIH");
        });
        // (red is a dark colour here: its edge is white, which the picture has nowhere else inside but between the lines)
        let bare = boxed_picture(|b| (b.look.pattern, b.look.paint) = (Some(Pattern::Hachure), Some(green)));
        assert!(count(&hatched, RED) > 100 && count(&hatched, WHITE) != count(&bare, WHITE));
        let letters = |angle: f32| {
            let f = boxed_picture(|b| {
                b.angle = angle;
                with_text(b, 32.0, "HHHH");
            });
            // (the ink away from the middle along x, and along y)
            let reds: Vec<(f32, f32)> = (40..100).flat_map(|y| (60..140).map(move |x| (x, y))).filter(|&(x, y)| at(&f, x, y) == RED).map(|(x, y)| (x as f32 - 100.0, y as f32 - 70.0)).collect();
            let spread = |v: Vec<f32>| v.iter().fold(0.0f32, |a, x| a.max(x.abs()));
            (spread(reds.iter().map(|p| p.0).collect()), spread(reds.iter().map(|p| p.1).collect()))
        };
        let (flat, upright) = (letters(0.0), letters(std::f32::consts::FRAC_PI_2));
        assert!(flat.0 > 30.0 && flat.1 < 15.0, "{flat:?}");
        assert!(upright.0 < 15.0 && upright.1 > 25.0, "{upright:?}");
    }

    #[test]
    fn a_see_through_rectangle_fades_its_text_too() {
        let faded = boxed_picture(|b| {
            b.look.opacity = 50;
            with_text(b, 32.0, "HIH");
        });
        assert_eq!(count(&faded, RED), 0);
        assert!((24..116).any(|y| (24..176).any(|x| at(&faded, x, y)[0].abs_diff(128) <= 2)), "half red letters");
    }

    #[test]
    fn every_font_shows_differently() {
        use crate::annot::text_layout::TextFont;
        let pictures: Vec<Frame> = TextFont::ALL
            .iter()
            .map(|f| {
                boxed_picture(|b| {
                    b.look.font = *f;
                    with_text(b, 32.0, "Rag 10");
                })
            })
            .collect();
        for (i, a) in pictures.iter().enumerate() {
            assert!(count(a, RED) > 40);
            assert!(pictures[i + 1..].iter().all(|b| a.bgra != b.bgra), "{i}");
        }
    }

    /// A 200 x 200 white picture with one red drawing of `kind` (width 6) in the look `with` makes, its text laid out.
    fn shaped_picture(tool: Tool, kind: Kind, with: impl FnOnce(&mut Boxed)) -> Frame {
        let mut d = doc();
        let mut it = item(&mut d, tool, kind, 6.0);
        if let Kind::Boxed(b) = &mut it.kind {
            with(b);
        }
        it.relayout(false);
        let mut f = flat(200, 200, [255, 255, 255]);
        assert!(render(&mut f, (0, 0), &[it], false));
        f
    }

    fn shape(id: &str, r: FRect) -> Kind {
        Kind::shape(r, crate::annot::shapes::entry_named(id).unwrap(), 1.0)
    }

    const BLUE: [u8; 3] = [255, 0, 0];
    const YELLOW: [u8; 3] = [0, 255, 255];

    #[test]
    fn a_background_colour_lies_evenly_under_the_pattern_and_alone() {
        use crate::annot::boxed::Pattern;
        let r = FRect { l: 20.0, t: 20.0, r: 180.0, b: 120.0 };
        let picture = |pattern| {
            shaped_picture(Tool::Rect, Kind::rect(r), |b| {
                (b.look.pattern, b.look.paint, b.look.ground) = (pattern, Some(Color(0, 0, 255)), Some(Color(255, 255, 0)));
            })
        };
        let inside = |f: &Frame| {
            (30..110).flat_map(|y| (30..170).map(move |x| (x, y))).map(|(x, y)| at(f, x, y)).collect::<Vec<_>>()
        };
        let hachured = inside(&picture(Some(Pattern::Hachure)));
        assert!(hachured.contains(&BLUE) && hachured.contains(&YELLOW) && !hachured.contains(&WHITE), "nothing of the picture between");
        assert!(inside(&picture(None)).iter().all(|p| *p == YELLOW), "alone");
        assert!(inside(&picture(Some(Pattern::Solid))).iter().all(|p| *p == BLUE), "a solid fill over it");
        let f = picture(None);
        assert_eq!((at(&f, 20, 60), at(&f, 10, 60)), (RED, WHITE), "the border stays, nothing outside");
    }

    #[test]
    fn nothing_of_a_pattern_or_background_lies_outside_a_notched_outline_or_in_a_frames_hole() {
        use crate::annot::boxed::{Pattern, edge_distance, winding};
        let r = FRect { l: 20.0, t: 20.0, r: 180.0, b: 180.0 };
        for id in ["lshape", "cross", "frame", "chevron", "rightarrow"] {
            let Kind::Boxed(b) = shape(id, r) else { panic!() };
            let rings = b.geometry().rings;
            // (the border alone, whose sharp points reach past their corners)
            let bare = shaped_picture(Tool::Shape, shape(id, r), |_| {});
            for pattern in Pattern::ALL {
                let f = shaped_picture(Tool::Shape, shape(id, r), |b| {
                    (b.look.pattern, b.look.paint) = (Some(pattern), Some(Color(0, 0, 255)));
                });
                let mut seen = 0;
                for (x, y) in (0..200).flat_map(|y| (0..200).map(move |x| (x, y))) {
                    let p = (x as f32 + 0.5, y as f32 + 0.5);
                    // (clear of the border, which is 6 wide, and of the soft edges)
                    let off = edge_distance(&rings, p);
                    if off > 4.5 && winding(&rings, p) == 0 {
                        assert_eq!(at(&f, x, y), at(&bare, x, y), "{id} {pattern:?}: {x},{y} is outside");
                    } else if off > 4.5 && at(&f, x, y) != WHITE {
                        seen += 1;
                    }
                }
                assert!(seen > 20, "{id} {pattern:?} shows something: {seen}");
            }
        }
    }

    #[test]
    fn a_shape_is_drawn_with_sharp_points_and_inner_lines() {
        let f = shaped_picture(Tool::Shape, shape("triangle", FRect { l: 40.0, t: 40.0, r: 160.0, b: 160.0 }), |_| {});
        // the miter reaches above the corner, a round join would not
        assert_eq!(at(&f, 100, 37), RED, "a sharp point");
        assert_eq!(at(&f, 100, 120), WHITE);
        let f = shaped_picture(Tool::Shape, shape("cube", FRect { l: 40.0, t: 40.0, r: 160.0, b: 160.0 }), |_| {});
        assert_eq!((at(&f, 80, 70), at(&f, 130, 120)), (RED, RED), "the edges inside it");
        assert_eq!(at(&f, 80, 120), WHITE);
    }

    #[test]
    fn a_dashed_hachured_turned_ellipse_shows_its_text() {
        use crate::annot::boxed::Pattern;
        use crate::annot::line::Dash;
        let r = FRect { l: 40.0, t: 60.0, r: 160.0, b: 140.0 };
        let plain = shaped_picture(Tool::Ellipse, Kind::ellipse(r), |_| {});
        let dressed = shaped_picture(Tool::Ellipse, Kind::ellipse(r), |b| {
            (b.look.dash, b.look.pattern, b.angle) = (Dash::Dashed, Some(Pattern::Hachure), std::f32::consts::FRAC_PI_2);
        });
        // a quarter turn: as high as it was wide
        assert_eq!((at(&plain, 100, 42), at(&plain, 100, 100)), (WHITE, WHITE));
        assert!((38..46).any(|y| at(&dressed, 100, y) != WHITE), "turned on its end");
        let text = shaped_picture(Tool::Ellipse, Kind::ellipse(r), |b| b.text = "Hello".into());
        assert_ne!(text.bgra, plain.bgra);
    }

    #[test]
    fn the_text_of_a_left_arrow_is_not_mirrored() {
        // the two text boxes are mirror images; the letters in them are the same letters
        let r = FRect { l: 20.0, t: 20.0, r: 180.0, b: 180.0 };
        let ink = |id: &str| {
            let with = shaped_picture(Tool::Shape, shape(id, r), |b| b.text = "F7".into());
            let without = shaped_picture(Tool::Shape, shape(id, r), |_| {});
            let changed: Vec<(u32, u32)> = (0..200).flat_map(|y| (0..200).map(move |x| (x, y))).filter(|&(x, y)| at(&with, x, y) != at(&without, x, y)).collect();
            let (x0, y0) = (changed.iter().map(|p| p.0).min().unwrap(), changed.iter().map(|p| p.1).min().unwrap());
            changed.into_iter().map(|(x, y)| (x - x0, y - y0)).collect::<Vec<_>>()
        };
        assert_eq!(ink("leftarrow"), ink("rightarrow"));
    }

    #[test]
    fn a_call_out_without_a_border_has_no_edge_in_the_picture() {
        let f = shaped_picture(Tool::Shape, shape("barecallout1", FRect { l: 60.0, t: 40.0, r: 180.0, b: 100.0 }), |b| {
            *b = b.with_tip((20.0, 160.0));
        });
        assert_eq!((at(&f, 60, 60), at(&f, 120, 40), at(&f, 180, 90)), (WHITE, WHITE, WHITE));
        assert!((0..200).flat_map(|y| (0..200).map(move |x| (x, y))).any(|(x, y)| at(&f, x, y) == RED), "its leader");
    }

    #[test]
    fn a_magnifying_glass_sees_a_solid_shape_made_after_it_and_not_through_it() {
        use crate::annot::boxed::Pattern;
        let mut d = doc();
        let glass = item(&mut d, Tool::Lens, Kind::Lens { at: (100.0, 100.0) }, 50.0);
        let seen = |d: &mut Doc, with: &dyn Fn(&mut Boxed)| {
            let mut over = item(d, Tool::Shape, shape("hexagon", FRect { l: 80.0, t: 80.0, r: 120.0, b: 120.0 }), 4.0);
            if let Kind::Boxed(b) = &mut over.kind {
                with(b);
            }
            let mut f = flat(200, 200, [255, 255, 255]);
            render(&mut f, (0, 0), &[glass.clone(), over], false);
            // (inside the glass, outside the hexagon itself)
            at(&f, 100, 70)
        };
        let solid: [&dyn Fn(&mut Boxed); 2] = [&|b| b.look.pattern = Some(Pattern::Solid), &|b| b.look.ground = Some(Color(255, 0, 0))];
        for with in solid {
            assert_eq!(seen(&mut d, with), RED, "enlarged into the glass");
        }
        let open: [&dyn Fn(&mut Boxed); 3] = [&|_| {}, &|b| b.look.pattern = Some(Pattern::Dots), &|b| {
            b.look.ground = Some(Color(255, 0, 0));
            b.look.opacity = 50;
        }];
        for with in open {
            assert_eq!(seen(&mut d, with), WHITE, "a see-through one is not part of the picture");
        }
    }

    // ---- texts on lines

    fn named(d: &mut Doc, a: PtF, b: PtF, choices: &[crate::annot::line::LabelChoice]) -> Item {
        d.tool = Tool::Line;
        let it = d.new_item(Kind::line(a, b));
        let id = d.add(it);
        d.edit_text(id);
        d.type_text("HHHH");
        d.finish_edit();
        choices.iter().for_each(|c| d.choose_label(*c));
        d.item(id).unwrap().clone()
    }

    #[test]
    fn a_lines_text_is_drawn_in_its_colour_with_a_contrasting_edge_and_as_the_screens_picture() {
        use crate::annot::line::LabelChoice;
        for turned in [false, true] {
            let mut d = doc();
            d.color = Color(0xE5, 0x48, 0x4D);
            let it = named(&mut d, (20.0, 60.0), (180.0, 150.0), &[LabelChoice::Turn(turned)]);
            let Kind::Line(s) = &it.kind else { panic!() };
            // red on the same red: only the edge tells the letters apart
            let mut f = flat(200, 200, [0x4D, 0x48, 0xE5]);
            assert!(render(&mut f, (0, 0), std::slice::from_ref(&it), false));
            let (picture, at) = line_picture(s, it.color, it.width).unwrap();
            let place = s.place_label(it.width);
            let (mut white, mut differ, mut seen) = (0, 0, 0);
            for (i, p) in picture.data().chunks_exact(4).enumerate() {
                let (x, y) = (at.0 + (i as u32 % picture.width()) as i32, at.1 + (i as u32 / picture.width()) as i32);
                if p[3] == 255 && place.contains((x as f32 + 0.5, y as f32 + 0.5), 4.0) {
                    seen += 1;
                    let got = self::at(&f, x as u32, y as u32);
                    differ += usize::from(got != [p[2], p[1], p[0]]);
                    white += usize::from(got == [255, 255, 255]);
                }
            }
            assert!(seen > 100 && differ == 0, "turned {turned}: {differ} of {seen} pixels differ");
            assert!(white > 30, "turned {turned}: {white} pixels of the edge");
        }
    }

    #[test]
    fn the_picture_shows_through_the_gap_of_a_line_under_its_text() {
        use crate::annot::line::{LabelChoice, Side};
        let mut d = doc();
        d.color = Color(0, 255, 0);
        let it = named(&mut d, (10.0, 100.0), (190.0, 100.0), &[LabelChoice::Side(Side::On)]);
        let Kind::Line(s) = &it.kind else { panic!() };
        let place = s.place_label(it.width);
        let mut f = flat(200, 200, [10, 20, 30]);
        assert!(render(&mut f, (0, 0), std::slice::from_ref(&it), false));
        let green = [0, 255, 0];
        assert_eq!((at(&f, 14, 100), at(&f, 186, 100)), (green, green));
        // (just inside the gap, beside the letters)
        let beside = (place.centre.0 - place.w / 2.0 - 3.0) as u32;
        assert_eq!(at(&f, beside, 100), [10, 20, 30]);
    }

    #[test]
    fn a_magnifying_glass_enlarges_a_lines_text_with_the_rest() {
        let mut d = doc();
        d.color = Color(0, 255, 0);
        let line = named(&mut d, (20.0, 120.0), (180.0, 120.0), &[]);
        let Kind::Line(s) = &line.kind else { panic!() };
        let place = s.place_label(line.width);
        // (a blue ring, so that only the letters are green)
        d.color = Color(0, 0, 255);
        let glass = item(&mut d, Tool::Lens, Kind::Lens { at: place.centre }, 80.0);
        // letters well outside where the text itself stands, but inside the glass
        let outside = |items: &[Item]| {
            let mut f = flat(200, 200, [0, 0, 0]);
            assert!(render(&mut f, (0, 0), items, false));
            let c = place.centre;
            let within = |x: u32, y: u32| (x as f32 - c.0).hypot(y as f32 - c.1) < 76.0 && !place.contains((x as f32, y as f32), 5.0);
            (0..200).flat_map(|x| (0..200).map(move |y| (x, y))).filter(|(x, y)| within(*x, *y) && at(&f, *x, *y)[1] > 128 && at(&f, *x, *y)[2] < 100).count()
        };
        let (plain, enlarged) = (outside(std::slice::from_ref(&line)), outside(&[line.clone(), glass]));
        // (the line itself is there both times, and wider in the glass)
        assert!(enlarged > plain + 60, "{plain} {enlarged}");
    }
}
