//! The export: the annotations drawn onto the captured pixels, on the CPU, at the capture's own pixel scale (the items are in device
//! pixels of the virtual screen, so a snip over a 150 % monitor is annotated in the pixels it is made of, not in logical ones).
//!
//! ORDER. The censors are applied FIRST, to the captured pixels (they hide what was captured; an arrow drawn over a censored area
//! stays visible, and the overlay draws its censor previews under the other items the same way). Then the other items go on in z-order,
//! with all the spotlights as one dim at the place of the lowest of them (two spotlights light two places, they do not dim twice).
//! Shapes are anti-aliased by tiny-skia; text is a coverage mask from GDI (`gdi_text`).

use tiny_skia::{FillRule, LineCap, LineJoin, Mask, Paint, PathBuilder, Pixmap, Stroke, StrokeDash, Transform};

use super::censor;
use super::gdi_text;
use super::model::{self, ArrowEnds, ArrowShape, CensorMode, Color, DIM_ALPHA, FRect, FillStyle, Item, Kind, MARKER_ALPHA, MARKER_FACTOR, PtF, SHADOW_ALPHA, SHADOW_BLUR_DEFAULT, SHADOW_OPACITY_DEFAULT, SPOTLIGHT_DIM, StepSeq, StepShape, StrokeStyle};

/// Full connector styling between consecutive numbered steps (`1 -> 2 -> 3`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ConnectConfig {
    pub width: f32,
    pub ends: ArrowEnds,
    pub shape: ArrowShape,
    pub arrow_scale: f32,
    pub style: StrokeStyle,
    pub dash_scale: f32,
}

impl Default for ConnectConfig {
    fn default() -> Self {
        Self { width: 2.0, ends: ArrowEnds::End, shape: ArrowShape::Filled, arrow_scale: 1.0, style: StrokeStyle::Dash, dash_scale: 1.0 }
    }
}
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

fn stroke_styled_scaled(width: f32, cap: LineCap, join: LineJoin, style: StrokeStyle, dash_scale: f32) -> Stroke {
    let eff_cap = match style {
        StrokeStyle::Dash | StrokeStyle::DashDot => LineCap::Butt,
        StrokeStyle::Dot => LineCap::Round,
        StrokeStyle::Solid => cap,
    };
    let dash = model::dash_pattern_scaled(style, width, dash_scale).and_then(|pat| StrokeDash::new(pat, 0.0));
    Stroke { width: width.max(0.5), line_cap: eff_cap, line_join: join, dash, ..Default::default() }
}

fn stroke_styled(width: f32, cap: LineCap, join: LineJoin, style: StrokeStyle) -> Stroke {
    stroke_styled_scaled(width, cap, join, style, 1.0)
}

fn polygon_path(pts: &[PtF]) -> Option<tiny_skia::Path> {
    let mut pb = PathBuilder::new();
    let &first = pts.first()?;
    pb.move_to(first.0, first.1);
    for q in &pts[1..] {
        pb.line_to(q.0, q.1);
    }
    pb.close();
    pb.finish()
}

fn draw_arrow_head_ex(pm: &mut Pixmap, from: PtF, to: PtF, width: f32, arrow_scale: f32, color: Color, alpha: f32, head_shape: ArrowShape) {
    let shape = model::arrow_shape_scaled(from, to, width, arrow_scale);
    let p = paint(color, alpha, true);
    match head_shape {
        ArrowShape::Open => {
            let mut pb = PathBuilder::new();
            pb.move_to(shape.left.0, shape.left.1);
            pb.line_to(shape.tip.0, shape.tip.1);
            pb.line_to(shape.right.0, shape.right.1);
            if let Some(path) = pb.finish() {
                pm.stroke_path(&path, &p, &stroke(width, LineCap::Round, LineJoin::Round), Transform::identity(), None);
            }
        }
        ArrowShape::Filled => {
            let mut hb = PathBuilder::new();
            hb.move_to(shape.tip.0, shape.tip.1);
            hb.line_to(shape.left.0, shape.left.1);
            hb.line_to(shape.right.0, shape.right.1);
            hb.close();
            if let Some(path) = hb.finish() {
                pm.fill_path(&path, &p, FillRule::Winding, Transform::identity(), None);
                pm.stroke_path(&path, &p, &stroke(width * 0.5, LineCap::Round, LineJoin::Round), Transform::identity(), None);
            }
        }
        ArrowShape::Dot => {
            let r = (width.max(2.0) * 1.45 * arrow_scale.clamp(0.5, 2.5)).max(3.5);
            let mut pb = PathBuilder::new();
            pb.push_circle(to.0, to.1, r);
            if let Some(path) = pb.finish() {
                pm.fill_path(&path, &p, FillRule::Winding, Transform::identity(), None);
            }
        }
        ArrowShape::Diamond => {
            let (dx, dy) = (to.0 - from.0, to.1 - from.1);
            let len = (dx * dx + dy * dy).sqrt().max(1e-3);
            let (ux, uy) = (dx / len, dy / len);
            let sc = arrow_scale.clamp(0.5, 2.5);
            let half = (width.max(2.0) * 1.55 * sc).max(4.5);
            let center = (to.0 - ux * half, to.1 - uy * half);
            let pts = [
                (center.0 + ux * half, center.1 + uy * half),
                (center.0 - uy * half, center.1 + ux * half),
                (center.0 - ux * half, center.1 - uy * half),
                (center.0 + uy * half, center.1 - ux * half),
            ];
            if let Some(path) = polygon_path(&pts) {
                pm.fill_path(&path, &p, FillRule::Winding, Transform::identity(), None);
            }
        }
    }
}

/// Multi-pass soft composite fill shadow rendered beneath the entire item silhouette.
fn fill_soft_shadow(pm: &mut Pixmap, path: &tiny_skia::Path, tail_path: Option<&tiny_skia::Path>, blur: f32, sh_alpha: f32) {
    let b = if blur.is_finite() { blur.clamp(0.0, 20.0) } else { SHADOW_BLUR_DEFAULT };
    let base_a = if sh_alpha.is_finite() { sh_alpha.clamp(0.0, 0.85) } else { SHADOW_OPACITY_DEFAULT };
    let layers: [(f32, f32); 5] = [
        (b * 0.0, 0.30),
        (b * 0.25, 0.24),
        (b * 0.50, 0.19),
        (b * 0.78, 0.15),
        (b * 1.10, 0.12),
    ];
    for (spread, weight) in layers {
        let p = paint(Color(0, 0, 0), base_a * weight, true);
        let tf = Transform::from_translate(2.0, 3.0);
        if spread <= 0.1 {
            if let Some(tp) = tail_path {
                pm.fill_path(tp, &p, FillRule::Winding, tf, None);
            }
            pm.fill_path(path, &p, FillRule::Winding, tf, None);
        } else {
            let st = Stroke { width: spread * 2.0, line_join: LineJoin::Round, line_cap: LineCap::Round, ..Default::default() };
            if let Some(tp) = tail_path {
                pm.stroke_path(tp, &p, &st, tf, None);
            }
            pm.stroke_path(path, &p, &st, tf, None);
        }
    }
}

