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

use gpui_kit::*;

use super::finish::Source;
use crate::annot::censor;
use crate::annot::gdi_text::FAMILY;
use crate::annot::gesture::Gesture;
use crate::annot::model::{self, CensorMode, Color, Doc, FRect, Item, Kind, LINE_HEIGHT, MARKER_ALPHA, MARKER_FACTOR, SPOTLIGHT_DIM, handle_points};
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
}

struct Patch {
    key: PatchKey,
    image: Arc<RenderImage>,
}

/// The session of annotating one snip.
pub struct Annot {
    pub doc: Doc,
    pub gesture: Gesture,
    pub live: super::ocr_layer::LiveText,
    patches: HashMap<u32, Patch>,
}

impl Annot {
    pub fn new(sel: Rect, limit: Rect, unit: f32) -> Annot {
        Annot { doc: Doc::new(sel, limit, unit, model::STANDARD[0]), gesture: Gesture::default(), live: super::ocr_layer::LiveText::default(), patches: HashMap::new() }
    }

    /// Makes the previews of the censors that have none or a stale one, and forgets those of censors that are gone. Called when a
    /// change is over (not while a drag is going on).
    pub fn refresh_patches(&mut self, sources: &[Source]) {
        let ids: Vec<u32> = self.doc.items.iter().filter(|i| matches!(i.kind, Kind::Censor { .. })).map(|i| i.id).collect();
        self.patches.retain(|id, _| ids.contains(id));
        for it in &self.doc.items {
            let Kind::Censor { r, mode } = &it.kind else { continue };
            let rect = r.to_rect(&self.doc.limit);
            let key = PatchKey { rect, mode: *mode, width: it.width.to_bits(), color: it.color };
            if self.patches.get(&it.id).is_some_and(|p| p.key == key) {
                continue;
            }
            match make_patch(sources, &key, it.width) {
                Some(image) => {
                    self.patches.insert(it.id, Patch { key, image });
                }
                None => {
                    self.patches.remove(&it.id);
                }
            }
        }
    }
}

fn make_patch(sources: &[Source], key: &PatchKey, strength: f32) -> Option<Arc<RenderImage>> {
    let parts: Vec<_> = sources.iter().map(Source::part).collect();
    let mut f = crop_parts(&parts, key.rect)?;
    let (w, h) = (f.width, f.height);
    censor::apply(&mut f.bgra, w, h, Rect::new(0, 0, w as i32, h as i32), key.mode, strength, key.color);
    let buf = image::RgbaImage::from_raw(w, h, f.bgra)?;
    Some(Arc::new(RenderImage::new(vec![image::Frame::new(buf)])))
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
    crop: Option<FRect>,
    selected: Option<Item>,
    editing: Option<u32>,
    accent: Hsla,
    unit: f32,
    /// The ids of the censors whose preview is on show (the others are drawn as a frame).
    patched: Vec<u32>,
    connect_steps: bool,
}

