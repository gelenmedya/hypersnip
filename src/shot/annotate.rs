//! The annotation session as the overlay holds it, and how the overlay draws it: the document, the pointer gesture, the previews of the
//! censors and the layer of shapes, text and handles over the frozen picture. The model is `crate::annot`; this is the GPUI half.
//!
//! WHAT IS DRAWN HOW. Shapes are paths and quads painted in a canvas (cheap, on the GPU, the same geometry the file gets, see
//! `annot::model::arrow_shape`); text and the digits of numbered markers are ordinary text elements; the censors are small pictures
//! made by the very code the file uses (`annot::censor`) and laid UNDER the shapes, like the export does. A censor that is being
//! dragged or resized shows a plain frame instead of a picture: the picture is made when the button comes up (a blur of a big
//! rectangle must not run on every mouse move).
//!
//! The layer is clipped to the snip's rectangle: what lies outside it is not in the file.

use std::collections::HashMap;
use std::sync::Arc;

use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use super::finish::Source;
use crate::annot::censor;
use crate::annot::gesture::Gesture;
use crate::annot::model::{self, ArrowEnds, ArrowShape, CensorMode, Color, DIM_ALPHA, Doc, FRect, FillStyle, Item, Kind, LINE_HEIGHT, MARKER_ALPHA, MARKER_FACTOR, MaskShape, SHADOW_ALPHA, SHADOW_BLUR_DEFAULT, SHADOW_OPACITY_DEFAULT, SPOTLIGHT_DIM, ShapeKind, StepSeq, StepShape, StrokeStyle, Tool, handle_points};
use crate::rect::Rect;
use crate::snip::frame::crop_parts;
use crate::snip::geom::Monitor;

/// What makes a censor's preview: when any of it changes the picture is made again.
#[derive(Clone, Debug, PartialEq)]
struct PatchKey {
    rect: Rect,
    mode: CensorMode,
    width: u32,
    color: Color,
    mask_sig: u64,
}

struct Patch {
    key: PatchKey,
    image: Arc<RenderImage>,
}

#[derive(Clone, Debug, PartialEq)]
struct RotatedTextKey {
    text: String,
    text_size: u32,
    font: model::FontFamily,
    angle_bits: u32,
    color: Color,
    alpha_bits: u32,
}

struct RotatedTextEntry {
    key: RotatedTextKey,
    image: Arc<RenderImage>,
    cx: f32,
    cy: f32,
}

/// The session of annotating one snip.
pub struct Annot {
    pub doc: Doc,
    pub gesture: Gesture,
    patches: HashMap<u32, Patch>,
    rotated_texts: HashMap<u32, RotatedTextEntry>,
    /// Last pointer position (virtual-screen device px) for hover-aware wheel & 30% ghost preview.
    pub hover_pos: Option<model::PtF>,
    /// Temporarily hides selection handles & center Move handle while scrolling the mouse wheel.
    pub handles_hidden: bool,
    /// Pointer position where wheel-hide was triggered (moving > 24 px restores handles).
    pub wheel_hide_pos: Option<model::PtF>,
}

impl Annot {
    pub fn new(sel: Rect, limit: Rect, unit: f32) -> Annot {
        Annot {
            doc: Doc::new(sel, limit, unit, model::STANDARD[0]),
            gesture: Gesture::default(),
            patches: HashMap::new(),
            rotated_texts: HashMap::new(),
            hover_pos: None,
            handles_hidden: false,
            wheel_hide_pos: None,
        }
    }

    /// Makes the previews of censors, blurred `Text`/`Number` backgrounds, and rotated `AlongArrow` text labels, forgetting stale/removed ones.
    pub fn refresh_patches(&mut self, sources: &[Source]) {
        let mut active_ids = Vec::new();
        let mut active_rot_ids = Vec::new();
        for it in &self.doc.items {
            if let Kind::Arrow { a, b, head, head_shape, arrow_scale, text, text_size, text_color, font, align, .. } = &it.kind
                && *align == model::ArrowTextAlign::AlongArrow
            {
                let shown = text.clone();
                if let Some(lay) = model::arrow_text_layout_ex(*a, *b, *head, *head_shape, *arrow_scale, it.width, &shown, *text_size, *font, *align)
                    && lay.angle_rad.abs() > 0.005
                {
                    let op = if it.opacity.is_finite() { it.opacity.clamp(0.10, 1.0) } else { 1.0 };
                    let tc = text_color.unwrap_or(Color(255, 255, 255));
                    let key = RotatedTextKey { text: lay.text.clone(), text_size: text_size.to_bits(), font: *font, angle_bits: lay.angle_rad.to_bits(), color: tc, alpha_bits: op.to_bits() };
                    active_rot_ids.push(it.id);
                    if !self.rotated_texts.get(&it.id).is_some_and(|e| e.key == key)
                        && let Some((image, cx, cy)) = rotated_text_image(&lay.text, *text_size, font.face(), lay.angle_rad, tc, op)
                    {
                        self.rotated_texts.insert(it.id, RotatedTextEntry { key, image, cx, cy });
                    }
                }
            }
            let (rect, mode, strength, shape_mask) = if let Some((mask, b)) = model::mask_for_item(it, self.doc.editing == Some(it.id)) {
                let s = if it.width.is_finite() { (it.width * 0.6).clamp(6.0, 20.0) } else { 12.0 };
                (b.to_rect(&self.doc.limit), CensorMode::Blur, s, Some(mask))
            } else {
                match &it.kind {
                    Kind::Censor { r, mode, radius } => {
                        let mask = (*radius > 0.5).then(|| MaskShape::RoundedRect { r: *r, radius: *radius, tail: None });
                        (r.to_rect(&self.doc.limit), *mode, it.width, mask)
                    }
                    _ => continue,
                }
            };
            let mask_sig = mask_signature(shape_mask.as_ref());
            active_ids.push(it.id);
            let key = PatchKey { rect, mode, width: strength.to_bits(), color: it.color, mask_sig };
            if self.patches.get(&it.id).is_some_and(|p| p.key == key) {
                continue;
            }
            match make_patch(sources, &key, strength, shape_mask.as_ref()) {
                Some(image) => {
                    self.patches.insert(it.id, Patch { key, image });
                }
                None => {
                    self.patches.remove(&it.id);
                }
            }
        }
        self.patches.retain(|id, _| active_ids.contains(id));
        self.rotated_texts.retain(|id, _| active_rot_ids.contains(id));
    }
}

fn mask_signature(mask: Option<&MaskShape>) -> u64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    let mut mix = |v: u32| {
        h ^= u64::from(v);
        h = h.wrapping_mul(0x0100_0000_01b3);
    };
    let mix_tail = |t: Option<[model::PtF; 3]>, mix: &mut dyn FnMut(u32)| match t {
        None => mix(0),
        Some(pts) => {
            mix(1);
            for p in pts {
                mix(p.0.to_bits());
                mix(p.1.to_bits());
            }
        }
    };
    match mask {
        None => mix(0),
        Some(MaskShape::RoundedRect { r, radius, tail }) => {
            mix(1);
            mix(r.l.to_bits());
            mix(r.t.to_bits());
            mix(r.r.to_bits());
            mix(r.b.to_bits());
            mix(radius.to_bits());
            mix_tail(*tail, &mut mix);
        }
        Some(MaskShape::Ellipse { r }) => {
            mix(4);
            mix(r.l.to_bits());
            mix(r.t.to_bits());
            mix(r.r.to_bits());
            mix(r.b.to_bits());
        }
        Some(MaskShape::Circle { center, radius, tail }) => {
            mix(2);
            mix(center.0.to_bits());
            mix(center.1.to_bits());
            mix(radius.to_bits());
            mix_tail(*tail, &mut mix);
        }
        Some(MaskShape::Polygon { poly, tail }) => {
            mix(3);
            mix(poly.len() as u32);
            for p in poly {
                mix(p.0.to_bits());
                mix(p.1.to_bits());
            }
            mix_tail(*tail, &mut mix);
        }
    }
    h
}

fn make_patch(sources: &[Source], key: &PatchKey, strength: f32, shape_mask: Option<&MaskShape>) -> Option<Arc<RenderImage>> {
    let parts: Vec<_> = sources.iter().map(Source::part).collect();
    let mut f = crop_parts(&parts, key.rect)?;
    let (w, h) = (f.width, f.height);
    censor::apply(&mut f.bgra, w, h, Rect::new(0, 0, w as i32, h as i32), key.mode, strength, key.color);
    if let Some(mask) = shape_mask {
        let (ox, oy) = (key.rect.left as f32, key.rect.top as f32);
        for y in 0..h {
            let sy = oy + y as f32 + 0.5;
            for x in 0..w {
                let sx = ox + x as f32 + 0.5;
                if !model::point_in_mask((sx, sy), mask) {
                    let i = (y as usize * w as usize + x as usize) * 4;
                    f.bgra[i + 3] = 0;
                }
            }
        }
    }
    let buf = image::RgbaImage::from_raw(w, h, f.bgra)?;
    Some(Arc::new(RenderImage::new(vec![image::Frame::new(buf)])))
}