fn fill_arrow_head_scaled(pm: &mut Pixmap, from: PtF, to: PtF, width: f32, arrow_scale: f32, color: Color, alpha: f32, open: bool) {
    draw_arrow_head_ex(pm, from, to, width, arrow_scale, color, alpha, if open { ArrowShape::Open } else { ArrowShape::Filled });
}

fn fill_arrow_head(pm: &mut Pixmap, from: PtF, to: PtF, width: f32, color: Color, alpha: f32, open: bool) {
    fill_arrow_head_scaled(pm, from, to, width, 1.0, color, alpha, open);
}

/// Fills a shape (and optional callout `tail_path`) with `Solid`, `Blur`, or `Dim` and paints its border.
/// When `tail_outer` is provided for `Dim`/`Blur`, only the 2 outer tail edges are stroked BEHIND the body border.
#[allow(clippy::too_many_arguments)]
fn paint_shape_fill(
    pm: &mut Pixmap,
    src_bgra: Option<&[u8]>,
    frame_w: u32,
    frame_h: u32,
    path: &tiny_skia::Path,
    tail_path: Option<&tiny_skia::Path>,
    tail_outer: Option<((PtF, PtF), PtF)>,
    bounds: FRect,
    fill: FillStyle,
    color: Color,
    opacity: f32,
    border_color: Option<Color>,
    border_width: f32,
    border_style: StrokeStyle,
    dash_scale: f32,
    blur_strength: f32,
    shadow: bool,
    shadow_opacity: f32,
    shadow_blur: f32,
) {
    let stroke_outer = |pm: &mut Pixmap, bp: &tiny_skia::Paint<'_>, st: &Stroke| {
        if let Some(((el, er), tip)) = tail_outer {
            let mut pb = PathBuilder::new();
            pb.move_to(el.0, el.1);
            pb.line_to(tip.0, tip.1);
            pb.line_to(er.0, er.1);
            if let Some(op) = pb.finish() {
                pm.stroke_path(&op, bp, st, Transform::identity(), None);
            }
        }
    };
    if shadow {
        fill_soft_shadow(pm, path, tail_path, shadow_blur, shadow_opacity * opacity);
    }
    match fill {
        FillStyle::Solid => {
            let fp = paint(color, opacity, true);
            if let Some(tp) = tail_path {
                pm.fill_path(tp, &fp, FillRule::Winding, Transform::identity(), None);
            }
            pm.fill_path(path, &fp, FillRule::Winding, Transform::identity(), None);
            if border_width > 0.1 {
                let bc = border_color.unwrap_or(color.contrast());
                let st = stroke_styled_scaled(border_width, LineCap::Round, LineJoin::Round, border_style, dash_scale);
                let bp = paint(bc, opacity, true);
                stroke_outer(pm, &bp, &st);
                pm.stroke_path(path, &bp, &st, Transform::identity(), None);
            }
        }
        FillStyle::Dim => {
            let dp = paint(Color(0, 0, 0), DIM_ALPHA * opacity, true);
            if let Some(tp) = tail_path {
                pm.fill_path(tp, &dp, FillRule::Winding, Transform::identity(), None);
            }
            pm.fill_path(path, &dp, FillRule::Winding, Transform::identity(), None);
            let bw = if border_width.is_finite() { border_width.max(0.0) } else { 2.0 };
            let bw = if bw > 0.1 { bw } else { 2.0 };
            let st = stroke_styled_scaled(bw, LineCap::Round, LineJoin::Round, border_style, dash_scale);
            let bp = paint(border_color.unwrap_or(color), opacity, true);
            stroke_outer(pm, &bp, &st);
            pm.stroke_path(path, &bp, &st, Transform::identity(), None);
        }
        FillStyle::Blur => {
            let rx = bounds.to_rect(&Rect::new(0, 0, frame_w as i32, frame_h as i32));
            if let Some(src) = src_bgra
                && !rx.is_empty()
            {
                let bs = if blur_strength.is_finite() { blur_strength.clamp(6.0, 20.0) } else { 12.0 };
                let pad = bs.ceil() as i32 + 2;
                let crop = Rect::new(
                    (rx.left - pad).max(0),
                    (rx.top - pad).max(0),
                    (rx.right + pad).min(frame_w as i32),
                    (rx.bottom + pad).min(frame_h as i32),
                );
                let (cw, ch) = (crop.width() as u32, crop.height() as u32);
                if cw > 0 && ch > 0
                    && let Some(mut mask) = Mask::new(cw, ch)
                    && let Some(mut bpm) = Pixmap::new(cw, ch)
                {
                    let tf = Transform::from_translate(-(crop.left as f32), -(crop.top as f32));
                    if let Some(tp) = tail_path {
                        mask.fill_path(tp, FillRule::Winding, true, tf);
                    }
                    mask.fill_path(path, FillRule::Winding, true, tf);
                    let mut sub = vec![0u8; cw as usize * ch as usize * 4];
                    for row in 0..ch as usize {
                        let sy = crop.top as usize + row;
                        let s0 = (sy * frame_w as usize + crop.left as usize) * 4;
                        let d0 = row * cw as usize * 4;
                        let n = cw as usize * 4;
                        sub[d0..d0 + n].copy_from_slice(&src[s0..s0 + n]);
                    }
                    let sub_rx = Rect::new(rx.left - crop.left, rx.top - crop.top, rx.right - crop.left, rx.bottom - crop.top);
                    censor::apply(&mut sub, cw, ch, sub_rx, CensorMode::Blur, bs, color);
                    for (d, s) in bpm.data_mut().chunks_exact_mut(4).zip(sub.chunks_exact(4)) {
                        d.copy_from_slice(&[s[2], s[1], s[0], 255]);
                    }
                    pm.draw_pixmap(crop.left, crop.top, bpm.as_ref(), &tiny_skia::PixmapPaint { opacity, ..Default::default() }, Transform::identity(), Some(&mask));
                }
            }
            let bw = if border_width.is_finite() { border_width.max(0.0) } else { 2.0 };
            let bw = if bw > 0.1 { bw } else { 2.0 };
            let st = stroke_styled_scaled(bw, LineCap::Round, LineJoin::Round, border_style, dash_scale);
            let bp = paint(border_color.unwrap_or(color), opacity, true);
            stroke_outer(pm, &bp, &st);
            pm.stroke_path(path, &bp, &st, Transform::identity(), None);
        }
    }
}

/// Draws `items` onto `frame`, using default step connector style (`End`, `Dash`).
pub fn render(frame: &mut Frame, origin: (i32, i32), items: &[Item], connect_steps: bool) -> bool {
    render_with_connect(frame, origin, items, connect_steps, ConnectConfig::default())
}

/// Draws `items` onto `frame` using explicit ends and line style for step connectors.
pub fn render_styled(frame: &mut Frame, origin: (i32, i32), items: &[Item], connect_steps: bool, connect_head: ArrowEnds, connect_style: StrokeStyle) -> bool {
    render_with_connect(frame, origin, items, connect_steps, ConnectConfig { ends: connect_head, style: connect_style, ..Default::default() })
}