/// The layer for the overlay of monitor `m`: censor previews, shapes, text, the selected item's frame, and the handles of the snip.
pub fn layer(a: &Annot, m: Monitor, win_w: f32, win_h: f32, accent: Hsla) -> impl IntoElement {
    let doc = &a.doc;
    let s = if m.scale > 0.0 { m.scale } else { 1.0 };
    let sel_l = lrect(&m, doc.sel_f());
    let (sx, sy, sw, sh) = (f32::from(sel_l.origin.x), f32::from(sel_l.origin.y), f32::from(sel_l.size.width), f32::from(sel_l.size.height));
    let frame = Paintable {
        m,
        sel: doc.sel,
        items: doc.items.clone(),
        draft: doc.draft.clone(),
        crop: doc.crop_draft,
        selected: doc.selected.and_then(|id| doc.item(id)).cloned(),
        editing: doc.editing,
        accent,
        unit: doc.unit,
        patched: a.patches.keys().copied().collect(),
        connect_steps: doc.connect_steps,
    };
    // the clipped space: children are placed in WINDOW coordinates, the clip moves them back
    let mut inner = div().absolute().left(px(-sx)).top(px(-sy)).w(px(win_w)).h(px(win_h));
    // 1. the censors' pictures, under everything else
    for it in &doc.items {
        if let (Kind::Censor { .. }, Some(p)) = (&it.kind, a.patches.get(&it.id)) {
            // (the picture is of `key.rect`; a part of it beyond the snip's edge is cut by the clip, so it is drawn whole)
            let b = lrect(&m, FRect::of(p.key.rect));
            inner = inner.child(img(p.image.clone()).absolute().left(b.origin.x).top(b.origin.y).w(b.size.width).h(b.size.height).object_fit(ObjectFit::Fill));
        }
    }
    // 2. shapes, dims and handles on a canvas
    inner = inner.child(canvas(|_, _, _| (), move |bounds, _, window, _| paint(&frame, bounds, window)).absolute().left_0().top_0().w(px(win_w)).h(px(win_h)));
    // 3. text and the digits of the markers (text elements)
    let items = doc.items.iter().chain(doc.draft.iter());
    for it in items {
        match &it.kind {
            Kind::Text { at, text, .. } => {
                let editing = doc.editing == Some(it.id);
                let at = lp(&m, *at);
                let em = it.width / s;
                // (the caret is only on the screen)
                let shown = if editing { format!("{text}|") } else { text.clone() };
                inner = inner.child(
                    div()
                        .absolute()
                        .left(at.x)
                        .top(at.y)
                        .font_family(FAMILY)
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_size(px(em))
                        .line_height(px(em * LINE_HEIGHT))
                        .text_color(hsla_of(it.color, 1.0))
                        .whitespace_nowrap()
                        .child(shown),
                );
            }
            Kind::Number { at, n, label, label_ext, .. } => {
                let editing = doc.editing == Some(it.id);
                let c = lp(&m, *at);
                let r = it.width / s;
                inner = inner.child(
                    div()
                        .absolute()
                        .left(c.x - px(r))
                        .top(c.y - px(r))
                        .size(px(2.0 * r))
                        .flex()
                        .items_center()
                        .justify_center()
                        .font_family(FAMILY)
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_size(px(r * 1.15))
                        .text_color(hsla_of(it.color.contrast(), 1.0))
                        .child(n.to_string()),
                );
                if model::step_label_pill(*at, it.width, label, *label_ext, editing).is_some() {
                    let lx = lp(&m, (at.0 + it.width + it.width * 0.35, at.1)).x;
                    let font = model::step_label_font(it.width) / s;
                    let shown = if editing { format!("{label}|") } else { label.clone() };
                    inner = inner.child(
                        div()
                            .absolute()
                            .left(lx)
                            .top(c.y - px(r))
                            .h(px(2.0 * r))
                            .flex()
                            .items_center()
                            .font_family(FAMILY)
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_size(px(font))
                            .text_color(hsla_of(it.color.contrast(), 1.0))
                            .whitespace_nowrap()
                            .child(shown),
                    );
                }
            }
            _ => {}
        }
    }
    if doc.tool == model::Tool::Select && doc.items.is_empty() && a.live.region == Some(doc.sel) {
        for word in a.live.selected_words() {
            let at = lp(&m, (doc.sel.left as f32 + word.x, doc.sel.top as f32 + word.y));
            inner = inner.child(div().absolute().left(at.x).top(at.y)
                .w(px(word.width / s)).h(px(word.height / s))
                .bg(hsla(0.60, 0.90, 0.55, 0.35)));
        }
    }
    div().absolute().left(px(sx)).top(px(sy)).w(px(sw)).h(px(sh)).overflow_hidden().child(inner)
}