fn rotated_text_image(text: &str, em: f32, family: &str, angle_rad: f32, color: Color, alpha: f32) -> Option<(Arc<RenderImage>, f32, f32)> {
    let mask = crate::annot::gdi_text::render_font(text, em, family)?;
    let (rmask, (cx, cy)) = crate::annot::gdi_text::rotate_mask(&mask, angle_rad);
    let mut bgra = vec![0u8; rmask.w as usize * rmask.h as usize * 4];
    let op = if alpha.is_finite() { alpha.clamp(0.0, 1.0) } else { 1.0 };
    for (i, &cov) in rmask.a.iter().enumerate() {
        let a = (f32::from(cov) * op).round() as u8;
        if a > 0 {
            let p = i * 4;
            bgra[p] = color.2;
            bgra[p + 1] = color.1;
            bgra[p + 2] = color.0;
            bgra[p + 3] = a;
        }
    }
    let buf = image::RgbaImage::from_raw(rmask.w, rmask.h, bgra)?;
    Some((Arc::new(RenderImage::new(vec![image::Frame::new(buf)])), cx, cy))
}
/// A colour of the model as the toolkit's.
pub fn hsla_of(c: Color, a: f32) -> Hsla {
    Rgba { r: f32::from(c.0) / 255.0, g: f32::from(c.1) / 255.0, b: f32::from(c.2) / 255.0, a }.into()
}

/// A virtual-screen point in the logical pixels of the window on `m`.
fn lp(m: &Monitor, p: model::PtF) -> Point<Pixels> {
    let s = if m.scale > 0.0 { m.scale } else { 1.0 };
    point(px((p.0 - m.rect.left as f32) / s), px((p.1 - m.rect.top as f32) / s))
}

fn lrect(m: &Monitor, r: FRect) -> Bounds<Pixels> {
    let (a, b) = (lp(m, (r.l, r.t)), lp(m, (r.r, r.b)));
    Bounds::new(a, size(b.x - a.x, b.y - a.y))
}

/// Everything the paint needs, copied out of the model (a canvas' closures must own their data).
struct Paintable {
    m: Monitor,
    sel: Rect,
    items: Vec<Item>,
    draft: Option<Item>,
    ghost: Option<Item>,
    crop: Option<FRect>,
    selected: Option<Item>,
    handles_hidden: bool,
    hovered: Option<Item>,
    editing: Option<u32>,
    accent: Hsla,
    unit: f32,
    /// The ids of the censors whose preview is on show (the others are drawn as a frame).
    patched: Vec<u32>,
    connect_steps: bool,
    connect_width: f32,
    connect_head: ArrowEnds,
    connect_shape: ArrowShape,
    connect_arrow_scale: f32,
    connect_style: StrokeStyle,
    connect_dash_scale: f32,
    snap_indicator: Option<model::PtF>,
}

fn make_ghost_item(a: &Annot) -> Option<Item> {
    let doc = &a.doc;
    if doc.draft.is_some() || a.gesture.active() || doc.editing.is_some() {
        return None;
    }
    let pos = a.hover_pos?;
    if !doc.sel_f().contains(pos) {
        return None;
    }
    if doc.top_hit_for_tool(pos, doc.tool).is_some() {
        return None;
    }
    let kind = match doc.tool {
        Tool::Number => Kind::Number {
            at: pos,
            n: doc.next_number(),
            seq: doc.step_seq,
            custom_text: None,
            shape: doc.step_shape,
            radius: doc.step_radius,
            fill: doc.fill_style,
            text_color: doc.text_color,
            border_color: doc.border_color,
            border_width: doc.border_width,
            border_style: doc.border_style,
            dash_scale: doc.dash_scale,
            arrow: None,
            label: String::new(),
            label_ext: (0.0, 0.0),
        },
        Tool::Text => {
            let ext = model::text_extent_styled("Text", doc.new_width(), doc.font, doc.text_style, None);
            let frame = if doc.text_frame.is_boxed() {
                doc.text_frame
            } else if doc.text_boxed {
                model::TextFrame::Box
            } else {
                model::TextFrame::Plain
            };
            Kind::Text {
                at: pos,
                text: "Text".to_string(),
                ext,
                box_width: None,
                box_height: None,
                style: doc.text_style,
                spans: Vec::new(),
                align: doc.text_align,
                tail: None,
                font: doc.font,
                boxed: frame.is_boxed(),
                frame,
                radius: doc.text_radius,
                fill: doc.fill_style,
                text_color: doc.text_color,
                border_color: doc.border_color,
                border_width: doc.border_width,
                border_style: doc.border_style,
                dash_scale: doc.dash_scale,
            }
        }
        Tool::Cursor => Kind::Cursor { at: pos, style: doc.cursor_style },
        Tool::Arrow | Tool::Line | Tool::Rect | Tool::Ellipse | Tool::Pencil | Tool::Marker => {
            let r = (doc.new_width() * if doc.tool == Tool::Marker { MARKER_FACTOR / 2.0 } else { 0.5 }).max(2.0);
            Kind::Ellipse { r: FRect { l: pos.0 - r, t: pos.1 - r, r: pos.0 + r, b: pos.1 + r }, style: StrokeStyle::Solid }
        }
        _ => return None,
    };
    Some(Item { id: 0, kind, color: doc.color, width: doc.new_width(), opacity: 0.30, shadow: false, shadow_opacity: SHADOW_OPACITY_DEFAULT, shadow_blur: SHADOW_BLUR_DEFAULT })
}