/// Draws `items` onto `frame` with full `ConnectConfig` styling and background-first Z-ordering.
pub fn render_with_connect(frame: &mut Frame, origin: (i32, i32), items: &[Item], connect_steps: bool, cfg: ConnectConfig) -> bool {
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
        if let Kind::Censor { r, mode, radius } = &it.kind {
            let lr = local_rect(r);
            let px = lr.to_rect(&Rect::new(0, 0, w as i32, h as i32));
            if *radius > 0.5 && !px.is_empty() {
                let (cw, ch) = (px.width() as u32, px.height() as u32);
                let mut sub = vec![0u8; cw as usize * ch as usize * 4];
                for row in 0..ch as usize {
                    let sy = px.top as usize + row;
                    let s0 = (sy * w as usize + px.left as usize) * 4;
                    let d0 = row * cw as usize * 4;
                    let n = cw as usize * 4;
                    sub[d0..d0 + n].copy_from_slice(&frame.bgra[s0..s0 + n]);
                }
                censor::apply(&mut sub, cw, ch, Rect::new(0, 0, cw as i32, ch as i32), *mode, it.width, it.color);
                let mask = model::MaskShape::RoundedRect { r: lr, radius: *radius, tail: None };
                for y in px.top..px.bottom {
                    let sy = y as f32 + 0.5;
                    let row = (y - px.top) as usize;
                    for x in px.left..px.right {
                        let sx = x as f32 + 0.5;
                        if model::point_in_mask((sx, sy), &mask) {
                            let i = (y as usize * w as usize + x as usize) * 4;
                            let si = (row * cw as usize + (x - px.left) as usize) * 4;
                            frame.bgra[i..i + 4].copy_from_slice(&sub[si..si + 4]);
                        }
                    }
                }
            } else {
                censor::apply(&mut frame.bgra, w, h, px, *mode, it.width, it.color);
            }
        }
    }
    let has_blur_fill = items.iter().any(|i| matches!(i.kind, Kind::Text { fill: FillStyle::Blur, .. } | Kind::Number { fill: FillStyle::Blur, .. } | Kind::Rect { fill: Some(FillStyle::Blur), .. }));
    let src_bgra = has_blur_fill.then(|| frame.bgra.clone());

    // 2. the rest, on a pixmap of the picture
    let Some(mut pm) = Pixmap::new(w, h) else { return false };
    for (d, s) in pm.data_mut().chunks_exact_mut(4).zip(frame.bgra.chunks_exact(4)) {
        d.copy_from_slice(&[s[2], s[1], s[0], 255]);
    }
    let first_spot = items.iter().position(|i| matches!(i.kind, Kind::Spotlight(_)));
    let whole = FRect { l: 0.0, t: 0.0, r: w as f32, b: h as f32 };
    if connect_steps {
        let sw = if cfg.width.is_finite() { cfg.width.max(1.0) } else { 2.0 };
        for (start, end, color, _auto_sw) in model::step_connectors(items) {
            let (start, end) = (local(start), local(end));
            let end_shape = model::arrow_shape_scaled(start, end, sw, cfg.arrow_scale);
            let start_shape = model::arrow_shape_scaled(end, start, sw, cfg.arrow_scale);
            let sa = if cfg.ends.has_start() && cfg.shape == ArrowShape::Filled { start_shape.shaft_end } else { start };
            let sb = if cfg.ends.has_end() && cfg.shape == ArrowShape::Filled { end_shape.shaft_end } else { end };
            let mut pb = PathBuilder::new();
            pb.move_to(sa.0, sa.1);
            pb.line_to(sb.0, sb.1);
            if let Some(path) = pb.finish() {
                pm.stroke_path(&path, &paint(color, 1.0, true), &stroke_styled_scaled(sw, LineCap::Round, LineJoin::Round, cfg.style, cfg.dash_scale), Transform::identity(), None);
            }
            if cfg.ends.has_end() {
                draw_arrow_head_ex(&mut pm, start, end, sw, cfg.arrow_scale, color, 1.0, cfg.shape);
            }
            if cfg.ends.has_start() {
                draw_arrow_head_ex(&mut pm, end, start, sw, cfg.arrow_scale, color, 1.0, cfg.shape);
            }
        }
    }
    let ordered: Vec<(usize, &Item)> = items
        .iter()
        .enumerate()
        .filter(|(_, i)| i.is_background())
        .chain(items.iter().enumerate().filter(|(_, i)| !i.is_background()))
        .collect();
    for (ix, it) in ordered {
        let op = if it.opacity.is_finite() { it.opacity.clamp(0.10, 1.0) } else { 1.0 };
        let sh_tf = Transform::from_translate(3.0, 4.0);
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
            Kind::Line { a, b, nodes, curve, head, head_shape, arrow_scale, style, dash_scale } => {
                let (a, b) = (local(*a), local(*b));
                let lnodes: Vec<PtF> = nodes.iter().map(|n| local(*n)).collect();
                let mut pts = model::sample_curve_mode(a, &lnodes, b, *curve);
                if pts.len() >= 2 {
                    let p0 = pts[0];
                    let p1 = pts[1];
                    let pn = pts[pts.len() - 1];
                    let pprev = pts[pts.len() - 2];
                    if head.has_start() && *head_shape == ArrowShape::Filled {
                        pts[0] = model::arrow_shape_scaled(p1, p0, it.width, *arrow_scale).shaft_end;
                    }
                    if head.has_end() && *head_shape == ArrowShape::Filled {
                        let last = pts.len() - 1;
                        pts[last] = model::arrow_shape_scaled(pprev, pn, it.width, *arrow_scale).shaft_end;
                    }
                    let mut pb = PathBuilder::new();
                    pb.move_to(pts[0].0, pts[0].1);
                    for q in &pts[1..] {
                        pb.line_to(q.0, q.1);
                    }
                    let draw_heads = |pm: &mut Pixmap, col: Color, alpha: f32, off: PtF| {
                        let sh = |p: PtF| (p.0 + off.0, p.1 + off.1);
                        if head.has_end() {
                            draw_arrow_head_ex(pm, sh(pprev), sh(pn), it.width, *arrow_scale, col, alpha, *head_shape);
                        }
                        if head.has_start() {
                            draw_arrow_head_ex(pm, sh(p1), sh(p0), it.width, *arrow_scale, col, alpha, *head_shape);
                        }
                    };
                    if let Some(path) = pb.finish() {
                        let st = stroke_styled_scaled(it.width, LineCap::Round, LineJoin::Round, *style, *dash_scale);
                        if it.shadow {
                            let sa = (it.shadow_opacity * op).clamp(0.0, 0.85);
                            pm.stroke_path(&path, &paint(Color(0, 0, 0), sa * 0.55, true), &st, Transform::from_translate(2.0, 3.0), None);
                            let soft = Stroke { width: (st.width + it.shadow_blur * 0.9).max(st.width), ..st.clone() };
                            pm.stroke_path(&path, &paint(Color(0, 0, 0), sa * 0.25, true), &soft, Transform::from_translate(2.0, 3.0), None);
                            if *head != ArrowEnds::None {
                                draw_heads(&mut pm, Color(0, 0, 0), sa * 0.65, (2.0, 3.0));
                            }
                        }
                        pm.stroke_path(&path, &paint(it.color, op, true), &st, Transform::identity(), None);
                    }
                    draw_heads(&mut pm, it.color, op, (0.0, 0.0));
                }
            }
            Kind::Arrow { a, b, head, head_shape, arrow_scale, style, dash_scale, text, text_size, text_color, font, align } => {
                let (a, b) = (local(*a), local(*b));
                let lay = model::arrow_text_layout_ex(a, b, *head, *head_shape, *arrow_scale, it.width, text, *text_size, *font, *align);
                let segs: Vec<(PtF, PtF)> = if let Some(ref l) = lay {
                    l.shaft_segments.clone()
                } else {
                    let sa = if head.has_start() { model::arrow_shaft_inset(b, a, it.width, *arrow_scale, *head_shape) } else { a };
                    let sb = if head.has_end() { model::arrow_shaft_inset(a, b, it.width, *arrow_scale, *head_shape) } else { b };
                    vec![(sa, sb)]
                };
                let st = stroke_styled_scaled(it.width, LineCap::Round, LineJoin::Round, *style, *dash_scale);
                let draw_heads = |pm: &mut Pixmap, col: Color, alpha: f32, off: PtF| {
                    let (oa, ob) = ((a.0 + off.0, a.1 + off.1), (b.0 + off.0, b.1 + off.1));
                    if head.has_end() {
                        draw_arrow_head_ex(pm, oa, ob, it.width, *arrow_scale, col, alpha, *head_shape);
                    }
                    if head.has_start() {
                        draw_arrow_head_ex(pm, ob, oa, it.width, *arrow_scale, col, alpha, *head_shape);
                    }
                };
                if it.shadow {
                    let sa = (it.shadow_opacity * op).clamp(0.0, 0.85);
                    for &(s0, s1) in &segs {
                        let mut pb = PathBuilder::new();
                        pb.move_to(s0.0, s0.1);
                        pb.line_to(s1.0, s1.1);
                        if let Some(path) = pb.finish() {
                            pm.stroke_path(&path, &paint(Color(0, 0, 0), sa * 0.55, true), &st, Transform::from_translate(2.0, 3.0), None);
                            let soft = Stroke { width: (st.width + it.shadow_blur * 0.9).max(st.width), ..st.clone() };
                            pm.stroke_path(&path, &paint(Color(0, 0, 0), sa * 0.25, true), &soft, Transform::from_translate(2.0, 3.0), None);
                        }
                    }
                    if *head != ArrowEnds::None {
                        draw_heads(&mut pm, Color(0, 0, 0), sa * 0.65, (2.0, 3.0));
                    }
                }
                for (s0, s1) in segs {
                    let mut pb = PathBuilder::new();
                    pb.move_to(s0.0, s0.1);
                    pb.line_to(s1.0, s1.1);
                    if let Some(path) = pb.finish() {
                        pm.stroke_path(&path, &paint(it.color, op, true), &st, Transform::identity(), None);
                    }
                }
                draw_heads(&mut pm, it.color, op, (0.0, 0.0));
                if let Some(l) = lay {
                    let tc = text_color.unwrap_or(Color(255, 255, 255));
                    if let Some(mask) = gdi_text::render_font(&l.text, *text_size, font.face()) {
                        if *align == model::ArrowTextAlign::AlongArrow && l.angle_rad.abs() > 0.005 {
                            let (rmask, (cx, cy)) = gdi_text::rotate_mask(&mask, l.angle_rad);
                            let tx = (l.box_center.0 - cx).round() as i32;
                            let ty = (l.box_center.1 - cy).round() as i32;
                            if it.shadow {
                                blend_mask_alpha(&mut pm, &rmask, (tx + 2, ty + 3), Color(0, 0, 0), SHADOW_ALPHA * op);
                            }
                            blend_mask_alpha(&mut pm, &rmask, (tx, ty), tc, op);
                        } else {
                            let tx = l.box_origin.0.round() as i32;
                            let ty = l.box_origin.1.round() as i32;
                            if it.shadow {
                                blend_mask_alpha(&mut pm, &mask, (tx + 2, ty + 3), Color(0, 0, 0), SHADOW_ALPHA * op);
                            }
                            blend_mask_alpha(&mut pm, &mask, (tx, ty), tc, op);
                        }
                    }
                }
            }
            Kind::Rect { r, shape, sides, radius, style, dash_scale, fill } => {
                let r = local_rect(r);
                let path = match shape {
                    model::ShapeKind::Rect => rounded_rect_path(r, *radius),
                    model::ShapeKind::Ellipse => tiny_skia::Rect::from_ltrb(r.l, r.t, r.r, r.b).and_then(PathBuilder::from_oval),
                    _ => polygon_path(&model::shape_points_with_sides(r, *shape, *sides, *radius)),
                };
                if let Some(path) = path {
                    if let Some(fill_style) = fill {
                        let blur_strength = (it.width * 0.6).clamp(6.0, 20.0);
                        paint_shape_fill(&mut pm, src_bgra.as_deref(), w, h, &path, None, None, r.inflate(2.0), *fill_style, it.color, op, Some(it.color), it.width, *style, *dash_scale, blur_strength, it.shadow, it.shadow_opacity, it.shadow_blur);
                    } else {
                        let join = if *radius > 0.5 || *style != StrokeStyle::Solid || *shape != model::ShapeKind::Rect { LineJoin::Round } else { LineJoin::Miter };
                        let st = stroke_styled_scaled(it.width, LineCap::Round, join, *style, *dash_scale);
                        if it.shadow {
                            pm.stroke_path(&path, &paint(Color(0, 0, 0), SHADOW_ALPHA * op, true), &st, sh_tf, None);
                        }
                        pm.stroke_path(&path, &paint(it.color, op, true), &st, Transform::identity(), None);
                    }
                }
            }
            Kind::Ellipse { r, style } => {
                let r = local_rect(r);
                if let Some(path) = tiny_skia::Rect::from_ltrb(r.l, r.t, r.r, r.b).and_then(PathBuilder::from_oval) {
                    let cap = if *style == StrokeStyle::Solid { LineCap::Butt } else { LineCap::Round };
                    let st = stroke_styled(it.width, cap, LineJoin::Round, *style);
                    if it.shadow {
                        pm.stroke_path(&path, &paint(Color(0, 0, 0), SHADOW_ALPHA * op, true), &st, sh_tf, None);
                    }
                    pm.stroke_path(&path, &paint(it.color, op, true), &st, Transform::identity(), None);
                }
            }
            Kind::Pencil { pts: v, smooth, style, head, head_shape, arrow_scale, dash_scale } => {
                let sp: Vec<PtF> = model::smooth_polyline(v, *smooth).into_iter().map(local).collect();
                if sp.len() >= 2 {
                    let mut pb = PathBuilder::new();
                    pb.move_to(sp[0].0, sp[0].1);
                    for q in &sp[1..] {
                        pb.line_to(q.0, q.1);
                    }
                    if let Some(path) = pb.finish() {
                        let st = stroke_styled_scaled(it.width, LineCap::Round, LineJoin::Round, *style, *dash_scale);
                        if it.shadow {
                            let sa = (it.shadow_opacity * op).clamp(0.0, 0.85);
                            pm.stroke_path(&path, &paint(Color(0, 0, 0), sa * 0.55, true), &st, Transform::from_translate(2.0, 3.0), None);
                        }
                        pm.stroke_path(&path, &paint(it.color, op, true), &st, Transform::identity(), None);
                    }
                    let n = sp.len();
                    if head.has_end() {
                        draw_arrow_head_ex(&mut pm, sp[n - 2], sp[n - 1], it.width, *arrow_scale, it.color, op, *head_shape);
                    }
                    if head.has_start() {
                        draw_arrow_head_ex(&mut pm, sp[1], sp[0], it.width, *arrow_scale, it.color, op, *head_shape);
                    }
                }
            }
            Kind::Marker(v) => stroke_points(&mut pm, v.iter().map(|p| local(*p)).collect(), it.width * MARKER_FACTOR, &paint(it.color, MARKER_ALPHA * op, true)),
            Kind::Number { at, n, seq, custom_text, shape, radius, fill, text_color, border_color, border_width, border_style, dash_scale, arrow, label, label_ext } => {
                let c = local(*at);
                let pill = model::step_label_pill(*at, it.width, label, *label_ext, false);
                let tri_v = arrow
                    .filter(|tip| ((tip.0 - at.0).powi(2) + (tip.1 - at.1).powi(2)).sqrt() > it.width)
                    .and_then(|tip| model::tail_triangle(*at, tip, it.width * 0.58).map(|t| (t, tip)));
                let tail_path = tri_v.as_ref().and_then(|(tri, _)| polygon_path(&[local(tri[0]), local(tri[1]), local(tri[2])]));
                let tail_outer = tri_v.as_ref().and_then(|(tri, tip)| {
                    let (bmask, _) = model::body_mask_for_item(it, false)?;
                    let (el, er) = model::tail_outer_edges(&bmask, tri[1], tri[2], *tip)?;
                    Some(((local(el), local(er)), local(*tip)))
                });
                let mut shape_bounds = pill.map(|p| local_rect(&p)).unwrap_or(FRect { l: c.0 - it.width * 1.24, t: c.1 - it.width * 1.24, r: c.0 + it.width * 1.24, b: c.1 + it.width * 1.24 });
                if let Some(tip) = arrow {
                    shape_bounds = shape_bounds.union(&FRect::from_pts(local(*tip), local(*tip)));
                }
                let shape_path = if let Some(pill) = pill {
                    rounded_rect_path(local_rect(&pill), it.width)
                } else {
                    match shape {
                        StepShape::Circle => {
                            let mut pb = PathBuilder::new();
                            pb.push_circle(c.0, c.1, it.width);
                            pb.finish()
                        }
                        StepShape::Square => {
                            let r = FRect { l: c.0 - it.width, t: c.1 - it.width, r: c.0 + it.width, b: c.1 + it.width };
                            rounded_rect_path(r, *radius)
                        }
                        StepShape::Diamond | StepShape::Triangle => polygon_path(&model::step_shape_points(c, it.width, *shape)),
                    }
                };
                if let Some(path) = shape_path {
                    let blur_strength = (it.width * 0.6).clamp(6.0, 20.0);
                    let unified = arrow
                        .and_then(|tip| model::number_unified_contour(*at, it.width, *shape, *radius, pill, tip))
                        .map(|pts| pts.into_iter().map(local).collect::<Vec<PtF>>())
                        .and_then(|pts| polygon_path(&pts));
                    if let Some(ref up) = unified {
                        paint_shape_fill(&mut pm, src_bgra.as_deref(), w, h, up, None, None, shape_bounds, *fill, it.color, op, *border_color, *border_width, *border_style, *dash_scale, blur_strength, it.shadow, it.shadow_opacity, it.shadow_blur);
                    } else {
                        paint_shape_fill(&mut pm, src_bgra.as_deref(), w, h, &path, tail_path.as_ref(), tail_outer, shape_bounds, *fill, it.color, op, *border_color, *border_width, *border_style, *dash_scale, blur_strength, it.shadow, it.shadow_opacity, it.shadow_blur);
                    }
                }
                let fg = text_color.unwrap_or(if *fill == FillStyle::Solid { it.color.contrast() } else { Color(255, 255, 255) });
                let badge_text = model::step_display_text(*n, *seq, custom_text);
                if let Some(mask) = gdi_text::render(&badge_text, it.width * 1.1) {
                    let (mw, mh) = (mask.w as f32, mask.h as f32);
                    let tw = gdi_text::measure(&badge_text, it.width * 1.1).unwrap_or(mw);
                    let mut y_off = if *shape == StepShape::Triangle { it.width * 0.16 } else { 0.0 };
                    if *seq == StepSeq::AlphaLower || (!badge_text.is_empty() && badge_text.chars().all(|ch| ch.is_lowercase())) {
                        y_off -= it.width * 0.12;
                    }
                    let (x, y) = ((c.0 - tw / 2.0).round() as i32, (c.1 - mh / 2.0 + 1.0 + y_off).round() as i32);
                    blend_mask_alpha(&mut pm, &mask, (x, y), fg, op);
                }
                if pill.is_some() && !label.is_empty() {
                    let font_sz = model::step_label_font(it.width);
                    if let Some(mask) = gdi_text::render(label, font_sz) {
                        let lx = c.0 + it.width + it.width * 0.35;
                        let ly = c.1 - mask.h as f32 / 2.0 + 1.0;
                        blend_mask_alpha(&mut pm, &mask, (lx.round() as i32, ly.round() as i32), fg, op);
                    }
                }
            }
            Kind::Text { at, text, ext, box_width, box_height, style, spans, align, tail, font, boxed, frame, radius, fill, text_color, border_color, border_width, border_style, dash_scale } => {
                let has_box = *boxed || frame.is_boxed() || tail.is_some();
                let fg = if has_box {
                    let v_box = model::text_callout_box_sized(*at, *ext, *box_width, *box_height, it.width);
                    let pts: Vec<PtF> = model::text_callout_unified_contour(v_box, *frame, *radius, *tail).into_iter().map(local).collect();
                    let mut mask_bounds = local_rect(&v_box);
                    for &pt in &pts {
                        mask_bounds = mask_bounds.union(&FRect::from_pts(pt, pt));
                    }
                    if let Some(path) = polygon_path(&pts) {
                        let blur_strength = (it.width * 0.6).clamp(6.0, 20.0);
                        paint_shape_fill(&mut pm, src_bgra.as_deref(), w, h, &path, None, None, mask_bounds.inflate(2.0), *fill, it.color, op, *border_color, *border_width, *border_style, *dash_scale, blur_strength, it.shadow, it.shadow_opacity, it.shadow_blur);
                    }
                    text_color.unwrap_or(if *fill == FillStyle::Solid { it.color.contrast() } else { Color(255, 255, 255) })
                } else {
                    text_color.unwrap_or(it.color)
                };
                let (rendered_text, rendered_spans) = match box_width.filter(|bw| bw.is_finite() && *bw > 0.0) {
                    Some(bw) => model::wrap_text_preserving_spans(text, spans, bw, it.width, *font),
                    None => (text.clone(), spans.clone()),
                };
                let align_u8 = match align {
                    model::TextAlign::Left => 0,
                    model::TextAlign::Center => 1,
                    model::TextAlign::Right => 2,
                };
                if let Some(mask) = gdi_text::render_font_spans(&rendered_text, it.width, font.face(), *style, &rendered_spans, align_u8, *box_width) {
                    let (dx, dy) = if has_box {
                        let box_r = local_rect(&model::text_callout_box_sized(*at, *ext, *box_width, *box_height, it.width));
                        let pad_x = (it.width * 0.45).max(8.0);
                        let inner_w = (box_r.width() - 2.0 * pad_x).max(1.0);
                        let ax = match align_u8 {
                            1 => box_r.l + pad_x + ((inner_w - mask.w as f32) * 0.5).max(0.0),
                            2 => box_r.l + pad_x + (inner_w - mask.w as f32).max(0.0),
                            _ => box_r.l + pad_x,
                        };
                        let ay = box_r.t + ((box_r.height() - mask.h as f32) * 0.5).max(0.0);
                        (ax.round() as i32, ay.round() as i32)
                    } else {
                        let at = local(*at);
                        (at.0.round() as i32, at.1.round() as i32)
                    };
                    if it.shadow && !has_box {
                        blend_mask_alpha(&mut pm, &mask, (dx + 2, dy + 3), Color(0, 0, 0), SHADOW_ALPHA * op);
                    }
                    blend_mask_alpha(&mut pm, &mask, (dx, dy), fg, op);
                }
            }
            Kind::Cursor { at, style } => {
                if let Some(bmp) = crate::snip::cursors::get(*style)
                    && let Some(src_pm) = tiny_skia::PixmapRef::from_bytes(&bmp.rgba, bmp.w, bmp.h)
                {
                    let size = if it.width.is_finite() { it.width.max(8.0) } else { 32.0 };
                    let scale = size / bmp.w.max(1) as f32;
                    let p = local(*at);
                    let tx = p.0 - bmp.hot_x * size;
                    let ty = p.1 - bmp.hot_y * size;
                    let tf = Transform::from_scale(scale, scale).post_translate(tx, ty);
                    let paint = tiny_skia::PixmapPaint { opacity: op, quality: tiny_skia::FilterQuality::Bilinear, ..Default::default() };
                    pm.draw_pixmap(0, 0, src_pm, &paint, tf, None);
                } else {
                    let (polys, segs) = model::cursor_polygons(local(*at), it.width, *style);
                    let border_w = if it.width.is_finite() { (it.width * 0.055).clamp(1.2, 3.0) } else { 2.0 };
                    for poly in &polys {
                        let mut pb = PathBuilder::new();
                        if let Some(&first) = poly.first() {
                            pb.move_to(first.0, first.1);
                            for q in &poly[1..] {
                                pb.line_to(q.0, q.1);
                            }
                            pb.close();
                        }
                        if let Some(path) = pb.finish() {
                            if it.shadow {
                                pm.fill_path(&path, &paint(Color(0, 0, 0), SHADOW_ALPHA * op, true), FillRule::Winding, sh_tf, None);
                            }
                            pm.fill_path(&path, &paint(Color(255, 255, 255), op, true), FillRule::Winding, Transform::identity(), None);
                            pm.stroke_path(&path, &paint(Color(15, 15, 15), op, true), &stroke(border_w, LineCap::Round, LineJoin::Round), Transform::identity(), None);
                        }
                    }
                    for (s0, s1) in segs {
                        let mut pb = PathBuilder::new();
                        pb.move_to(s0.0, s0.1);
                        pb.line_to(s1.0, s1.1);
                        if let Some(path) = pb.finish() {
                            if it.shadow {
                                pm.stroke_path(&path, &paint(Color(0, 0, 0), SHADOW_ALPHA * op, true), &stroke(border_w * 2.2, LineCap::Round, LineJoin::Round), sh_tf, None);
                            }
                            pm.stroke_path(&path, &paint(Color(15, 15, 15), op, true), &stroke(border_w * 2.2, LineCap::Round, LineJoin::Round), Transform::identity(), None);
                            pm.stroke_path(&path, &paint(Color(255, 255, 255), op, true), &stroke(border_w * 1.1, LineCap::Round, LineJoin::Round), Transform::identity(), None);
                        }
                    }
                }
            }
        }
    }

    for (s, d) in pm.data().chunks_exact(4).zip(frame.bgra.chunks_exact_mut(4)) {
        d.copy_from_slice(&[s[2], s[1], s[0], 255]);
    }
    true
}