/// The handles of the snip's rectangle (drawn over everything, outside the clip) in this window.
pub fn sel_handles(doc: &Doc, m: Monitor, accent: Hsla) -> Vec<Div> {
    handle_points(doc.sel_f())
        .into_iter()
        .map(|(_, p)| {
            let at = lp(&m, p);
            let half = 4.5;
            div().absolute().left(at.x - px(half)).top(at.y - px(half)).size(px(2.0 * half)).rounded(px(2.)).bg(hsla(0., 0., 1., 1.)).border_1().border_color(accent)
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
    // the outline of the snip: painted whole (the window cuts what lies on another monitor)
    window.paint_quad(outline(sel_b, f.accent, BorderStyle::Solid));
    window.with_content_mask(Some(ContentMask { bounds: sel_b }), |window| {
        if f.connect_steps {
            let all: Vec<Item> = f.items.iter().chain(f.draft.iter()).cloned().collect();
            for (start, end, color, w) in model::step_connectors(&all) {
                let col = hsla_of(color, 1.0);
                let shape = model::arrow_shape(start, end, w);
                let lw = w / s;
                for (d0, d1) in model::dashed_segments(start, shape.shaft_end, w * 3.0, w * 2.0) {
                    if let Some(p) = path_of(&[lp(&m, d0), lp(&m, d1)], false, lw) {
                        window.paint_path(p, col);
                    }
                }
                let mut pb = PathBuilder::fill();
                pb.add_polygon(&[lp(&m, shape.tip), lp(&m, shape.left), lp(&m, shape.right)], true);
                if let Ok(p) = pb.build() {
                    window.paint_path(p, col);
                }
            }
        }
        // The dim of the spotlights goes where the lowest spotlight is in the z-order, as in the file: what was drawn before it is
        // dimmed with the picture, what was drawn after it is not. All spotlights are one dim (what is outside every one of them).
        let holes: Vec<FRect> = f.items.iter().chain(f.draft.iter()).filter_map(|i| if let Kind::Spotlight(r) = &i.kind { Some(*r) } else { None }).collect();
        let mut dimmed = holes.is_empty();
        for it in f.items.iter().chain(f.draft.iter()) {
            if !dimmed && matches!(it.kind, Kind::Spotlight(_)) {
                dimmed = true;
                for piece in model::subtract_rects(sel, &holes) {
                    window.paint_quad(fill(lrect(&m, piece), hsla(0., 0., 0., SPOTLIGHT_DIM)));
                }
            }
            paint_item(it, &f.m, s, f.patched.contains(&it.id), f.editing == Some(it.id), f.accent, window);
        }
        if let Some(c) = f.crop {
            for piece in model::subtract_rects(sel, &[c]) {
                window.paint_quad(fill(lrect(&m, piece), hsla(0., 0., 0., 0.55)));
            }
            window.paint_quad(outline(lrect(&m, c), f.accent, BorderStyle::Dashed));
        }
        if let Some(it) = &f.selected {
            let b = lrect(&m, it.bounds().inflate(3.0 * f.unit));
            window.paint_quad(outline(b, f.accent, BorderStyle::Dashed));
            for (_, p) in it.grips() {
                let at = lp(&m, p);
                let h = px(4.5);
                window.paint_quad(quad(Bounds::new(point(at.x - h, at.y - h), size(h * 2.0, h * 2.0)), px(2.), hsla(0., 0., 1., 1.), px(1.), f.accent, BorderStyle::Solid));
            }
        }
    });
}

fn paint_item(it: &Item, m: &Monitor, s: f32, patched: bool, editing: bool, accent: Hsla, window: &mut Window) {
    let col = hsla_of(it.color, 1.0);
    let w = it.width / s;
    match &it.kind {
        Kind::Line { a, b } => {
            if let Some(p) = path_of(&[lp(m, *a), lp(m, *b)], false, w) {
                window.paint_path(p, col);
            }
            // (round caps: a dot at each end, the toolkit's strokes are butt-capped)
            dot(window, lp(m, *a), w / 2.0, col);
            dot(window, lp(m, *b), w / 2.0, col);
        }
        Kind::Arrow { a, b } => {
            let shape = model::arrow_shape(*a, *b, it.width);
            if let Some(p) = path_of(&[lp(m, *a), lp(m, shape.shaft_end)], false, w) {
                window.paint_path(p, col);
            }
            dot(window, lp(m, *a), w / 2.0, col);
            let mut pb = PathBuilder::fill();
            pb.add_polygon(&[lp(m, shape.tip), lp(m, shape.left), lp(m, shape.right)], true);
            if let Ok(p) = pb.build() {
                window.paint_path(p, col);
            }
        }
        Kind::Rect(r) => {
            let b = lrect(m, r.inflate(it.width / 2.0));
            window.paint_quad(quad(b, px(0.), hsla(0., 0., 0., 0.), px(w), col, BorderStyle::Solid));
        }
        Kind::Ellipse(r) => {
            let (cx, cy) = ((r.l + r.r) / 2.0, (r.t + r.b) / 2.0);
            let (rx, ry) = (r.width() / 2.0, r.height() / 2.0);
            let n = 96;
            let pts: Vec<Point<Pixels>> = (0..n)
                .map(|i| {
                    let a = i as f32 / n as f32 * std::f32::consts::TAU;
                    lp(m, (cx + rx * a.cos(), cy + ry * a.sin()))
                })
                .collect();
            if let Some(p) = path_of(&pts, true, w) {
                window.paint_path(p, col);
            }
        }
        Kind::Pencil(v) => freehand(window, m, v, w, col),
        Kind::Marker(v) => freehand(window, m, v, w * MARKER_FACTOR, hsla_of(it.color, MARKER_ALPHA)),
        Kind::Number { at, arrow, label, label_ext, .. } => {
            if let Some(tip) = arrow
                && ((tip.0 - at.0).powi(2) + (tip.1 - at.1).powi(2)).sqrt() > it.width
            {
                let aw = model::number_arrow_width(it.width);
                let shape = model::arrow_shape(*at, *tip, aw);
                if let Some(p) = path_of(&[lp(m, *at), lp(m, shape.shaft_end)], false, aw / s) {
                    window.paint_path(p, col);
                }
                let mut pb = PathBuilder::fill();
                pb.add_polygon(&[lp(m, shape.tip), lp(m, shape.left), lp(m, shape.right)], true);
                if let Ok(p) = pb.build() {
                    window.paint_path(p, col);
                }
            }
            let r = px(it.width / s);
            if let Some(pill) = model::step_label_pill(*at, it.width, label, *label_ext, editing) {
                window.paint_quad(fill(lrect(m, pill), col).corner_radii(r));
            } else {
                let c = lp(m, *at);
                window.paint_quad(fill(Bounds::new(point(c.x - r, c.y - r), size(r * 2.0, r * 2.0)), col).corner_radii(r));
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
        Kind::Text { .. } => {}
    }
}

fn dot(window: &mut Window, c: Point<Pixels>, r: f32, col: Hsla) {
    let r = px(r.max(0.5));
    window.paint_quad(fill(Bounds::new(point(c.x - r, c.y - r), size(r * 2.0, r * 2.0)), col).corner_radii(r));
}

/// A freehand line through the middle of each segment, the curve the file draws.
fn freehand(window: &mut Window, m: &Monitor, v: &[model::PtF], w: f32, col: Hsla) {
    match v {
        [] => {}
        [only] => dot(window, lp(m, *only), w / 2.0, col),
        [a, b] => {
            if let Some(p) = path_of(&[lp(m, *a), lp(m, *b)], false, w) {
                window.paint_path(p, col);
            }
            dot(window, lp(m, *a), w / 2.0, col);
            dot(window, lp(m, *b), w / 2.0, col);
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
            dot(window, lp(m, v[0]), w / 2.0, col);
            dot(window, lp(m, v[v.len() - 1]), w / 2.0, col);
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
        let mut it = a.doc.new_item(Kind::Censor { r, mode });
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