/// The layer for the overlay of monitor `m`: censor previews, shapes, text, authentic OS cursors, circular picker loupe, ghost preview, and handles.
pub fn layer(a: &Annot, sources: &[Source], m: Monitor, win_w: f32, win_h: f32, accent: Hsla) -> impl IntoElement {
    let doc = &a.doc;
    let s = if m.scale > 0.0 { m.scale } else { 1.0 };
    let sel_l = lrect(&m, doc.sel_f());
    let (sx, sy, sw, sh) = (f32::from(sel_l.origin.x), f32::from(sel_l.origin.y), f32::from(sel_l.size.width), f32::from(sel_l.size.height));
    let ghost = make_ghost_item(a);
    let hovered = if !a.gesture.active() && doc.draft.is_none() {
        a.hover_pos
            .and_then(|hp| doc.top_hit(hp))
            .filter(|&id| Some(id) != doc.selected)
            .and_then(|id| doc.item(id).cloned())
    } else {
        None
    };
    let frame = Paintable {
        m,
        sel: doc.sel,
        items: doc.items.clone(),
        draft: doc.draft.clone(),
        ghost: ghost.clone(),
        crop: doc.crop_draft,
        selected: doc.selected.and_then(|id| doc.item(id)).cloned(),
        handles_hidden: a.handles_hidden,
        hovered,
        editing: doc.editing,
        accent,
        unit: doc.unit,
        patched: a.patches.keys().copied().collect(),
        connect_steps: doc.connect_steps,
        connect_width: doc.connect_width,
        connect_head: doc.connect_head,
        connect_shape: doc.connect_shape,
        connect_arrow_scale: doc.connect_arrow_scale,
        connect_style: doc.connect_style,
        connect_dash_scale: doc.connect_dash_scale,
        snap_indicator: a.gesture.snap_indicator,
    };
    // the clipped space: children are placed in WINDOW coordinates, the clip moves them back
    let mut inner = div().absolute().left(px(-sx)).top(px(-sy)).w(px(win_w)).h(px(win_h));
    // 1. the censors' & exact shape-masked blurred box/badge pictures (including tails & rounded corners), under everything else
    for it in &doc.items {
        if let Some(p) = a.patches.get(&it.id) {
            let b = lrect(&m, FRect::of(p.key.rect));
            let op = if it.opacity.is_finite() { it.opacity.clamp(0.10, 1.0) } else { 1.0 };
            inner = inner.child(
                div()
                    .absolute()
                    .left(b.origin.x)
                    .top(b.origin.y)
                    .w(b.size.width)
                    .h(b.size.height)
                    .opacity(op)
                    .child(img(p.image.clone()).size_full().object_fit(ObjectFit::Fill)),
            );
        }
    }
    // 2. shapes, dims and handles on a canvas
    inner = inner.child(canvas(|_, _, _| (), move |bounds, _, window, _| paint(&frame, bounds, window)).absolute().left_0().top_0().w(px(win_w)).h(px(win_h)));
    // 3. text, arrow labels, and the digits/letters of the markers (plus ghost text/badge)
    for it in doc.items.iter().chain(doc.draft.iter()).chain(ghost.iter()) {
        let op = if it.opacity.is_finite() { it.opacity.clamp(0.10, 1.0) } else { 1.0 };
        match &it.kind {
            Kind::Text { at, text, ext, box_width, box_height, style, spans, align, tail, font, boxed, frame, fill, text_color, .. } => {
                let at_pt = lp(&m, *at);
                let em = it.width / s;
                let has_box = *boxed || frame.is_boxed() || tail.is_some();
                let fg = text_color.unwrap_or(if has_box {
                    if *fill == FillStyle::Solid { it.color.contrast() } else { Color(255, 255, 255) }
                } else {
                    it.color
                });
                let base_text = text.clone();
                let shown = match box_width.filter(|bw| bw.is_finite() && *bw > 0.0) {
                    Some(bw) => model::wrap_text_to_width(&base_text, bw, it.width, *font).join("\n"),
                    None => base_text,
                };
                let weight = if style.bold { FontWeight::BOLD } else { FontWeight::SEMIBOLD };
                let text_align = match align {
                    model::TextAlign::Left => TextAlign::Left,
                    model::TextAlign::Center => TextAlign::Center,
                    model::TextAlign::Right => TextAlign::Right,
                };
                let build_text_el = |s_txt: String, col: Hsla| -> AnyElement {
                    if spans.is_empty() {
                        SharedString::from(s_txt).into_any_element()
                    } else {
                        let eff = model::effective_text_spans(&s_txt, *style, spans);
                        let highlights: Vec<(std::ops::Range<usize>, HighlightStyle)> = eff
                            .into_iter()
                            .filter_map(|sp| {
                                let (bs, be) = model::char_range_to_bytes(&s_txt, sp.start, sp.end);
                                if bs >= be { return None; }
                                let hs = HighlightStyle {
                                    color: Some(col),
                                    font_weight: Some(if sp.style.bold { FontWeight::BOLD } else { FontWeight::NORMAL }),
                                    font_style: Some(if sp.style.italic { FontStyle::Italic } else { FontStyle::Normal }),
                                    underline: sp.style.underline.then_some(UnderlineStyle { thickness: px(1.0), color: Some(col), wavy: false }),
                                    strikethrough: sp.style.strike.then_some(StrikethroughStyle { thickness: px(1.0), color: Some(col) }),
                                    ..Default::default()
                                };
                                Some((bs..be, hs))
                            })
                            .collect();
                        StyledText::new(s_txt).with_highlights(highlights).into_any_element()
                    }
                };
                let box_w_px = box_width.filter(|bw| bw.is_finite() && *bw > 0.0).map(|bw| bw / s);
                if has_box {
                    let v_box = model::text_callout_box_sized(*at, *ext, *box_width, *box_height, it.width);
                    let bo = lp(&m, (v_box.l, v_box.t));
                    let pad_x = ((it.width * 0.45).max(8.0)) / s;
                    let inner_w = (v_box.width() / s - 2.0 * pad_x).max(1.0);
                    let box_h = (v_box.height() / s).max(1.0);
                    inner = inner.child(
                        div()
                            .absolute()
                            .left(bo.x + px(pad_x))
                            .top(bo.y)
                            .w(px(inner_w))
                            .h(px(box_h))
                            .flex()
                            .flex_col()
                            .justify_center()
                            .font_family(font.face())
                            .font_weight(weight)
                            .when(spans.is_empty() && style.italic, |d| d.italic())
                            .when(spans.is_empty() && style.underline, |d| d.underline())
                            .when(spans.is_empty() && style.strike, |d| d.line_through())
                            .text_align(text_align)
                            .text_size(px(em))
                            .line_height(px(em * LINE_HEIGHT))
                            .text_color(hsla_of(fg, op))
                            .child(build_text_el(shown, hsla_of(fg, op))),
                    );
                } else {
                    if it.shadow {
                        inner = inner.child(
                            div()
                                .absolute()
                                .left(at_pt.x + px(2.0 / s))
                                .top(at_pt.y + px(3.0 / s))
                                .when_some(box_w_px, |d, w| d.w(px(w)))
                                .font_family(font.face())
                                .font_weight(weight)
                                .when(style.italic, |d| d.italic())
                                .text_align(text_align)
                                .text_size(px(em))
                                .line_height(px(em * LINE_HEIGHT))
                                .text_color(hsla(0., 0., 0., (it.shadow_opacity * op).clamp(0.0, 0.85)))
                                .child(shown.clone()),
                        );
                    }
                    inner = inner.child(
                        div()
                            .absolute()
                            .left(at_pt.x)
                            .top(at_pt.y)
                            .when_some(box_w_px, |d, w| d.w(px(w)))
                            .font_family(font.face())
                            .font_weight(weight)
                            .when(spans.is_empty() && style.italic, |d| d.italic())
                            .when(spans.is_empty() && style.underline, |d| d.underline())
                            .when(spans.is_empty() && style.strike, |d| d.line_through())
                            .text_align(text_align)
                            .text_size(px(em))
                            .line_height(px(em * LINE_HEIGHT))
                            .text_color(hsla_of(fg, op))
                            .child(build_text_el(shown, hsla_of(fg, op))),
                    );
                }
            }
            Kind::Arrow { a: pa, b: pb, head, head_shape, arrow_scale, text, text_size, text_color, font, align, .. } => {
                let editing = doc.editing == Some(it.id) && it.id != 0;
                let shown = text.clone();
                if let Some(lay) = model::arrow_text_layout_ex(*pa, *pb, *head, *head_shape, *arrow_scale, it.width, &shown, *text_size, *font, *align) {
                    let tc = text_color.unwrap_or(Color(255, 255, 255));
                    if *align == model::ArrowTextAlign::AlongArrow && lay.angle_rad.abs() > 0.005 {
                        if let Some(entry) = a.rotated_texts.get(&it.id) {
                            let c = lp(&m, lay.box_center);
                            let lw = entry.image.size(0).width.0 as f32 / s;
                            let lh = entry.image.size(0).height.0 as f32 / s;
                            inner = inner.child(
                                img(entry.image.clone())
                                    .absolute()
                                    .left(c.x - px(entry.cx / s))
                                    .top(c.y - px(entry.cy / s))
                                    .w(px(lw))
                                    .h(px(lh))
                                    .object_fit(ObjectFit::Fill),
                            );
                        } else {
                            // Lightweight horizontal GPUI preview during active drags — zero GDI or GPU texture allocation inside render().
                            let at = lp(&m, lay.box_origin);
                            let em = *text_size / s;
                            inner = inner.child(
                                div()
                                    .absolute()
                                    .left(at.x)
                                    .top(at.y)
                                    .whitespace_nowrap()
                                    .font_family(font.face())
                                    .text_size(px(em))
                                    .line_height(px(em * LINE_HEIGHT))
                                    .text_color(hsla_of(tc, op))
                                    .child(shown),
                            );
                        }
                    } else {
                        let at = lp(&m, lay.box_origin);
                        let em = *text_size / s;
                        if it.shadow {
                            inner = inner.child(
                                div()
                                    .absolute()
                                    .left(at.x + px(2.0 / s))
                                    .top(at.y + px(3.0 / s))
                                    .font_family(font.face())
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_size(px(em))
                                    .line_height(px(em * LINE_HEIGHT))
                                    .text_color(hsla(0., 0., 0., SHADOW_ALPHA * op))
                                    .whitespace_nowrap()
                                    .child(lay.text.clone()),
                            );
                        }
                        inner = inner.child(
                            div()
                                .absolute()
                                .left(at.x)
                                .top(at.y)
                                .font_family(font.face())
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_size(px(em))
                                .line_height(px(em * LINE_HEIGHT))
                                .text_color(hsla_of(tc, op))
                                .whitespace_nowrap()
                                .child(lay.text),
                        );
                    }
                } else if it.id != 0
                    && !editing
                    && text.is_empty()
                    && (doc.selected == Some(it.id) || a.hover_pos.is_some_and(|hp| it.hit(hp, doc.tolerance())))
                    && let Some(pos) = model::arrow_placeholder_pos(*pa, *pb, *head, it.width, *text_size)
                {
                    // Non-exported placeholder hint showing where clicking/typing inserts text.
                    let c = lp(&m, pos);
                    let base_em = if text_size.is_finite() { (*text_size * 0.85).clamp(11.0, 22.0) } else { 14.0 };
                    let em = if s.is_finite() && s > 0.0 { base_em / s } else { base_em };
                    let est_half_w = em * 1.4 + 6.0;
                    let est_half_h = em * 0.65 + 2.0;
                    inner = inner.child(
                        div()
                            .absolute()
                            .left(c.x - px(est_half_w))
                            .top(c.y - px(est_half_h))
                            .px(px(6.0))
                            .py(px(2.0))
                            .rounded(px(4.0))
                            .bg(hsla(0., 0., 0., 0.35))
                            .border_1()
                            .border_color(hsla(0., 0., 1., 0.45))
                            .text_size(px(em))
                            .text_color(hsla(0., 0., 1., 0.65))
                            .whitespace_nowrap()
                            .child("Text"),
                    );
                }
            }
            Kind::Number { at, n, seq, custom_text, shape, fill, text_color, label, label_ext, .. } => {
                let editing = doc.editing == Some(it.id) && it.id != 0;
                let c = lp(&m, *at);
                let r = it.width / s;
                let fg = text_color.unwrap_or(if *fill == FillStyle::Solid { it.color.contrast() } else { Color(255, 255, 255) });
                let badge_txt = model::step_display_text(*n, *seq, custom_text);
                let mut y_off_f = if *shape == StepShape::Triangle { r * 0.16 } else { 0.0 };
                if *seq == StepSeq::AlphaLower || (!badge_txt.is_empty() && badge_txt.chars().all(|ch| ch.is_lowercase())) {
                    y_off_f -= r * 0.12;
                }
                let y_off = px(y_off_f);
                let shown_badge = badge_txt;
                inner = inner.child(
                    div()
                        .absolute()
                        .left(c.x - px(r))
                        .top(c.y - px(r) + y_off)
                        .size(px(2.0 * r))
                        .flex()
                        .items_center()
                        .justify_center()
                        .font_family(crate::annot::gdi_text::FAMILY)
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_size(px(r * 1.1))
                        .text_color(hsla_of(fg, op))
                        .child(shown_badge),
                );
                if model::step_label_pill(*at, it.width, label, *label_ext, editing).is_some() {
                    let lx = lp(&m, (at.0 + it.width + it.width * 0.35, at.1)).x;
                    let font = model::step_label_font(it.width) / s;
                    let shown = label.clone();
                    inner = inner.child(
                        div()
                            .absolute()
                            .left(lx)
                            .top(c.y - px(r))
                            .h(px(2.0 * r))
                            .flex()
                            .items_center()
                            .font_family(crate::annot::gdi_text::FAMILY)
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_size(px(font))
                            .text_color(hsla_of(fg, op))
                            .whitespace_nowrap()
                            .child(shown),
                    );
                }
            }
            Kind::Cursor { at, style } => {
                if let Some(bmp) = crate::snip::cursors::get(*style) {
                    let p = lp(&m, *at);
                    let sz = if it.width.is_finite() && s.is_finite() && s > 0.0 { it.width.max(8.0) / s } else { 32.0 };
                    inner = inner.child(
                        img(bmp.image.clone())
                            .absolute()
                            .left(p.x - px(bmp.hot_x * sz))
                            .top(p.y - px(bmp.hot_y * sz))
                            .w(px(sz))
                            .h(px(sz))
                            .opacity(op)
                            .object_fit(ObjectFit::Fill),
                    );
                }
            }
            _ => {}
        }
    }
    // 4. Circular pixel magnifier loupe when using Color Picker (`E`)
    if doc.tool == Tool::Picker
        && doc.draft.is_none()
        && let Some(hp) = a.hover_pos
        && m.rect.contains(hp.0.round() as i32, hp.1.round() as i32)
    {
        let grid = 11i32;
        let half = grid / 2;
        let cell = 10.0f32;
        let diam = grid as f32 * cell;
        let (cx_i, cy_i) = (hp.0.round() as i32, hp.1.round() as i32);
        let sample = |px_i: i32, py_i: i32| -> Color {
            for src in sources {
                if src.rect.contains(px_i, py_i)
                    && let Some(bytes) = src.image.as_bytes(0)
                {
                    let idx = ((py_i - src.rect.top) as usize * src.width as usize + (px_i - src.rect.left) as usize) * 4;
                    if let Some(b) = bytes.get(idx..idx + 3) {
                        return Color(b[2], b[1], b[0]);
                    }
                }
            }
            Color(0, 0, 0)
        };
        let center_c = sample(cx_i, cy_i);
        let hex_label = format!("#{:02X}{:02X}{:02X}", center_c.0, center_c.1, center_c.2);
        let ptr_l = lp(&m, hp);
        let mut lx = f32::from(ptr_l.x) + 22.0;
        let mut ly = f32::from(ptr_l.y) + 22.0;
        if lx + diam + 12.0 > win_w {
            lx = f32::from(ptr_l.x) - diam - 22.0;
        }
        if ly + diam + 34.0 > win_h {
            ly = f32::from(ptr_l.y) - diam - 38.0;
        }
        // Capture 11x11 magnified pixels and paint them strictly clipped inside the circular loupe.
        let mut cells = Vec::with_capacity((grid * grid) as usize);
        for gy in -half..=half {
            for gx in -half..=half {
                cells.push(sample(cx_i + gx, cy_i + gy));
            }
        }
        let ring_col = hsla(0., 0., 1., 0.92);
        let center_reticle = hsla_of(center_c.contrast(), 0.95);
        let loupe_canvas = canvas(
            |_, _, _| (),
            move |b, _, window, _| {
                let ox = f32::from(b.origin.x);
                let oy = f32::from(b.origin.y);
                let r = diam * 0.5 - 1.5;
                let r2 = r * r;
                let cx = ox + diam * 0.5;
                let cy = oy + diam * 0.5;
                for gy in -half..=half {
                    let y0 = oy + (gy + half) as f32 * cell;
                    let y1 = y0 + cell;
                    for gx in -half..=half {
                        let x0 = ox + (gx + half) as f32 * cell;
                        let x1 = x0 + cell;
                        let idx = ((gy + half) * grid + (gx + half)) as usize;
                        let col = hsla_of(cells[idx], 1.0);
                        let dx0 = x0 - cx;
                        let dx1 = x1 - cx;
                        let dy0 = y0 - cy;
                        let dy1 = y1 - cy;
                        let all_in = dx0 * dx0 + dy0 * dy0 <= r2
                            && dx1 * dx1 + dy0 * dy0 <= r2
                            && dx0 * dx0 + dy1 * dy1 <= r2
                            && dx1 * dx1 + dy1 * dy1 <= r2;
                        let near_x = if dx0 <= 0.0 && dx1 >= 0.0 { 0.0 } else { dx0.abs().min(dx1.abs()) };
                        let near_y = if dy0 <= 0.0 && dy1 >= 0.0 { 0.0 } else { dy0.abs().min(dy1.abs()) };
                        if near_x * near_x + near_y * near_y > r2 {
                            continue;
                        }
                        if all_in {
                            window.paint_quad(fill(Bounds::new(point(px(x0), px(y0)), size(px(cell), px(cell))), col));
                        } else {
                            let mut sy = y0;
                            while sy < y1 {
                                let sh = (y1 - sy).min(1.0);
                                let dmy = (sy + sh * 0.5) - cy;
                                let span = r2 - dmy * dmy;
                                if span > 0.0 {
                                    let max_dx = span.sqrt();
                                    let sx0 = x0.max(cx - max_dx);
                                    let sx1 = x1.min(cx + max_dx);
                                    if sx1 > sx0 {
                                        window.paint_quad(fill(Bounds::new(point(px(sx0), px(sy)), size(px(sx1 - sx0), px(sh))), col));
                                    }
                                }
                                sy += sh;
                            }
                        }
                    }
                }
                // Center pixel target reticle
                let rx = ox + half as f32 * cell;
                let ry = oy + half as f32 * cell;
                window.paint_quad(fill(Bounds::new(point(px(rx), px(ry)), size(px(cell), px(1.0))), center_reticle));
                window.paint_quad(fill(Bounds::new(point(px(rx), px(ry + cell - 1.0)), size(px(cell), px(1.0))), center_reticle));
                window.paint_quad(fill(Bounds::new(point(px(rx), px(ry)), size(px(1.0), px(cell))), center_reticle));
                window.paint_quad(fill(Bounds::new(point(px(rx + cell - 1.0), px(ry)), size(px(1.0), px(cell))), center_reticle));
            },
        )
        .absolute()
        .left_0()
        .top_0()
        .size(px(diam));
        let loupe = div()
            .absolute()
            .left(px(lx))
            .top(px(ly))
            .size(px(diam))
            .rounded_full()
            .child(loupe_canvas)
            .child(
                div()
                    .absolute()
                    .left_0()
                    .top_0()
                    .size(px(diam))
                    .rounded_full()
                    .border_2()
                    .border_color(ring_col),
            );
        let badge = div()
            .absolute()
            .left(px(lx + (diam - 88.0) / 2.0))
            .top(px(ly + diam + 6.0))
            .w(px(88.0))
            .h(px(22.0))
            .rounded(px(6.0))
            .bg(hsla(0., 0., 0.1, 0.92))
            .border_1()
            .border_color(hsla(0., 0., 1., 0.2))
            .flex()
            .items_center()
            .justify_center()
            .gap(px(6.0))
            .child(div().size(px(10.0)).rounded(px(2.0)).bg(hsla_of(center_c, 1.0)).border_1().border_color(hsla(0., 0., 1., 0.5)))
            .child(div().text_size(px(11.0)).font_weight(FontWeight::MEDIUM).text_color(hsla(0., 0., 1., 0.95)).child(hex_label));
        inner = inner.child(loupe).child(badge);
    }
    // 5. Brief 0.9s Micro-HUD pill near cursor for Zone-Aware wheel styling feedback
    if let Some((hud_txt, at_time)) = &doc.wheel_hud
        && at_time.elapsed().as_millis() < 900
        && let Some(hp) = a.hover_pos
        && m.rect.contains(hp.0.round() as i32, hp.1.round() as i32)
    {
        let p = lp(&m, hp);
        let hx = (p.x.to_f64() as f32 + 16.0).clamp(4.0, (win_w - 110.0).max(4.0));
        let hy = (p.y.to_f64() as f32 - 30.0).clamp(4.0, (win_h - 28.0).max(4.0));
        let alpha = (1.0 - at_time.elapsed().as_secs_f32() / 0.9).clamp(0.0, 1.0);
        inner = inner.child(
            div()
                .absolute()
                .left(px(hx))
                .top(px(hy))
                .h(px(22.0))
                .px(px(8.0))
                .rounded(px(6.0))
                .bg(hsla(0., 0., 0.08, 0.88 * alpha))
                .border_1()
                .border_color(hsla(0., 0., 1., 0.22 * alpha))
                .flex()
                .items_center()
                .text_size(px(11.0))
                .font_weight(FontWeight::MEDIUM)
                .text_color(hsla(0., 0., 1., 0.96 * alpha))
                .whitespace_nowrap()
                .child(hud_txt.clone()),
        );
    }
    div().absolute().left(px(sx)).top(px(sy)).w(px(sw)).h(px(sh)).overflow_hidden().child(inner)
}

