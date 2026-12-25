//! The export: the annotations drawn onto the captured pixels, on the CPU, at the capture's own pixel scale (the items are in device
//! pixels of the virtual screen, so a snip over a 150 % monitor is annotated in the pixels it is made of, not in logical ones).
//!
//! ORDER. The censors are applied FIRST, to the captured pixels (they hide what was captured; an arrow drawn over a censored area
//! stays visible, and the overlay draws its censor previews under the other items the same way). Then the other items go on in z-order,
//! with all the spotlights as one dim at the place of the lowest of them (two spotlights light two places, they do not dim twice).
//! Shapes are anti-aliased by tiny-skia; text is a coverage mask from GDI (`gdi_text`).

use tiny_skia::{FillRule, LineCap, LineJoin, Paint, PathBuilder, Pixmap, Stroke, Transform};

use super::censor;
use super::gdi_text;
use super::model::{self, Color, FRect, Item, Kind, MARKER_ALPHA, MARKER_FACTOR, PtF, SPOTLIGHT_DIM};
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
    if !frame.is_consistent() {
        return false;
    }
    if items.is_empty() {
        return true;
    }
    let (w, h) = (frame.width, frame.height);
    let local = |p: PtF| (p.0 - origin.0 as f32, p.1 - origin.1 as f32);
    let local_rect = |r: &FRect| FRect { l: r.l - origin.0 as f32, t: r.t - origin.1 as f32, r: r.r - origin.0 as f32, b: r.b - origin.1 as f32 };

    // 1. the censors, on the captured pixels
    for it in items {
        if let Kind::Censor { r, mode } = &it.kind {
            let px = local_rect(r).to_rect(&Rect::new(0, 0, w as i32, h as i32));
            censor::apply(&mut frame.bgra, w, h, px, *mode, it.width, it.color);
        }
    }

    // 2. the rest, on a pixmap of the picture
    let Some(mut pm) = Pixmap::new(w, h) else { return false };
    for (d, s) in pm.data_mut().chunks_exact_mut(4).zip(frame.bgra.chunks_exact(4)) {
        d.copy_from_slice(&[s[2], s[1], s[0], 255]);
    }
    let first_spot = items.iter().position(|i| matches!(i.kind, Kind::Spotlight(_)));
    let whole = FRect { l: 0.0, t: 0.0, r: w as f32, b: h as f32 };
    if connect_steps {
        for (start, end, color, sw) in model::step_connectors(items) {
            let (start, end) = (local(start), local(end));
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
    }
    for (ix, it) in items.iter().enumerate() {
        match &it.kind {
            Kind::Censor { .. } => {}
            Kind::Spotlight(_) => {
                if first_spot == Some(ix) {
                    let holes: Vec<FRect> = items.iter().filter_map(|i| if let Kind::Spotlight(r) = &i.kind { Some(local_rect(r)) } else { None }).collect();
                    let p = paint(Color(0, 0, 0), SPOTLIGHT_DIM, false);
                    for piece in model::subtract_rects(whole, &holes) {
                        if let Some(r) = tiny_skia::Rect::from_ltrb(piece.l, piece.t, piece.r, piece.b) {
                            pm.fill_rect(r, &p, Transform::identity(), None);
                        }
                    }
                }
            }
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
            Kind::Number { at, n, arrow, label, label_ext } => {
                let c = local(*at);
                let pill = model::step_label_pill(*at, it.width, label, *label_ext, false);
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
                if let Some(mask) = gdi_text::render(&n.to_string(), it.width * 1.15) {
                    let (mw, mh) = (mask.w as f32, mask.h as f32);
                    // (the box of the digits, not the mask's padding: the measure is the digits' width)
                    let tw = gdi_text::measure(&n.to_string(), it.width * 1.15).unwrap_or(mw);
                    let (x, y) = ((c.0 - tw / 2.0).round() as i32, (c.1 - mh / 2.0 + 1.0).round() as i32);
                    blend_mask(&mut pm, &mask, (x, y), it.color.contrast());
                }
                if pill.is_some() && !label.is_empty() {
                    let font = model::step_label_font(it.width);
                    if let Some(mask) = gdi_text::render(label, font) {
                        let lx = c.0 + it.width + it.width * 0.35;
                        let ly = c.1 - mask.h as f32 / 2.0 + 1.0;
                        blend_mask(&mut pm, &mask, (lx.round() as i32, ly.round() as i32), it.color.contrast());
                    }
                }
            }
            Kind::Text { at, text, .. } => {
                if let Some(mask) = gdi_text::render(text, it.width) {
                    let at = local(*at);
                    blend_mask(&mut pm, &mask, (at.0.round() as i32, at.1.round() as i32), it.color);
                }
            }
        }
    }

    for (s, d) in pm.data().chunks_exact(4).zip(frame.bgra.chunks_exact_mut(4)) {
        d.copy_from_slice(&[s[2], s[1], s[0], 255]);
    }
    true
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
        let it = item(&mut d, Tool::Number, Kind::Number { at: (100.0, 100.0), n: 7, arrow: None, label: String::new(), label_ext: (0.0, 0.0) }, 20.0);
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
        let it = item(&mut d, Tool::Number, Kind::Number { at: (60.0, 100.0), n: 2, arrow: Some((170.0, 100.0)), label: String::new(), label_ext: (0.0, 0.0) }, 20.0);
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
        let it = item(&mut d, Tool::Text, Kind::Text { at: (30.0, 40.0), text: "Hello".into(), ext: (0.0, 0.0) }, 28.0);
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
        let ext = model::text_extent(&label, model::step_label_font(r));
        let it = item(&mut d, Tool::Number, Kind::Number { at: (40.0, 100.0), n: 2, arrow: None, label: label.clone(), label_ext: ext }, r);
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
        let s1 = item(&mut d, Tool::Number, Kind::Number { at: (40.0, 100.0), n: 1, arrow: None, label: String::new(), label_ext: (0.0, 0.0) }, 15.0);
        let s2 = item(&mut d, Tool::Number, Kind::Number { at: (160.0, 100.0), n: 2, arrow: None, label: String::new(), label_ext: (0.0, 0.0) }, 15.0);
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
}