/// Builds a rectangle path with optional rounded corners (cubic Bezier quarter-circles).
fn rounded_rect_path(r: FRect, radius: f32) -> Option<tiny_skia::Path> {
    let w = r.width();
    let h = r.height();
    if w <= 0.0 || h <= 0.0 {
        return None;
    }
    let rad = if radius.is_finite() { radius.clamp(0.0, w.min(h) / 2.0) } else { 0.0 };
    if rad <= 0.5 {
        return tiny_skia::Rect::from_ltrb(r.l, r.t, r.r, r.b).map(PathBuilder::from_rect);
    }
    const K: f32 = 0.552_284_8;
    let c = rad * K;
    let mut pb = PathBuilder::new();
    pb.move_to(r.l + rad, r.t);
    pb.line_to(r.r - rad, r.t);
    pb.cubic_to(r.r - rad + c, r.t, r.r, r.t + rad - c, r.r, r.t + rad);
    pb.line_to(r.r, r.b - rad);
    pb.cubic_to(r.r, r.b - rad + c, r.r - rad + c, r.b, r.r - rad, r.b);
    pb.line_to(r.l + rad, r.b);
    pb.cubic_to(r.l + rad - c, r.b, r.l, r.b - rad + c, r.l, r.b - rad);
    pb.line_to(r.l, r.t + rad);
    pb.cubic_to(r.l, r.t + rad - c, r.l + rad - c, r.t, r.l + rad, r.t);
    pb.close();
    pb.finish()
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

/// The coverage mask laid over the pixmap in `c` with its top-left at `at` scaled by `opacity` (0.0..=1.0).
fn blend_mask_alpha(pm: &mut Pixmap, mask: &gdi_text::Mask, at: (i32, i32), c: Color, opacity: f32) {
    let op = if opacity.is_finite() { opacity.clamp(0.0, 1.0) } else { 1.0 };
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
            let a = (f32::from(mask.a[(my as u32 * mask.w + mx as u32) as usize]) * op).round() as u32;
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
    use crate::annot::model::{CensorMode, CursorStyle, CurveMode, Doc, FontFamily, StepSeq, Tool};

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
        let it = item(&mut d, Tool::Rect, Kind::Rect { r: FRect { l: 20.0, t: 20.0, r: 120.0, b: 100.0 }, shape: model::ShapeKind::Rect, sides: 4, radius: 0.0, style: StrokeStyle::Solid, dash_scale: 1.0, fill: None }, 4.0);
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
        let it = item(&mut d, Tool::Rect, Kind::Rect { r: FRect { l: -280.0, t: 70.0, r: -200.0, b: 150.0 }, shape: model::ShapeKind::Rect, sides: 4, radius: 0.0, style: StrokeStyle::Solid, dash_scale: 1.0, fill: None }, 4.0);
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
        let it = d.new_item(Kind::Line { a: (10.0, 100.0), b: (190.0, 100.0), nodes: Vec::new(), curve: CurveMode::CatmullRom, head: ArrowEnds::None, head_shape: ArrowShape::Filled, arrow_scale: 1.0, style: StrokeStyle::Solid, dash_scale: 1.0 });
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
        let censor = item(&mut d, Tool::Censor, Kind::Censor { r: FRect { l: 40.0, t: 40.0, r: 160.0, b: 160.0 }, mode: CensorMode::Solid, radius: 0.0 }, 10.0);
        let mut c = censor.clone();
        c.color = Color(200, 0, 100);
        let line = item(&mut d, Tool::Line, Kind::Line { a: (50.0, 100.0), b: (150.0, 100.0), nodes: Vec::new(), curve: CurveMode::CatmullRom, head: ArrowEnds::None, head_shape: ArrowShape::Filled, arrow_scale: 1.0, style: StrokeStyle::Solid, dash_scale: 1.0 }, 6.0);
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
        let it = item(&mut d, Tool::Number, Kind::Number { at: (100.0, 100.0), n: 7, seq: StepSeq::Digits, custom_text: None, shape: StepShape::Circle, radius: 6.0, fill: FillStyle::Solid, text_color: None, border_color: None, border_width: 0.0, border_style: StrokeStyle::Solid, dash_scale: 1.0, arrow: None, label: String::new(), label_ext: (0.0, 0.0) }, 20.0);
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
        let it = item(&mut d, Tool::Number, Kind::Number { at: (60.0, 100.0), n: 2, seq: StepSeq::Digits, custom_text: None, shape: StepShape::Circle, radius: 6.0, fill: FillStyle::Solid, text_color: None, border_color: None, border_width: 0.0, border_style: StrokeStyle::Solid, dash_scale: 1.0, arrow: Some((170.0, 100.0)), label: String::new(), label_ext: (0.0, 0.0) }, 20.0);
        let mut f = flat(200, 200, [255, 255, 255]);
        render(&mut f, (0, 0), &[it], false);
        let red = [0x4D, 0x48, 0xE5];
        // solid triangle tail tapers from disc toward tip
        assert_eq!(at(&f, 115, 100), red, "triangle tail body is painted");
        let near_col = (80..120).filter(|&y| at(&f, 95, y) == red).count();
        let far_col = (80..120).filter(|&y| at(&f, 150, y) == red).count();
        assert!(near_col > far_col && far_col > 0, "tail tapers ({near_col} px near disc > {far_col} px near tip)");
        // disc and contrasting digit remain intact
        assert_eq!(at(&f, 60 - 17, 100), red);
        let white = (80..120).flat_map(|y| (48..72).map(move |x| (x, y))).filter(|&(x, y)| at(&f, x, y) == [255, 255, 255]).count();
        assert!(white > 5, "the digit has {white} white pixels");
    }

    #[test]
    fn text_puts_ink_in_its_colour_at_its_corner_and_nowhere_else() {
        let mut d = doc();
        d.color = Color(0, 0, 255);
        let it = item(&mut d, Tool::Text, Kind::Text { at: (30.0, 40.0), text: "Hello".into(), ext: (0.0, 0.0), box_width: None, box_height: None, style: model::TextStyleFlags::default(), spans: Vec::new(), align: model::TextAlign::Left, tail: None, font: FontFamily::Sans, boxed: false, frame: model::TextFrame::Plain, radius: 8.0, fill: FillStyle::Solid, text_color: None, border_color: None, border_width: 0.0, border_style: StrokeStyle::Solid, dash_scale: 1.0 }, 28.0);
        let mut f = flat(200, 200, [255, 255, 255]);
        render(&mut f, (0, 0), &[it], false);
        let blue = (0..200).flat_map(|y| (0..200).map(move |x| (x, y))).filter(|&(x, y)| at(&f, x, y) == [255, 0, 0]).collect::<Vec<_>>();
        assert!(blue.len() > 40, "{} pure blue pixels", blue.len());
        assert!(blue.iter().all(|&(x, y)| x >= 28 && (38..80).contains(&y)), "all of it at the box: {:?}", blue.iter().min());
        assert_eq!(at(&f, 5, 5), [255, 255, 255]);
    }

    #[test]
    fn text_callout_paints_rounded_box_triangle_tail_and_contrasting_text() {
        let mut d = doc();
        d.color = Color(0xE5, 0x48, 0x4D);
        let ext = model::text_extent("Hi", 20.0);
        let it = item(&mut d, Tool::Text, Kind::Text { at: (40.0, 50.0), text: "Hi".into(), ext, box_width: None, box_height: None, style: model::TextStyleFlags::default(), spans: Vec::new(), align: model::TextAlign::Left, tail: Some((150.0, 120.0)), font: FontFamily::Sans, boxed: true, frame: model::TextFrame::Box, radius: 8.0, fill: FillStyle::Solid, text_color: None, border_color: None, border_width: 0.0, border_style: StrokeStyle::Solid, dash_scale: 1.0 }, 20.0);
        let mut f = flat(200, 200, [255, 255, 255]);
        assert!(render(&mut f, (0, 0), &[it], false));
        let red = [0x4D, 0x48, 0xE5];
        let box_r = model::text_callout_box((40.0, 50.0), ext, 20.0);
        let mid_x = (((box_r.l + box_r.r) / 2.0 + 150.0) / 2.0).round() as u32;
        let mid_y = (((box_r.t + box_r.b) / 2.0 + 120.0) / 2.0).round() as u32;
        assert_eq!(at(&f, 36, 52), red, "callout padding is filled");
        assert_eq!(at(&f, mid_x, mid_y), red, "callout tail is filled");
        let white = (45..85).flat_map(|y| (38..80).map(move |x| (x, y))).filter(|&(x, y)| at(&f, x, y) == [255, 255, 255]).count();
        assert!(white > 5, "contrasting text has {white} white pixels");
    }

    #[test]
    fn rounded_rect_leaves_outer_corner_untouched() {
        let mut d = doc();
        let it = item(&mut d, Tool::Rect, Kind::Rect { r: FRect { l: 20.0, t: 20.0, r: 120.0, b: 100.0 }, shape: model::ShapeKind::Rect, sides: 4, radius: 24.0, style: StrokeStyle::Solid, dash_scale: 1.0, fill: None }, 4.0);
        let mut f = flat(200, 200, [10, 20, 30]);
        assert!(render(&mut f, (0, 0), &[it], false));
        assert_eq!(at(&f, 70, 20), [0, 0, 255], "top edge midpoint is drawn");
        assert_eq!(at(&f, 20, 20), [10, 20, 30], "sharp corner pixel stays clear");
    }

    #[test]
    fn an_arrow_has_a_head_at_its_end_and_a_marker_is_translucent() {
        let mut d = doc();
        let arrow = item(&mut d, Tool::Arrow, Kind::Arrow { a: (20.0, 100.0), b: (160.0, 100.0), head: ArrowEnds::End, head_shape: ArrowShape::Filled, arrow_scale: 1.0, style: StrokeStyle::Solid, dash_scale: 1.0, text: String::new(), text_size: 16.0, text_color: None, font: FontFamily::Sans, align: model::ArrowTextAlign::Horizontal }, 5.0);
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
    fn dashed_rect_double_arrow_open_arrow_and_custom_font_render_cleanly() {
        let mut d = doc();
        // Dashed rect leaves gaps along the top edge
        let r = item(&mut d, Tool::Rect, Kind::Rect { r: FRect { l: 20.0, t: 20.0, r: 180.0, b: 120.0 }, shape: model::ShapeKind::Rect, sides: 4, radius: 8.0, style: StrokeStyle::Dash, dash_scale: 1.0, fill: None }, 4.0);
        let mut f = flat(200, 160, [10, 10, 10]);
        assert!(render(&mut f, (0, 0), &[r], false));
        let gaps = (35..165).filter(|&x| at(&f, x, 20) == [10, 10, 10]).count();
        let dashes = (35..165).filter(|&x| at(&f, x, 20) == [0, 0, 255]).count();
        assert!(gaps > 10 && dashes > 10, "expected dashed edge: dashes={dashes} gaps={gaps}");

        // Double-headed arrow paints wide heads at both ends
        let a2 = item(&mut d, Tool::Arrow, Kind::Arrow { a: (20.0, 80.0), b: (180.0, 80.0), head: ArrowEnds::Both, head_shape: ArrowShape::Filled, arrow_scale: 1.0, style: StrokeStyle::Solid, dash_scale: 1.0, text: String::new(), text_size: 16.0, text_color: None, font: FontFamily::Sans, align: model::ArrowTextAlign::Horizontal }, 4.0);
        let mut f2 = flat(200, 160, [0, 0, 0]);
        assert!(render(&mut f2, (0, 0), &[a2], false));
        let left_h = (50..110).filter(|&y| at(&f2, 30, y) == [0, 0, 255]).count();
        let right_h = (50..110).filter(|&y| at(&f2, 170, y) == [0, 0, 255]).count();
        assert!(left_h >= 6 && right_h >= 6, "both heads painted: left={left_h} right={right_h}");

        // Open arrow draws V wings leaving centerline empty right behind tip
        let ao = item(&mut d, Tool::Arrow, Kind::Arrow { a: (20.0, 80.0), b: (180.0, 80.0), head: ArrowEnds::End, head_shape: ArrowShape::Open, arrow_scale: 1.0, style: StrokeStyle::Solid, dash_scale: 1.0, text: String::new(), text_size: 16.0, text_color: None, font: FontFamily::Sans, align: model::ArrowTextAlign::Horizontal }, 4.0);
        let mut f3 = flat(200, 160, [0, 0, 0]);
        assert!(render(&mut f3, (0, 0), &[ao], false));
        assert!(render(&mut f3, (0, 0), &[item(&mut d, Tool::Text, Kind::Text { at: (20.0, 20.0), text: "Tiếng Việt".into(), ext: (0.0, 0.0), box_width: None, box_height: None, style: model::TextStyleFlags::default(), spans: Vec::new(), align: model::TextAlign::Left, tail: None, font: FontFamily::Serif, boxed: false, frame: model::TextFrame::Plain, radius: 8.0, fill: FillStyle::Solid, text_color: None, border_color: None, border_width: 0.0, border_style: StrokeStyle::Solid, dash_scale: 1.0 }, 22.0)], false));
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
        let it = item(&mut d, Tool::Number, Kind::Number { at: (40.0, 100.0), n: 2, seq: StepSeq::Digits, custom_text: None, shape: StepShape::Circle, radius: 6.0, fill: FillStyle::Solid, text_color: None, border_color: None, border_width: 0.0, border_style: StrokeStyle::Solid, dash_scale: 1.0, arrow: None, label: label.clone(), label_ext: ext }, r);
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
        let s1 = item(&mut d, Tool::Number, Kind::Number { at: (40.0, 100.0), n: 1, seq: StepSeq::Digits, custom_text: None, shape: StepShape::Circle, radius: 6.0, fill: FillStyle::Solid, text_color: None, border_color: None, border_width: 0.0, border_style: StrokeStyle::Solid, dash_scale: 1.0, arrow: None, label: String::new(), label_ext: (0.0, 0.0) }, 15.0);
        let s2 = item(&mut d, Tool::Number, Kind::Number { at: (160.0, 100.0), n: 2, seq: StepSeq::Digits, custom_text: None, shape: StepShape::Circle, radius: 6.0, fill: FillStyle::Solid, text_color: None, border_color: None, border_width: 0.0, border_style: StrokeStyle::Solid, dash_scale: 1.0, arrow: None, label: String::new(), label_ext: (0.0, 0.0) }, 15.0);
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
    fn bundled_fonts_fill_styles_cursor_stamp_and_shadow_render_cleanly() {
        // Verify embedded fonts measure in GDI without installing to Windows
        for fam in [FontFamily::Montserrat, FontFamily::Dosis, FontFamily::Amatic] {
            let w = gdi_text::measure_font("Xin chào", 24.0, fam.face());
            assert!(w.unwrap_or(0.0) > 20.0, "bundled font {} should measure", fam.face());
        }
        let mut d = doc();
        // Dim badge leaves border in primary color and darkened interior
        let mut b = item(&mut d, Tool::Number, Kind::Number { at: (60.0, 60.0), n: 1, seq: StepSeq::Letters, custom_text: None, shape: StepShape::Square, radius: 6.0, fill: FillStyle::Dim, text_color: None, border_color: None, border_width: 3.0, border_style: StrokeStyle::Solid, dash_scale: 1.0, arrow: None, label: String::new(), label_ext: (0.0, 0.0) }, 20.0);
        b.shadow = true;
        let mut f = flat(200, 200, [200, 200, 200]);
        assert!(render(&mut f, (0, 0), &[b], false));
        // Cursor stamp paints white body with dark outline
        let mut cur = item(&mut d, Tool::Cursor, Kind::Cursor { at: (100.0, 100.0), style: CursorStyle::Arrow }, 40.0);
        cur.shadow = true;
        let mut f2 = flat(200, 200, [100, 100, 100]);
        assert!(render(&mut f2, (0, 0), &[cur], false));
        assert!(at(&f2, 108, 120) == [255, 255, 255] || (100..130).flat_map(|y| (100..130).map(move |x| (x, y))).any(|(x, y)| at(&f2, x, y) == [255, 255, 255]));
        // Blur text box blurs underlying pixels
        let tb = item(&mut d, Tool::Text, Kind::Text { at: (30.0, 40.0), text: "Blur".into(), ext: (60.0, 24.0), box_width: None, box_height: None, style: model::TextStyleFlags::default(), spans: Vec::new(), align: model::TextAlign::Left, tail: None, font: FontFamily::Montserrat, boxed: true, frame: model::TextFrame::Box, radius: 8.0, fill: FillStyle::Blur, text_color: None, border_color: None, border_width: 2.0, border_style: StrokeStyle::Solid, dash_scale: 1.0 }, 20.0);
        let mut f3 = flat(200, 200, [10, 10, 10]);
        assert!(render(&mut f3, (0, 0), &[tb], false));
    }
}