/// The handles of the snip's rectangle (drawn over everything, outside the clip) in this window.
pub fn sel_handles(doc: &Doc, m: Monitor, accent: Hsla) -> Vec<Div> {
    use model::Handle;
    handle_points(doc.sel_f())
        .into_iter()
        .map(|(h, p)| {
            let at = lp(&m, p);
            let (hw, hh, rad) = match h {
                Handle::NW | Handle::NE | Handle::SW | Handle::SE => (9.0, 9.0, 4.5),
                Handle::N | Handle::S => (12.0, 6.0, 3.0),
                Handle::E | Handle::W => (6.0, 12.0, 3.0),
            };
            div()
                .absolute()
                .left(at.x - px(hw * 0.5))
                .top(at.y - px(hh * 0.5))
                .w(px(hw))
                .h(px(hh))
                .rounded(px(rad))
                .bg(hsla(0., 0., 1., 1.))
                .border_1()
                .border_color(accent)
        })
        .collect()
}

fn path_of(points: &[Point<Pixels>], closed: bool, width: f32) -> Option<Path> {
    let mut b = PathBuilder::stroke(px(width));
    b.add_polygon(points, closed);
    b.build().ok()
}

fn paint(f: &Paintable, _bounds: Bounds<Pixels>, window: &mut Window) {
    let m = f.m;
    let s = if m.scale > 0.0 { m.scale } else { 1.0 };
    let sel = FRect::of(f.sel);
    let sel_b = lrect(&m, sel);
    // the outline of the snip: dashed with subtle visual rounding (exported image remains sharp rectangular)
    window.paint_quad(outline(sel_b, f.accent, BorderStyle::Dashed).corner_radii(px(6.)));
    window.with_content_mask(Some(ContentMask { bounds: sel_b }), |window| {
        if f.connect_steps {
            let all: Vec<Item> = f.items.iter().chain(f.draft.iter()).cloned().collect();
            let sw = if f.connect_width.is_finite() { f.connect_width.max(1.0) } else { 2.0 };
            for (start, end, color, _auto_w) in model::step_connectors(&all) {
                let col = hsla_of(color, 1.0);
                let end_shape = model::arrow_shape_scaled(start, end, sw, f.connect_arrow_scale);
                let start_shape = model::arrow_shape_scaled(end, start, sw, f.connect_arrow_scale);
                let sa = if f.connect_head.has_start() && f.connect_shape == ArrowShape::Filled { start_shape.shaft_end } else { start };
                let sb = if f.connect_head.has_end() && f.connect_shape == ArrowShape::Filled { end_shape.shaft_end } else { end };
                paint_patterned_scaled(window, &m, &[sa, sb], false, f.connect_style, sw, f.connect_dash_scale, col, s);
                if f.connect_head.has_end() {
                    paint_arrow_head_ex(window, &m, start, end, sw, f.connect_arrow_scale, col, f.connect_shape, s);
                }
                if f.connect_head.has_start() {
                    paint_arrow_head_ex(window, &m, end, start, sw, f.connect_arrow_scale, col, f.connect_shape, s);
                }
            }
        }
        // Background items (`Censor`/`Marker`/`Spotlight`) render below foreground items for reliable click-picking.
        let holes: Vec<FRect> = f.items.iter().chain(f.draft.iter()).filter_map(|i| if let Kind::Spotlight(r) = &i.kind { Some(*r) } else { None }).collect();
        let mut dimmed = holes.is_empty();
        let all_refs: Vec<&Item> = f.items.iter().chain(f.draft.iter()).collect();
        for it in all_refs.iter().copied().filter(|i| i.is_background()).chain(all_refs.iter().copied().filter(|i| !i.is_background())) {
            if !dimmed && matches!(it.kind, Kind::Spotlight(_)) {
                dimmed = true;
                for piece in model::subtract_rects(sel, &holes) {
                    window.paint_quad(fill(lrect(&m, piece), hsla(0., 0., 0., SPOTLIGHT_DIM)));
                }
            }
            paint_item(it, &f.m, s, f.patched.contains(&it.id), f.editing == Some(it.id), f.accent, window);
        }
        if let Some(g) = &f.ghost {
            paint_item(g, &f.m, s, false, false, f.accent, window);
        }
        if let Some(sp) = f.snap_indicator {
            let at = lp(&m, sp);
            let r = 7.0;
            window.paint_quad(quad(Bounds::new(point(at.x - px(r), at.y - px(r)), size(px(r * 2.0), px(r * 2.0))), px(r), hsla(0., 0., 1., 0.25), px(2.0), f.accent, BorderStyle::Solid));
            dot(window, at, 2.5, f.accent);
        }
        if let Some(c) = f.crop {
            for piece in model::subtract_rects(sel, &[c]) {
                window.paint_quad(fill(lrect(&m, piece), hsla(0., 0., 0., 0.55)));
            }
            window.paint_quad(outline(lrect(&m, c), f.accent, BorderStyle::Dashed));
        }
        if let Some(hv) = &f.hovered {
            let b = lrect(&m, hv.bounds().inflate(3.0 * f.unit));
            window.paint_quad(outline(b, hsla(0., 0., 1., 0.55), BorderStyle::Dashed));
        }
        if let Some(it) = &f.selected
            && !f.handles_hidden
        {
            let b = lrect(&m, it.bounds());
            window.paint_quad(outline(b, f.accent, BorderStyle::Dashed));
            for (grip, p) in it.grips() {
                let at = lp(&m, p);
                match grip {
                    model::Grip::Edge(h) => {
                        let (hw, hh, rad) = match h {
                            model::Handle::NW | model::Handle::NE | model::Handle::SW | model::Handle::SE => (9.0, 9.0, 4.5),
                            model::Handle::N | model::Handle::S => (12.0, 6.0, 3.0),
                            model::Handle::E | model::Handle::W => (6.0, 12.0, 3.0),
                        };
                        window.paint_quad(quad(Bounds::new(point(at.x - px(hw * 0.5), at.y - px(hh * 0.5)), size(px(hw), px(hh))), px(rad), hsla(0., 0., 1., 1.), px(1.), f.accent, BorderStyle::Solid));
                    }
                    model::Grip::Move => {
                        let r = 5.0;
                        window.paint_quad(quad(Bounds::new(point(at.x - px(r), at.y - px(r)), size(px(r * 2.0), px(r * 2.0))), px(r), hsla(0., 0., 1., 1.), px(1.5), f.accent, BorderStyle::Solid));
                        dot(window, at, 1.5, f.accent);
                    }
                    model::Grip::Start | model::Grip::End | model::Grip::Node(_) => {
                        let r = 4.5;
                        window.paint_quad(quad(Bounds::new(point(at.x - px(r), at.y - px(r)), size(px(r * 2.0), px(r * 2.0))), px(r), hsla(0., 0., 1., 1.), px(1.), f.accent, BorderStyle::Solid));
                    }
                }
            }
        }
    });
}

fn paint_patterned(window: &mut Window, m: &Monitor, pts: &[model::PtF], closed: bool, style: StrokeStyle, width: f32, col: Hsla, s: f32) {
    paint_patterned_scaled(window, m, pts, closed, style, width, 1.0, col, s);
}

fn paint_patterned_scaled(window: &mut Window, m: &Monitor, pts: &[model::PtF], closed: bool, style: StrokeStyle, width: f32, dash_scale: f32, col: Hsla, s: f32) {
    let w = width / s;
    for seg in model::patterned_polyline_scaled(pts, closed, style, width, dash_scale) {
        let lpts: Vec<Point<Pixels>> = seg.iter().map(|p| lp(m, *p)).collect();
        if style == StrokeStyle::Dot {
            // Paint crisp 1:1 round dots without elongated segment spans.
            if let Some(&first) = lpts.first() {
                dot(window, first, w / 2.0, col);
            }
            continue;
        }
        if let Some(p) = path_of(&lpts, false, w) {
            window.paint_path(p, col);
        }
        if style == StrokeStyle::Solid && closed {
            // Cap every corner vertex with a round disc so closed polygons never show miter/V gaps.
            for &pt in &lpts {
                dot(window, pt, w * 0.5, col);
            }
        }
    }
}

fn paint_arrow_head_ex(window: &mut Window, m: &Monitor, from: model::PtF, to: model::PtF, width: f32, arrow_scale: f32, col: Hsla, head_shape: ArrowShape, s: f32) {
    let shape = model::arrow_shape_scaled(from, to, width, arrow_scale);
    match head_shape {
        ArrowShape::Open => {
            let w = width / s;
            for wing in [shape.left, shape.right] {
                if let Some(p) = path_of(&[lp(m, wing), lp(m, shape.tip)], false, w) {
                    window.paint_path(p, col);
                }
                dot(window, lp(m, wing), w / 2.0, col);
            }
            dot(window, lp(m, shape.tip), w / 2.0, col);
        }
        ArrowShape::Filled => {
            let mut pb = PathBuilder::fill();
            pb.add_polygon(&[lp(m, shape.tip), lp(m, shape.left), lp(m, shape.right)], true);
            if let Ok(p) = pb.build() {
                window.paint_path(p, col);
            }
        }
        ArrowShape::Dot => {
            let r = (width.max(2.0) * 1.45 * arrow_scale.clamp(0.5, 2.5)).max(3.5) / s;
            dot(window, lp(m, to), r, col);
        }
        ArrowShape::Diamond => {
            let (dx, dy) = (to.0 - from.0, to.1 - from.1);
            let len = (dx * dx + dy * dy).sqrt().max(1e-3);
            let (ux, uy) = (dx / len, dy / len);
            let sc = arrow_scale.clamp(0.5, 2.5);
            let half = (width.max(2.0) * 1.55 * sc).max(4.5);
            let center = (to.0 - ux * half, to.1 - uy * half);
            let pts = [
                lp(m, (center.0 + ux * half, center.1 + uy * half)),
                lp(m, (center.0 - uy * half, center.1 + ux * half)),
                lp(m, (center.0 - ux * half, center.1 - uy * half)),
                lp(m, (center.0 + uy * half, center.1 - ux * half)),
            ];
            let mut pb = PathBuilder::fill();
            pb.add_polygon(&pts, true);
            if let Ok(p) = pb.build() {
                window.paint_path(p, col);
            }
        }
    }
}

fn paint_arrow_head_scaled(window: &mut Window, m: &Monitor, from: model::PtF, to: model::PtF, width: f32, arrow_scale: f32, col: Hsla, open: bool, s: f32) {
    paint_arrow_head_ex(window, m, from, to, width, arrow_scale, col, if open { ArrowShape::Open } else { ArrowShape::Filled }, s);
}

fn paint_soft_shadow_box(window: &mut Window, b: Bounds<Pixels>, cr: Pixels, blur: f32, sh_alpha: f32, s: f32) {
    let bl = if blur.is_finite() { blur.clamp(0.0, 20.0) / s } else { SHADOW_BLUR_DEFAULT / s };
    let a = if sh_alpha.is_finite() { sh_alpha.clamp(0.0, 0.85) } else { SHADOW_OPACITY_DEFAULT };
    let ox = px(2.0 / s);
    let oy = px(3.0 / s);
    for (frac, w) in [(0.0, 0.30), (0.25, 0.24), (0.50, 0.19), (0.78, 0.15), (1.10, 0.12)] {
        let pad = px(bl * frac);
        let sb = Bounds::new(point(b.origin.x + ox - pad, b.origin.y + oy - pad), size(b.size.width + pad * 2.0, b.size.height + pad * 2.0));
        window.paint_quad(fill(sb, hsla(0., 0., 0., a * w)).corner_radii(cr + pad));
    }
}

fn paint_soft_shadow_poly(window: &mut Window, lpts: &[Point<Pixels>], blur: f32, sh_alpha: f32, s: f32) {
    if lpts.len() < 3 {
        return;
    }
    let bl = if blur.is_finite() { blur.clamp(0.0, 20.0) / s } else { SHADOW_BLUR_DEFAULT / s };
    let a = if sh_alpha.is_finite() { sh_alpha.clamp(0.0, 0.85) } else { SHADOW_OPACITY_DEFAULT };
    let spts: Vec<Point<Pixels>> = lpts.iter().map(|p| point(p.x + px(2.0 / s), p.y + px(3.0 / s))).collect();
    for (frac, w) in [(0.0, 0.30), (0.25, 0.24), (0.50, 0.19), (0.78, 0.15), (1.10, 0.12)] {
        if frac <= 0.01 {
            let mut pb = PathBuilder::fill();
            pb.add_polygon(&spts, true);
            if let Ok(p) = pb.build() {
                window.paint_path(p, hsla(0., 0., 0., a * w));
            }
        } else if let Some(p) = path_of(&spts, true, bl * frac * 2.0) {
            window.paint_path(p, hsla(0., 0., 0., a * w));
        }
    }
}

fn paint_arrow_head(window: &mut Window, m: &Monitor, from: model::PtF, to: model::PtF, width: f32, col: Hsla, open: bool, s: f32) {
    paint_arrow_head_scaled(window, m, from, to, width, 1.0, col, open, s);
}

#[allow(clippy::too_many_arguments)]
fn paint_box_styled(window: &mut Window, m: &Monitor, s: f32, r: FRect, radius: f32, fill_style: FillStyle, color: Color, op: f32, border_color: Option<Color>, border_width: f32, border_style: StrokeStyle, dash_scale: f32, shadow: bool, shadow_opacity: f32, shadow_blur: f32) {
    let b = lrect(m, r);
    let max_cr = (b.size.width.min(b.size.height).to_f64() as f32) / 2.0;
    let cr = px(if radius.is_finite() && s.is_finite() && s > 0.0 && max_cr.is_finite() { (radius / s).clamp(0.0, max_cr) } else { 0.0 });
    if shadow {
        paint_soft_shadow_box(window, b, cr, shadow_blur, shadow_opacity * op, s);
    }
    match fill_style {
        FillStyle::Solid => {
            window.paint_quad(fill(b, hsla_of(color, op)).corner_radii(cr));
            if border_width > 0.1 {
                let bc = hsla_of(border_color.unwrap_or(color.contrast()), op);
                if border_style == StrokeStyle::Solid {
                    window.paint_quad(quad(b, cr, hsla(0., 0., 0., 0.), px(border_width / s), bc, BorderStyle::Solid));
                } else {
                    paint_patterned_scaled(window, m, &model::rounded_rect_points(r, radius), true, border_style, border_width, dash_scale, bc, s);
                }
            }
        }
        FillStyle::Dim => {
            window.paint_quad(fill(b, hsla(0., 0., 0., DIM_ALPHA * op)).corner_radii(cr));
            let bw = if border_width.is_finite() && border_width > 0.1 { border_width } else { 2.0 };
            let bc = hsla_of(border_color.unwrap_or(color), op);
            if border_style == StrokeStyle::Solid {
                window.paint_quad(quad(b, cr, hsla(0., 0., 0., 0.), px(bw / s), bc, BorderStyle::Solid));
            } else {
                paint_patterned_scaled(window, m, &model::rounded_rect_points(r, radius), true, border_style, bw, dash_scale, bc, s);
            }
        }
        FillStyle::Blur => {
            let bw = if border_width.is_finite() && border_width > 0.1 { border_width } else { 2.0 };
            let bc = hsla_of(border_color.unwrap_or(color), op);
            if border_style == StrokeStyle::Solid {
                window.paint_quad(quad(b, cr, hsla(0., 0., 0., 0.), px(bw / s), bc, BorderStyle::Solid));
            } else {
                paint_patterned_scaled(window, m, &model::rounded_rect_points(r, radius), true, border_style, bw, dash_scale, bc, s);
            }
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn paint_poly_styled(window: &mut Window, m: &Monitor, s: f32, pts: &[model::PtF], fill_style: FillStyle, color: Color, op: f32, border_color: Option<Color>, border_width: f32, border_style: StrokeStyle, dash_scale: f32, shadow: bool, shadow_opacity: f32, shadow_blur: f32) {
    if pts.len() < 3 {
        return;
    }
    let lpts: Vec<Point<Pixels>> = pts.iter().map(|p| lp(m, *p)).collect();
    if shadow {
        paint_soft_shadow_poly(window, &lpts, shadow_blur, shadow_opacity * op, s);
    }
    match fill_style {
        FillStyle::Solid => {
            let mut pb = PathBuilder::fill();
            pb.add_polygon(&lpts, true);
            if let Ok(p) = pb.build() {
                window.paint_path(p, hsla_of(color, op));
            }
            if border_width > 0.1 {
                let bc = hsla_of(border_color.unwrap_or(color.contrast()), op);
                paint_patterned_scaled(window, m, pts, true, border_style, border_width, dash_scale, bc, s);
            }
        }
        FillStyle::Dim => {
            let mut pb = PathBuilder::fill();
            pb.add_polygon(&lpts, true);
            if let Ok(p) = pb.build() {
                window.paint_path(p, hsla(0., 0., 0., DIM_ALPHA * op));
            }
            let bw = if border_width.is_finite() && border_width > 0.1 { border_width } else { 2.0 };
            paint_patterned_scaled(window, m, pts, true, border_style, bw, dash_scale, hsla_of(border_color.unwrap_or(color), op), s);
        }
        FillStyle::Blur => {
            let bw = if border_width.is_finite() && border_width > 0.1 { border_width } else { 2.0 };
            paint_patterned_scaled(window, m, pts, true, border_style, bw, dash_scale, hsla_of(border_color.unwrap_or(color), op), s);
        }
    }
}

fn paint_item(it: &Item, m: &Monitor, s: f32, patched: bool, editing: bool, accent: Hsla, window: &mut Window) {
    let op = if it.opacity.is_finite() { it.opacity.clamp(0.10, 1.0) } else { 1.0 };
    let col = hsla_of(it.color, op);
    let sh_col = hsla(0., 0., 0., (it.shadow_opacity * op).clamp(0.0, 0.85));
    let w = it.width / s;
    let shift = |p: model::PtF| (p.0 + 2.0, p.1 + 3.0);
    match &it.kind {
        Kind::Line { a, b, nodes, curve, head, head_shape, arrow_scale, style, dash_scale } => {
            let mut pts = model::sample_curve_mode(*a, nodes, *b, *curve);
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
                if it.shadow {
                    let spts: Vec<_> = pts.iter().map(|p| shift(*p)).collect();
                    let sa = (it.shadow_opacity * op).clamp(0.0, 0.85);
                    paint_patterned_scaled(window, m, &spts, false, *style, it.width + it.shadow_blur * 0.9, *dash_scale, hsla(0., 0., 0., sa * 0.28), s);
                    paint_patterned_scaled(window, m, &spts, false, *style, it.width, *dash_scale, hsla(0., 0., 0., sa * 0.55), s);
                }
                paint_patterned_scaled(window, m, &pts, false, *style, it.width, *dash_scale, col, s);
                if *style == StrokeStyle::Solid && !head.has_start() {
                    dot(window, lp(m, p0), w / 2.0, col);
                }
                if *style == StrokeStyle::Solid && !head.has_end() {
                    dot(window, lp(m, pn), w / 2.0, col);
                }
                let draw_heads = |window: &mut Window, off: model::PtF, c: Hsla| {
                    let sh = |p: model::PtF| (p.0 + off.0, p.1 + off.1);
                    if head.has_end() {
                        paint_arrow_head_ex(window, m, sh(pprev), sh(pn), it.width, *arrow_scale, c, *head_shape, s);
                    }
                    if head.has_start() {
                        paint_arrow_head_ex(window, m, sh(p1), sh(p0), it.width, *arrow_scale, c, *head_shape, s);
                    }
                };
                if it.shadow && *head != ArrowEnds::None {
                    draw_heads(window, (2.0, 3.0), hsla(0., 0., 0., (it.shadow_opacity * op * 0.65).clamp(0.0, 0.85)));
                }
                draw_heads(window, (0.0, 0.0), col);
            }
        }
        Kind::Arrow { a, b, head, head_shape, arrow_scale, style, dash_scale, text, text_size, font, align, .. } => {
            let segs = if let Some(lay) = model::arrow_text_layout_ex(*a, *b, *head, *head_shape, *arrow_scale, it.width, text, *text_size, *font, *align) {
                lay.shaft_segments
            } else {
                let sa = if head.has_start() { model::arrow_shaft_inset(*b, *a, it.width, *arrow_scale, *head_shape) } else { *a };
                let sb = if head.has_end() { model::arrow_shaft_inset(*a, *b, it.width, *arrow_scale, *head_shape) } else { *b };
                vec![(sa, sb)]
            };
            for (sa, sb) in segs {
                if it.shadow {
                    let sha = (it.shadow_opacity * op).clamp(0.0, 0.85);
                    paint_patterned_scaled(window, m, &[shift(sa), shift(sb)], false, *style, it.width + it.shadow_blur * 0.9, *dash_scale, hsla(0., 0., 0., sha * 0.28), s);
                    paint_patterned_scaled(window, m, &[shift(sa), shift(sb)], false, *style, it.width, *dash_scale, hsla(0., 0., 0., sha * 0.55), s);
                }
                paint_patterned_scaled(window, m, &[sa, sb], false, *style, it.width, *dash_scale, col, s);
            }
            if *style == StrokeStyle::Solid && !head.has_start() {
                dot(window, lp(m, *a), w / 2.0, col);
            }
            if *style == StrokeStyle::Solid && !head.has_end() {
                dot(window, lp(m, *b), w / 2.0, col);
            }
            let draw_heads = |window: &mut Window, oa: model::PtF, ob: model::PtF, c: Hsla| {
                if head.has_end() {
                    paint_arrow_head_ex(window, m, oa, ob, it.width, *arrow_scale, c, *head_shape, s);
                }
                if head.has_start() {
                    paint_arrow_head_ex(window, m, ob, oa, it.width, *arrow_scale, c, *head_shape, s);
                }
            };
            if it.shadow && *head != ArrowEnds::None {
                draw_heads(window, shift(*a), shift(*b), hsla(0., 0., 0., (it.shadow_opacity * op * 0.65).clamp(0.0, 0.85)));
            }
            draw_heads(window, *a, *b, col);
        }
        Kind::Rect { r, shape, sides, radius, style, dash_scale, fill: rect_fill } => {
            if let Some(fill_style) = rect_fill {
                match shape {
                    ShapeKind::Rect => paint_box_styled(window, m, s, *r, *radius, *fill_style, it.color, op, Some(it.color), it.width, *style, *dash_scale, it.shadow, it.shadow_opacity, it.shadow_blur),
                    _ => {
                        let pts = model::shape_points_with_sides(*r, *shape, *sides, *radius);
                        paint_poly_styled(window, m, s, &pts, *fill_style, it.color, op, Some(it.color), it.width, *style, *dash_scale, it.shadow, it.shadow_opacity, it.shadow_blur);
                    }
                }
            } else if *shape == ShapeKind::Rect && *style == StrokeStyle::Solid {
                let b = lrect(m, r.inflate(it.width / 2.0));
                let max_cr = b.size.width.min(b.size.height).to_f64() as f32 / 2.0;
                let cr = px(if radius.is_finite() && s.is_finite() && s > 0.0 && max_cr.is_finite() { (*radius / s).clamp(0.0, max_cr) } else { 0.0 });
                if it.shadow {
                    let sb = Bounds::new(point(b.origin.x + px(3.0 / s), b.origin.y + px(4.0 / s)), b.size);
                    window.paint_quad(quad(sb, cr, hsla(0., 0., 0., 0.), px(w), sh_col, BorderStyle::Solid));
                }
                window.paint_quad(quad(b, cr, hsla(0., 0., 0., 0.), px(w), col, BorderStyle::Solid));
            } else {
                let pts = model::shape_points_with_sides(*r, *shape, *sides, *radius);
                if it.shadow {
                    let spts: Vec<_> = pts.iter().map(|p| shift(*p)).collect();
                    paint_patterned_scaled(window, m, &spts, true, *style, it.width, *dash_scale, sh_col, s);
                }
                paint_patterned_scaled(window, m, &pts, true, *style, it.width, *dash_scale, col, s);
            }
        }
        Kind::Ellipse { r, style } => {
            let (cx, cy) = ((r.l + r.r) / 2.0, (r.t + r.b) / 2.0);
            let (rx, ry) = (r.width() / 2.0, r.height() / 2.0);
            let n = 96;
            let pts: Vec<model::PtF> = (0..n)
                .map(|i| {
                    let a = i as f32 / n as f32 * std::f32::consts::TAU;
                    (cx + rx * a.cos(), cy + ry * a.sin())
                })
                .collect();
            if it.shadow {
                let spts: Vec<_> = pts.iter().map(|p| shift(*p)).collect();
                paint_patterned(window, m, &spts, true, *style, it.width, sh_col, s);
            }
            paint_patterned(window, m, &pts, true, *style, it.width, col, s);
        }
        Kind::Pencil { pts: v, smooth, style, head, head_shape, arrow_scale, dash_scale } => {
            let sp = model::smooth_polyline(v, *smooth);
            if *style == StrokeStyle::Solid && sp.len() <= 2 {
                if it.shadow {
                    let spts: Vec<_> = sp.iter().map(|p| shift(*p)).collect();
                    freehand(window, m, &spts, w, sh_col);
                }
                freehand(window, m, &sp, w, col);
            } else {
                if it.shadow {
                    let spts: Vec<_> = sp.iter().map(|p| shift(*p)).collect();
                    paint_patterned_scaled(window, m, &spts, false, *style, it.width, *dash_scale, sh_col, s);
                }
                paint_patterned_scaled(window, m, &sp, false, *style, it.width, *dash_scale, col, s);
            }
            if sp.len() >= 2 && *head != ArrowEnds::None {
                let n = sp.len();
                if head.has_end() {
                    paint_arrow_head_ex(window, m, sp[n - 2], sp[n - 1], it.width, *arrow_scale, col, *head_shape, s);
                }
                if head.has_start() {
                    paint_arrow_head_ex(window, m, sp[1], sp[0], it.width, *arrow_scale, col, *head_shape, s);
                }
            }
        }
        Kind::Marker(v) => freehand_ex(window, m, v, w * MARKER_FACTOR, hsla_of(it.color, MARKER_ALPHA * op), false),
        Kind::Number { at, shape, radius, fill, border_color, border_width, border_style, dash_scale, arrow, label, label_ext, .. } => {
            let pill = model::step_label_pill(*at, it.width, label, *label_ext, editing);
            let unified = arrow.and_then(|tip| model::number_unified_contour(*at, it.width, *shape, *radius, pill, tip));
            if let Some(ref upts) = unified {
                // Single unified silhouette + border wraps badge and tail seamlessly (soft shadow below everything).
                paint_poly_styled(window, m, s, upts, *fill, it.color, op, *border_color, *border_width, *border_style, *dash_scale, it.shadow, it.shadow_opacity, it.shadow_blur);
            } else {
                if let Some(tip) = arrow
                    && ((tip.0 - at.0).powi(2) + (tip.1 - at.1).powi(2)).sqrt() > it.width
                    && let Some(tri) = model::tail_triangle(*at, *tip, it.width * 0.58)
                {
                    let tail_fill = match fill {
                        FillStyle::Solid => col,
                        FillStyle::Dim => hsla(0., 0., 0., DIM_ALPHA * op),
                        FillStyle::Blur => hsla(0., 0., 0., 0.0),
                    };
                    if it.shadow {
                        let spts = vec![lp(m, tri[0]), lp(m, tri[1]), lp(m, tri[2])];
                        paint_soft_shadow_poly(window, &spts, it.shadow_blur, it.shadow_opacity * op, s);
                    }
                    if *fill != FillStyle::Blur {
                        let mut pb = PathBuilder::fill();
                        pb.add_polygon(&[lp(m, tri[0]), lp(m, tri[1]), lp(m, tri[2])], true);
                        if let Ok(p) = pb.build() {
                            window.paint_path(p, tail_fill);
                        }
                    }
                }
                if let Some(pill) = pill {
                    paint_box_styled(window, m, s, pill, it.width, *fill, it.color, op, *border_color, *border_width, *border_style, *dash_scale, it.shadow, it.shadow_opacity, it.shadow_blur);
                } else {
                    match shape {
                        StepShape::Circle => {
                            let b = FRect { l: at.0 - it.width, t: at.1 - it.width, r: at.0 + it.width, b: at.1 + it.width };
                            paint_box_styled(window, m, s, b, it.width, *fill, it.color, op, *border_color, *border_width, *border_style, *dash_scale, it.shadow, it.shadow_opacity, it.shadow_blur);
                        }
                        StepShape::Square => {
                            let b = FRect { l: at.0 - it.width, t: at.1 - it.width, r: at.0 + it.width, b: at.1 + it.width };
                            paint_box_styled(window, m, s, b, *radius, *fill, it.color, op, *border_color, *border_width, *border_style, *dash_scale, it.shadow, it.shadow_opacity, it.shadow_blur);
                        }
                        StepShape::Diamond | StepShape::Triangle => {
                            let pts = model::step_shape_points(*at, it.width, *shape);
                            paint_poly_styled(window, m, s, &pts, *fill, it.color, op, *border_color, *border_width, *border_style, *dash_scale, it.shadow, it.shadow_opacity, it.shadow_blur);
                        }
                    }
                }
            }
        }
        Kind::Censor { r, .. } => {
            if !patched {
                // while it is dragged: a frame (the picture is made when the button comes up)
                let b = lrect(m, *r);
                window.paint_quad(fill(b, hsla(0., 0., 0., 0.35)));
                window.paint_quad(outline(b, accent, BorderStyle::Dashed));
            }
        }
        Kind::Spotlight(r) => {
            // (its dim is painted for all of them together; the frame shows where this one is)
            window.paint_quad(outline(lrect(m, *r), hsla(0., 0., 1., 0.7), BorderStyle::Dashed));
        }
        Kind::Text { at, ext, box_width, box_height, tail, boxed, frame, radius, fill, border_color, border_width, border_style, dash_scale, .. } if *boxed || frame.is_boxed() || tail.is_some() => {
            let box_r = model::text_callout_box_sized(*at, *ext, *box_width, *box_height, it.width);
            let pts = model::text_callout_unified_contour(box_r, *frame, *radius, *tail);
            // Single unified silhouette + border wraps box/bubble and tail seamlessly (no Dim/Blur overlap).
            paint_poly_styled(window, m, s, &pts, *fill, it.color, op, *border_color, *border_width, *border_style, *dash_scale, it.shadow, it.shadow_opacity, it.shadow_blur);
        }
        Kind::Text { .. } => {}
        Kind::Cursor { at, style } => {
            if crate::snip::cursors::get(*style).is_some() {
                // Authentic OS cursor bitmap is rendered in `layer()` via GPUI `img()`.
                return;
            }
            let (polys, segs) = model::cursor_polygons(*at, it.width, *style);
            let bw = if it.width.is_finite() && s.is_finite() && s > 0.0 { (it.width * 0.055).clamp(1.2, 3.0) / s } else { 2.0 };
            let white = hsla(0., 0., 1., op);
            let dark = hsla(0., 0., 0.06, op);
            for poly in &polys {
                if it.shadow {
                    let spts: Vec<_> = poly.iter().map(|p| lp(m, shift(*p))).collect();
                    let mut pb = PathBuilder::fill();
                    pb.add_polygon(&spts, true);
                    if let Ok(p) = pb.build() {
                        window.paint_path(p, sh_col);
                    }
                }
                let lpts: Vec<_> = poly.iter().map(|p| lp(m, *p)).collect();
                let mut pb = PathBuilder::fill();
                pb.add_polygon(&lpts, true);
                if let Ok(p) = pb.build() {
                    window.paint_path(p, white);
                }
                if let Some(p) = path_of(&lpts, true, bw) {
                    window.paint_path(p, dark);
                }
            }
            for (s0, s1) in segs {
                if it.shadow && let Some(p) = path_of(&[lp(m, shift(s0)), lp(m, shift(s1))], false, bw * 2.2) {
                    window.paint_path(p, sh_col);
                }
                if let Some(p) = path_of(&[lp(m, s0), lp(m, s1)], false, bw * 2.2) {
                    window.paint_path(p, dark);
                }
                if let Some(p) = path_of(&[lp(m, s0), lp(m, s1)], false, bw * 1.1) {
                    window.paint_path(p, white);
                }
            }
        }
    }
}

fn dot(window: &mut Window, c: Point<Pixels>, r: f32, col: Hsla) {
    let r = px(r.max(0.5));
    window.paint_quad(fill(Bounds::new(point(c.x - r, c.y - r), size(r * 2.0, r * 2.0)), col).corner_radii(r));
}

/// A freehand line through the middle of each segment, the curve the file draws.
fn freehand(window: &mut Window, m: &Monitor, v: &[model::PtF], w: f32, col: Hsla) {
    freehand_ex(window, m, v, w, col, true);
}

fn freehand_ex(window: &mut Window, m: &Monitor, v: &[model::PtF], w: f32, col: Hsla, end_dots: bool) {
    match v {
        [] => {}
        [only] => dot(window, lp(m, *only), w / 2.0, col),
        [a, b] => {
            if let Some(p) = path_of(&[lp(m, *a), lp(m, *b)], false, w) {
                window.paint_path(p, col);
            }
            if end_dots {
                dot(window, lp(m, *a), w / 2.0, col);
                dot(window, lp(m, *b), w / 2.0, col);
            }
        }
        _ => {
            let mut pb = PathBuilder::stroke(px(w));
            pb.move_to(lp(m, v[0]));
            for i in 1..v.len() - 1 {
                let mid = ((v[i].0 + v[i + 1].0) / 2.0, (v[i].1 + v[i + 1].1) / 2.0);
                pb.curve_to(lp(m, mid), lp(m, v[i]));
            }
            pb.line_to(lp(m, v[v.len() - 1]));
            if let Ok(p) = pb.build() {
                window.paint_path(p, col);
            }
            if end_dots {
                dot(window, lp(m, v[0]), w / 2.0, col);
                dot(window, lp(m, v[v.len() - 1]), w / 2.0, col);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    // (explicit names: a glob would bring in the toolkit's `test` attribute)
    use std::sync::Arc;

    use super::{Annot, CensorMode, FRect, Kind, Rect, Source};
    use crate::annot::model::Tool;
    use crate::snip::frame::Frame;

    fn sources() -> Vec<Source> {
        // 40 x 40 picture whose pixel (x, y) is (x * 6, y * 6, 5) in B G R
        let mut f = Frame::filled(40, 40, [0, 0, 5, 255]);
        for y in 0..40usize {
            for x in 0..40usize {
                let i = (y * 40 + x) * 4;
                f.bgra[i] = (x * 6) as u8;
                f.bgra[i + 1] = (y * 6) as u8;
            }
        }
        vec![Source::from_frame(Rect::new(100, 100, 140, 140), f).unwrap()]
    }

    fn censor_item(a: &mut Annot, r: FRect, mode: CensorMode) -> u32 {
        a.doc.tool = Tool::Censor;
        let mut it = a.doc.new_item(Kind::Censor { r, mode, radius: 0.0 });
        it.width = 4.0;
        a.doc.add(it)
    }

    #[test]
    fn a_censor_gets_a_preview_made_by_the_same_code_as_the_file_and_it_follows_the_item() {
        let src = sources();
        let mut a = Annot::new(Rect::new(100, 100, 140, 140), Rect::new(0, 0, 500, 500), 1.0);
        let id = censor_item(&mut a, FRect { l: 108.0, t: 108.0, r: 124.0, b: 120.0 }, CensorMode::Pixelate);
        a.refresh_patches(&src);
        let p = a.patches.get(&id).expect("a preview");
        assert_eq!(p.key.rect, Rect::new(108, 108, 124, 120));
        let bytes = p.image.as_bytes(0).unwrap();
        assert_eq!(bytes.len(), 16 * 12 * 4);
        // blocks of 4: the first block (picture x 8..12, y 8..12) averages to b = (8+9+10+11)/4*6 = 57, g = 57
        assert_eq!(&bytes[0..3], &[57, 57, 5]);
        assert_eq!(&bytes[3 * 4..3 * 4 + 3], &[57, 57, 5], "the same block");
        // moved: a new preview of the new place; the old one is gone
        let moved = a.doc.item(id).unwrap().moved((4.0, 0.0));
        a.doc.replace_item(id, moved);
        a.refresh_patches(&src);
        assert_eq!(a.patches[&id].key.rect, Rect::new(112, 108, 128, 120));
        // a change of kind makes another picture
        let before = a.patches[&id].image.clone();
        a.doc.set_censor_mode(CensorMode::Solid);
        a.doc.selected = Some(id);
        a.doc.set_censor_mode(CensorMode::Blur);
        a.refresh_patches(&src);
        assert!(!Arc::ptr_eq(&before, &a.patches[&id].image));
        // deleted: forgotten
        a.doc.delete_selected();
        a.refresh_patches(&src);
        assert!(a.patches.is_empty());
    }

    #[test]
    fn a_censor_beyond_the_screen_gets_no_preview_instead_of_a_wrong_one() {
        let src = sources();
        let mut a = Annot::new(Rect::new(100, 100, 140, 140), Rect::new(100, 100, 140, 140), 1.0);
        let id = censor_item(&mut a, FRect { l: 300.0, t: 300.0, r: 320.0, b: 320.0 }, CensorMode::Blur);
        a.refresh_patches(&src);
        assert!(!a.patches.contains_key(&id));
    }
}
