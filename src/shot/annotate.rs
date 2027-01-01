//! The annotation session as the overlay holds it, and how the overlay draws it: the document, the pointer gesture, the previews of the
//! censors and the layer of shapes, text and handles over the frozen picture. The model is `crate::annot`; this is the GPUI half.
//!
//! WHAT IS DRAWN HOW. Shapes are paths and quads painted in a canvas (cheap, on the GPU, the same geometry the file gets, see
//! `annot::model::arrow_shape`); text and the digits of numbered markers are ordinary text elements; the censors are small pictures
//! made by the very code the file uses (`annot::raster`). The order is the file's (`model::paint_order`): canvases, text and pictures
//! take turns, so that a piece or an eraser stroke covers the text and the censors made before it. A censor that is being
//! dragged or resized shows a plain frame instead of a picture: the picture is made when the button comes up (a blur of a big
//! rectangle must not run on every mouse move).
//!
//! The layer is clipped to the snip's rectangle: what lies outside it is not in the file.

use std::collections::HashMap;
use std::sync::Arc;

use gpui_kit::*;

use super::finish::Source;
use crate::annot::edit::Editor;
use crate::annot::gdi_text::{FAMILY, MONO};
use crate::annot::text_layout::Layout;
use crate::annot::model::{CODE_GROUND, PtF};
use crate::annot::gesture::Gesture;
use crate::annot::raster;
use crate::annot::model::{self, CensorMode, Color, Doc, FRect, Item, Kind, Link, MARKER_ALPHA, MARKER_FACTOR, SPOTLIGHT_DIM, handle_points};
use crate::rect::Rect;
use crate::snip::frame::{Frame, Part, crop_parts};
use crate::snip::geom::Monitor;

/// What makes a censor's preview: when any of it changes the picture is made again.
#[derive(Clone, Debug, PartialEq)]
struct PatchKey {
    /// What the censor acts on besides the captured screen: the items below it.
    below: Vec<Item>,
    /// What hides a part of what a magnifying glass reads but was made after it (see `Kind::hides`).
    later: Vec<Item>,
    rect: Rect,
    mode: CensorMode,
    width: u32,
    color: Color,
    at: FRect,
    sel: Rect,
    /// The arrows between the numbered markers below it, with their places there.
    links: Vec<(usize, Link)>,
}

/// Where the picture is drawn: the point of the virtual screen at the window's top-left, and how many of its pixels a logical pixel of
/// the window shows. Zoomed in, both differ from the monitor's own.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct View {
    pub left: f32,
    pub top: f32,
    pub scale: f32,
}

impl View {
    /// The monitor as it is.
    pub fn of(m: &Monitor) -> View {
        View { left: m.rect.left as f32, top: m.rect.top as f32, scale: if m.scale > 0.0 { m.scale } else { 1.0 } }
    }

    /// The window point of `p`.
    fn point(&self, p: model::PtF) -> (f32, f32) {
        ((p.0 - self.left) / self.scale, (p.1 - self.top) / self.scale)
    }

    /// The virtual-screen point shown at the window point `p`.
    pub fn back(&self, p: (f32, f32)) -> model::PtF {
        (self.left + p.0 * self.scale, self.top + p.1 * self.scale)
    }

    /// A view `by` times closer that shows `p` at the window point `at`.
    pub fn closer(&self, by: f32, p: model::PtF, at: (f32, f32)) -> View {
        let scale = self.scale / by;
        View { left: p.0 - at.0 * scale, top: p.1 - at.1 * scale, scale }
    }
}

struct Patch {
    key: PatchKey,
    image: Arc<RenderImage>,
}

/// A kept picture of the snip: the items and arrows on it, the snip's rectangle and the pixels.
type Under = (Vec<Item>, Rect, Vec<(usize, Link)>, Arc<Frame>);

/// The session of annotating one snip.
pub struct Annot {
    pub doc: Doc,
    pub gesture: Gesture,
    patches: HashMap<u32, Patch>,
    /// The pictures that were replaced, for the toolkit to let go of (a lens being dragged makes one at every move).
    retired: Vec<Arc<RenderImage>>,
    /// How far the view is zoomed in, what is shown in the middle of the snip, and the snip's rectangle it was made for.
    zoom: f32,
    focus: model::PtF,
    zoomed_sel: Rect,
    /// Where the arrow keys last put the pointer (screen pixels): a move to there is not the hand's, and Shift means "ten" then.
    pub(super) stepped: Option<(i32, i32)>,
    /// The picture point under the pointer when a drag began to move the view.
    pan: Option<model::PtF>,
    /// The snip as it is under a magnifying glass, kept while the glass is dragged over it.
    under: Option<Under>,
    /// The pictures of the pieces, by the bitmap's id; they live as long as the session (undo may bring any of them back).
    pub(super) images: HashMap<u64, Arc<RenderImage>>,
}

impl Annot {
    pub fn new(sel: Rect, limit: Rect, unit: f32) -> Annot {
        Annot { doc: Doc::new(sel, limit, unit, model::STANDARD[0]), gesture: Gesture::default(), patches: HashMap::new(), images: HashMap::new(), retired: Vec::new(), zoom: 1.0, focus: (0.0, 0.0), zoomed_sel: sel, pan: None, stepped: None, under: None }
    }

    /// The bytes of a censor's preview.
    #[cfg(test)]
    pub(super) fn patch_bytes(&self, id: u32) -> Option<&[u8]> {
        self.patches.get(&id)?.image.as_bytes(0)
    }

    /// How far the view is zoomed in. A snip whose rectangle changed is shown as it is again.
    pub fn zoom(&self) -> f32 {
        if self.zoomed_sel == self.doc.sel { self.zoom } else { 1.0 }
    }

    /// The picture point shown in the middle of the snip.
    fn focus(&self) -> model::PtF {
        let s = self.doc.sel_f();
        let c = ((s.l + s.r) / 2.0, (s.t + s.b) / 2.0);
        if self.zoom() <= 1.0 { c } else { self.focus }
    }

    /// The zoomed view of the snip for the monitor `m`.
    pub fn view(&self, m: &Monitor) -> View {
        let s = self.doc.sel_f();
        let c = ((s.l + s.r) / 2.0, (s.t + s.b) / 2.0);
        let base = View::of(m);
        base.closer(self.zoom(), self.focus(), base.point(c))
    }

    /// The picture point under the screen point `p`.
    pub fn to_doc(&self, p: model::PtF) -> model::PtF {
        let (s, z, f) = (self.doc.sel_f(), self.zoom(), self.focus());
        (f.0 + (p.0 - (s.l + s.r) / 2.0) / z, f.1 + (p.1 - (s.t + s.b) / 2.0) / z)
    }

    /// Where the picture point `p` is on the screen (the other way round than [`Annot::to_doc`]).
    pub fn to_screen(&self, p: model::PtF) -> model::PtF {
        let (s, z, f) = (self.doc.sel_f(), self.zoom(), self.focus());
        ((s.l + s.r) / 2.0 + (p.0 - f.0) * z, (s.t + s.b) / 2.0 + (p.1 - f.1) * z)
    }

    /// Sets the zoom and the middle, keeping what is shown inside the snip.
    fn look_at(&mut self, zoom: f32, focus: model::PtF) {
        let s = self.doc.sel_f();
        // (only on the way out: a small step in, as a touchpad sends it, must not be rounded away)
        let zoom = if zoom <= 1.0 || (zoom < 1.01 && zoom < self.zoom()) { 1.0 } else { zoom.min(model::ZOOM_MAX) };
        let (hw, hh) = (s.width() / 2.0 / zoom, s.height() / 2.0 / zoom);
        self.zoom = zoom;
        self.focus = (focus.0.clamp(s.l + hw, (s.r - hw).max(s.l + hw)), focus.1.clamp(s.t + hh, (s.b - hh).max(s.t + hh)));
        self.zoomed_sel = self.doc.sel;
        self.doc.zoom = zoom;
    }

    /// Zooms by `by` keeping the picture point under the screen point `at` where it is (`None`: the middle).
    pub fn zoom_by(&mut self, by: f32, at: Option<model::PtF>) {
        let s = self.doc.sel_f();
        let at = at.unwrap_or(((s.l + s.r) / 2.0, (s.t + s.b) / 2.0));
        let held = self.to_doc(at);
        let z = (self.zoom() * by).clamp(1.0, model::ZOOM_MAX);
        let c = ((s.l + s.r) / 2.0, (s.t + s.b) / 2.0);
        self.look_at(z, (held.0 - (at.0 - c.0) / z, held.1 - (at.1 - c.1) / z));
    }

    pub fn zoom_reset(&mut self) {
        self.look_at(1.0, (0.0, 0.0));
    }

    /// A drag begins to move the zoomed view, at the screen point `p`.
    pub fn pan_begin(&mut self, p: model::PtF) {
        self.pan = (self.zoom() > 1.0).then(|| self.to_doc(p));
    }

    /// Whether the drag in hand moves the view; `p` is where the pointer is now.
    pub fn pan_to(&mut self, p: model::PtF) -> bool {
        let Some(held) = self.pan else { return false };
        let (s, z) = (self.doc.sel_f(), self.zoom());
        self.look_at(z, (held.0 - (p.0 - (s.l + s.r) / 2.0) / z, held.1 - (p.1 - (s.t + s.b) / 2.0) / z));
        true
    }

    pub fn pan_end(&mut self) -> bool {
        self.pan.take().is_some()
    }

    /// The pictures to let go of.
    pub fn take_retired(&mut self) -> Vec<Arc<RenderImage>> {
        std::mem::take(&mut self.retired)
    }

    /// The snip with `below` and the arrows `links` drawn on it.
    fn under(&mut self, sources: &[Source], below: &[Item], links: &[(usize, Link)]) -> Option<Arc<Frame>> {
        let sel = self.doc.sel;
        if let Some((items, at, linked, f)) = &self.under
            && *at == sel
            && linked == links
            && items == below
        {
            return Some(f.clone());
        }
        let parts: Vec<_> = sources.iter().map(Source::part).collect();
        let mut f = crop_parts(&parts, sel)?;
        if !raster::render_ordered(&mut f, (sel.left, sel.top), below, links) {
            return None;
        }
        let f = Arc::new(f);
        self.under = Some((below.to_vec(), sel, links.to_vec(), f.clone()));
        Some(f)
    }

    /// Makes the previews of the censors and magnifying glasses that have none or a stale one, and forgets those of items that are
    /// gone. Called when a change is over, and at every move of a glass.
    pub fn refresh_patches(&mut self, sources: &[Source]) {
        let order: Vec<Item> = model::paint_order(self.doc.items.iter().chain(self.doc.draft.iter())).into_iter().cloned().collect();
        let links = if self.doc.connect_steps { model::step_links(&order) } else { Vec::new() };
        let wanted: Vec<u32> = order.iter().filter(|i| matches!(i.kind, Kind::Censor { .. } | Kind::Lens { .. })).map(|i| i.id).collect();
        let gone: Vec<u32> = self.patches.keys().copied().filter(|id| !wanted.contains(id)).collect();
        for id in gone {
            self.retired.extend(self.patches.remove(&id).map(|p| p.image));
        }
        for (ix, it) in order.iter().enumerate() {
            let (rect, mode) = match &it.kind {
                Kind::Censor { r, mode } => (r.to_rect(&self.doc.limit), *mode),
                Kind::Lens { .. } => (it.bounds().inflate(1.0).to_rect(&self.doc.sel), CensorMode::default()),
                _ => continue,
            };
            // (the dim of the spotlights is painted over everything by the overlay, so it is not in the picture)
            let below: Vec<Item> = order[..ix].iter().filter(|i| !matches!(i.kind, Kind::Spotlight(_))).cloned().collect();
            let links = model::place_links_in(&links, &order.iter().collect::<Vec<_>>(), &below);
            let later: Vec<Item> = match it.kind {
                // (only what reaches the glass: each of these means drawing the whole snip again)
                Kind::Lens { .. } => {
                    let g = it.bounds();
                    let reaches = |b: model::FRect| b.l < g.r && b.r > g.l && b.t < g.b && b.b > g.t;
                    order[ix + 1..].iter().filter(|i| i.kind.hides() && reaches(i.bounds())).cloned().collect()
                }
                _ => Vec::new(),
            };
            let key = PatchKey { below, later, rect, mode, width: it.width.to_bits(), color: it.color, at: it.bounds(), sel: self.doc.sel, links };
            if self.patches.get(&it.id).is_some_and(|p| p.key == key) {
                continue;
            }
            let image = self.make_patch(sources, &key, it);
            let old = match image {
                Some(image) => self.patches.insert(it.id, Patch { key, image }),
                None => self.patches.remove(&it.id),
            };
            self.retired.extend(old.map(|p| p.image));
        }
    }

    fn make_patch(&mut self, sources: &[Source], key: &PatchKey, item: &Item) -> Option<Arc<RenderImage>> {
        let parts: Vec<_> = sources.iter().map(Source::part).collect();
        // A glass reads what is around it: it is drawn on the piece of the kept picture, which ends at the snip's edge like the file.
        // A censor with a glass below needs the whole snip too; else its own rectangle of the screen is enough.
        let glass = matches!(item.kind, Kind::Lens { .. });
        let whole = glass || key.below.iter().any(|i| matches!(i.kind, Kind::Lens { .. }));
        let (mut items, links) = if whole { (Vec::new(), &[][..]) } else { (key.below.clone(), &key.links[..]) };
        items.push(item.clone());
        let f = if !key.later.is_empty() {
            // (censors average over their whole rectangles: drawn on the whole snip, then the glass's piece cut from it)
            items.extend(key.later.iter().cloned());
            let mut all = (*self.under(sources, &key.below, &key.links)?).clone();
            if !raster::render_ordered(&mut all, (self.doc.sel.left, self.doc.sel.top), &items, &[]) {
                return None;
            }
            let part = Part { rect: self.doc.sel, width: all.width, height: all.height, bgra: &all.bgra, light: None };
            crop_parts(&[part], key.rect)?
        } else {
            let mut f = if whole {
                let under = self.under(sources, &key.below, &key.links)?;
                let part = Part { rect: self.doc.sel, width: under.width, height: under.height, bgra: &under.bgra, light: None };
                crop_parts(&[part], key.rect)?
            } else {
                crop_parts(&parts, key.rect)?
            };
            if !raster::render_ordered(&mut f, (key.rect.left, key.rect.top), &items, links) {
                return None;
            }
            f
        };
        let (w, h) = (f.width, f.height);
        let buf = image::RgbaImage::from_raw(w, h, f.bgra)?;
        Some(Arc::new(RenderImage::new(vec![image::Frame::new(buf)])))
    }
}

/// A colour of the model as the toolkit's.
pub fn hsla_of(c: Color, a: f32) -> Hsla {
    Rgba { r: f32::from(c.0) / 255.0, g: f32::from(c.1) / 255.0, b: f32::from(c.2) / 255.0, a }.into()
}

/// A virtual-screen point in the logical pixels of the window.
fn lp(v: &View, p: model::PtF) -> Point<Pixels> {
    let (x, y) = v.point(p);
    point(px(x), px(y))
}

fn lrect(v: &View, r: FRect) -> Bounds<Pixels> {
    let (a, b) = (lp(v, (r.l, r.t)), lp(v, (r.r, r.b)));
    Bounds::new(a, size(b.x - a.x, b.y - a.y))
}

/// Everything the paint needs, copied out of the model (a canvas' closures must own their data).
struct Paintable {
    v: View,
    /// The snip's rectangle in the window (it does not move with the zoom).
    clip: Bounds<Pixels>,
    sel: Rect,
    crop: Option<FRect>,
    area: Option<FRect>,
    /// The box the fill tool is dragging.
    fill: Option<FRect>,
    selected: Option<Item>,
    accent: Hsla,
    /// The selection frame's margin, picture pixels.
    margin: f32,
}

/// The layer of one window: censor previews, shapes, text and the selected item's frame, drawn through `v` and cut to `clip` (window
/// coordinates). The snip on its monitor is `v = a.view(&m)` cut to the snip; the loupe is the same with a closer view in a small box.
/// `sources`: given when the view is zoomed, the captured screen is then drawn through it too.
pub fn layer(a: &Annot, v: View, clip: Bounds<Pixels>, win_w: f32, win_h: f32, accent: Hsla, sources: Option<&[Source]>) -> Div {
    let doc = &a.doc;
    let s = v.scale;
    let sel_l = clip;
    let (sx, sy, sw, sh) = (f32::from(sel_l.origin.x), f32::from(sel_l.origin.y), f32::from(sel_l.size.width), f32::from(sel_l.size.height));
    let top = Paintable { v, clip, sel: doc.sel, crop: doc.crop_draft, area: doc.area, fill: doc.fill_draft, selected: doc.selected.and_then(|id| doc.item(id)).cloned(), accent, margin: 3.0 * doc.reach_unit() };
    // the clipped space: children are placed in WINDOW coordinates, the clip moves them back
    let mut inner = div().absolute().left(px(-sx)).top(px(-sy)).w(px(win_w)).h(px(win_h));
    let canvas_of = |f: Painter| canvas(|_, _, _| (), move |_, _, window, cx| f(window, cx)).absolute().left_0().top_0().w(px(win_w)).h(px(win_h));
    let picture = |image: &Arc<RenderImage>, r: FRect| {
        let b = lrect(&v, r);
        img(image.clone()).absolute().left(b.origin.x).top(b.origin.y).w(b.size.width).h(b.size.height).object_fit(ObjectFit::Fill)
    };

    for source in sources.into_iter().flatten() {
        inner = inner.child(picture(&source.image, FRect::of(source.rect)));
    }

    let order = model::paint_order(doc.items.iter().chain(doc.draft.iter()));
    let holes: Vec<FRect> = order.iter().filter_map(|i| if let Kind::Spotlight(r) = &i.kind { Some(*r) } else { None }).collect();
    // All spotlights are one dim (what is outside every one of them), at the same place in the order as in the file.
    let dim_at = model::dim_at(&order);
    let links = if doc.connect_steps { model::step_links(order.iter().copied()) } else { Vec::new() };
    let links = model::place_links(&links, &order);
    // what goes on the next canvas and the text elements over it
    let mut run: Vec<Op> = Vec::new();
    let mut texts: Vec<AnyElement> = Vec::new();
    // an opaque box is among the texts: what comes after it must be painted over it
    let mut boxed = false;
    let text_of = |t: TextPaint| canvas_of(Box::new(move |window, cx| paint_text(&t, clip, window, cx))).into_any_element();
    macro_rules! flush {
        () => {
            if !run.is_empty() {
                let ops = std::mem::take(&mut run);
                let sel = doc.sel;
                inner = inner.child(canvas_of(Box::new(move |window, _| paint_ops(&ops, v, sel, clip, accent, window))));
            }
            for t in texts.drain(..) {
                inner = inner.child(t);
            }
        };
    }
    for ix in 0..=order.len() {
        run.extend(links.iter().filter(|(at, _)| *at == ix).map(|(_, l)| Op::Connector(*l)));
        if dim_at == Some(ix) {
            // (over the text made before it too)
            flush!();
            run.push(Op::Dim(holes.clone()));
        }
        let Some(it) = order.get(ix).copied() else { break };
        if boxed {
            flush!();
            boxed = false;
        }
        // a picture, or what covers: the text made before it goes under it (a censor only comes after a text it hides)
        if (it.kind.covers() || matches!(it.kind, Kind::Censor { .. })) && !texts.is_empty() {
            flush!();
        }
        match &it.kind {
            Kind::Piece { at, bitmap } | Kind::Recolour { at, bitmap } => {
                flush!();
                if let Some(image) = a.images.get(&bitmap.id) {
                    inner = inner.child(picture(image, FRect { l: at.0, t: at.1, r: at.0 + bitmap.w as f32, b: at.1 + bitmap.h as f32 }));
                }
            }
            Kind::Censor { .. } | Kind::Lens { .. } => match a.patches.get(&it.id) {
                Some(p) => {
                    flush!();
                    // (the picture is of `key.rect`; a part of it beyond the snip's edge is cut by the clip, so it is drawn whole)
                    inner = inner.child(picture(&p.image, FRect::of(p.key.rect)));
                }
                None => run.push(Op::Item { item: it.clone(), editing: false }),
            },
            Kind::Text { at, bg, layout, .. } => {
                let ink = if *bg { it.color.contrast() } else { it.color };
                let ground = bg.then(|| (it.bounds(), it.color, it.width * 0.25));
                let open = doc.editor().filter(|_| doc.editing() == Some(it.id));
                texts.push(text_of(TextPaint::new(open, v, *at, layout.clone(), ink, ground, accent)));
                boxed = *bg;
            }
            Kind::Number { at, n, label, layout, .. } => {
                let editing = doc.editing() == Some(it.id);
                run.push(Op::Item { item: it.clone(), editing });
                let c = lp(&v, *at);
                let r = it.width / s;
                texts.push(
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
                        .child(n.to_string())
                        .into_any_element(),
                );
                if model::step_label_pill(*at, it.width, label, layout.width, editing).is_some() {
                    // (an empty label being typed has no layout yet: a line of its size is made, for the caret)
                    let layout = if layout.rows.is_empty() { Arc::new(crate::annot::gdi_text::plain("", model::step_label_font(it.width))) } else { layout.clone() };
                    let origin = (at.0 + it.width + it.width * 0.35, at.1 - layout.height / 2.0);
                    let open = doc.editor().filter(|_| editing);
                    texts.push(text_of(TextPaint::new(open, v, origin, layout, it.color.contrast(), None, accent)));
                }
            }
            _ => run.push(Op::Item { item: it.clone(), editing: false }),
        }
    }
    flush!();
    inner = inner.child(canvas_of(Box::new(move |window, _| paint_top(&top, window))));
    div().absolute().left(px(sx)).top(px(sy)).w(px(sw)).h(px(sh)).overflow_hidden().child(inner)
}

/// The handles of the snip's rectangle (drawn over everything, outside the clip) in this window.
pub fn sel_handles(doc: &Doc, m: Monitor, accent: Hsla) -> Vec<Div> {
    handle_points(doc.sel_f())
        .into_iter()
        .map(|(_, p)| {
            let at = lp(&View::of(&m), p);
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

/// What one canvas of the layer does when it is painted.
type Painter = Box<dyn FnOnce(&mut Window, &mut App)>;

/// One text to paint, from its layout.
struct TextPaint {
    v: View,
    /// The top-left of the letters' box, picture pixels.
    at: PtF,
    layout: Arc<Layout>,
    /// The letters' colour.
    ink: Color,
    /// The filled box: its rectangle, colour and corner radius.
    ground: Option<(FRect, Color, f32)>,
    /// While it is typed: the caret's position in the source, and the selection.
    caret: Option<usize>,
    selection: Option<std::ops::Range<usize>>,
    accent: Hsla,
}

impl TextPaint {
    /// `open`: the editor, when this is the text being typed.
    fn new(open: Option<&Editor>, v: View, at: PtF, layout: Arc<Layout>, ink: Color, ground: Option<(FRect, Color, f32)>, accent: Hsla) -> TextPaint {
        // (on whole pixels, as in the file)
        let at = (at.0.round(), at.1.round());
        TextPaint { v, at, layout, ink, ground, caret: open.map(|e| e.caret()), selection: open.map(|e| e.selection()), accent }
    }
}

/// Every run at its own place, on the layout's baseline; kerning and ligatures are off, as in the file (see `gdi_text.rs`).
fn paint_text(t: &TextPaint, clip: Bounds<Pixels>, window: &mut Window, cx: &mut App) {
    let v = t.v;
    let s = v.scale;
    let rect = |l: f32, top: f32, r: f32, b: f32| lrect(&v, FRect { l: t.at.0 + l, t: t.at.1 + top, r: t.at.0 + r, b: t.at.1 + b });
    let features = FontFeatures::new(["kern", "liga", "clig", "calt"].into_iter().filter_map(|f| FontFeatureTag::new(f.as_bytes().try_into().ok()?)).map(|f| (f, 0)));
    window.with_content_mask(Some(ContentMask { bounds: clip }), |window| {
        if let Some((r, color, radius)) = t.ground {
            window.paint_quad(fill(lrect(&v, r), hsla_of(color, 1.0)).corner_radii(px(radius / s)));
        }
        for row in &t.layout.rows {
            for run in row.runs.iter().filter(|r| r.style.code) {
                window.paint_quad(fill(rect(run.x, row.top, run.x + run.width(), row.top + row.height), hsla_of(t.ink, CODE_GROUND)));
            }
        }
        if let Some(sel) = t.selection.clone().filter(|r| !r.is_empty()) {
            for (l, top, r, b) in t.layout.selection_boxes(sel) {
                window.paint_quad(fill(rect(l, top, r, b), Hsla { a: 0.4, ..t.accent }));
            }
        }
        for row in &t.layout.rows {
            for run in &row.runs {
                if run.text.trim().is_empty() && !run.style.strike {
                    continue;
                }
                let mut f = font(if run.face.mono { MONO } else { FAMILY });
                f.weight = FontWeight(f32::from(run.face.weight));
                if run.face.italic {
                    f.style = FontStyle::Italic;
                }
                f.features = features.clone();
                let color = hsla_of(t.ink, if run.style.marker { 0.45 } else { 1.0 });
                let strikethrough = run.style.strike.then(|| StrikethroughStyle { thickness: px((run.size / 20.0).round().max(1.0) / s), color: Some(color) });
                let text_run = TextRun { len: run.text.len(), font: f, color, background_color: None, underline: None, strikethrough };
                let line = window.text_system().shape_line(run.text.clone().into(), px(run.size / s), &[text_run], None);
                // (where the toolkit puts the baseline in a line of this height)
                let height = px(row.height / s);
                let baseline = (height - line.ascent - line.descent) / 2.0 + line.ascent;
                let mut origin = lp(&v, (t.at.0 + run.x, t.at.1 + row.baseline));
                origin.y -= baseline;
                if let Err(e) = line.paint(origin, height, TextAlign::Left, None, window, cx) {
                    log::warn!("a text could not be painted: {e:#}");
                }
            }
        }
        if let Some(pos) = t.caret {
            let (x, row) = t.layout.caret(pos);
            if let Some(row) = t.layout.rows.get(row) {
                let mut b = rect(x, row.top, x, row.top + row.height);
                b.size.width = px(2.0);
                b.origin.x -= px(1.0);
                window.paint_quad(fill(b, hsla_of(t.ink, 1.0)));
            }
        }
    });
}

/// One thing a canvas of the layer paints.
enum Op {
    /// A connector arrow between two numbered markers.
    Connector(Link),
    /// The spotlights' dim, around these holes.
    Dim(Vec<FRect>),
    Item { item: Item, editing: bool },
}

fn paint_ops(ops: &[Op], v: View, sel: Rect, clip: Bounds<Pixels>, accent: Hsla, window: &mut Window) {
    let s = v.scale;
    let sel = FRect::of(sel);
    window.with_content_mask(Some(ContentMask { bounds: clip }), |window| {
        for op in ops {
            match op {
                Op::Connector(Link { start, end, color, width: w, .. }) => {
                    let (start, end, w) = (*start, *end, *w);
                    let col = hsla_of(*color, 1.0);
                    let shape = model::arrow_shape(start, end, w);
                    let lw = w / s;
                    for (d0, d1) in model::dashed_segments(start, shape.shaft_end, w * 3.0, w * 2.0) {
                        if let Some(p) = path_of(&[lp(&v, d0), lp(&v, d1)], false, lw) {
                            window.paint_path(p, col);
                        }
                    }
                    let mut pb = PathBuilder::fill();
                    pb.add_polygon(&[lp(&v, shape.tip), lp(&v, shape.left), lp(&v, shape.right)], true);
                    if let Ok(p) = pb.build() {
                        window.paint_path(p, col);
                    }
                }
                Op::Dim(holes) => {
                    for piece in model::subtract_rects(sel, holes) {
                        window.paint_quad(fill(lrect(&v, piece), hsla(0., 0., 0., SPOTLIGHT_DIM)));
                    }
                }
                Op::Item { item, editing } => paint_item(item, &v, s, *editing, accent, window),
            }
        }
    });
}

/// What lies over every item: the snip's outline, the crop and area rectangles and the selected item's frame.
fn paint_top(f: &Paintable, window: &mut Window) {
    let v = f.v;
    let sel = FRect::of(f.sel);
    // the outline of the snip: painted whole (the window cuts what lies on another monitor)
    window.paint_quad(outline(f.clip, f.accent, BorderStyle::Solid));
    window.with_content_mask(Some(ContentMask { bounds: f.clip }), |window| {
        if let Some(c) = f.crop {
            for piece in model::subtract_rects(sel, &[c]) {
                window.paint_quad(fill(lrect(&v, piece), hsla(0., 0., 0., 0.55)));
            }
            window.paint_quad(outline(lrect(&v, c), f.accent, BorderStyle::Dashed));
        }
        if let Some(r) = f.fill {
            window.paint_quad(outline(lrect(&v, r), f.accent, BorderStyle::Dashed));
        }
        if let Some(r) = f.area {
            window.paint_quad(outline(lrect(&v, r), f.accent, BorderStyle::Dashed));
        }
        if let Some(it) = &f.selected {
            let b = lrect(&v, it.bounds().inflate(f.margin));
            window.paint_quad(outline(b, f.accent, BorderStyle::Dashed));
            for (_, p) in it.grips() {
                let at = lp(&v, p);
                let h = px(4.5);
                window.paint_quad(quad(Bounds::new(point(at.x - h, at.y - h), size(h * 2.0, h * 2.0)), px(2.), hsla(0., 0., 1., 1.), px(1.), f.accent, BorderStyle::Solid));
            }
        }
    });
}

fn paint_item(it: &Item, v: &View, s: f32, editing: bool, accent: Hsla, window: &mut Window) {
    let col = hsla_of(it.color, 1.0);
    let w = it.width / s;
    match &it.kind {
        Kind::Line { a, b } => {
            if let Some(p) = path_of(&[lp(v, *a), lp(v, *b)], false, w) {
                window.paint_path(p, col);
            }
            // (round caps: a dot at each end, the toolkit's strokes are butt-capped)
            dot(window, lp(v, *a), w / 2.0, col);
            dot(window, lp(v, *b), w / 2.0, col);
        }
        Kind::Arrow { a, b } => {
            let shape = model::arrow_shape(*a, *b, it.width);
            if let Some(p) = path_of(&[lp(v, *a), lp(v, shape.shaft_end)], false, w) {
                window.paint_path(p, col);
            }
            dot(window, lp(v, *a), w / 2.0, col);
            let mut pb = PathBuilder::fill();
            pb.add_polygon(&[lp(v, shape.tip), lp(v, shape.left), lp(v, shape.right)], true);
            if let Ok(p) = pb.build() {
                window.paint_path(p, col);
            }
        }
        Kind::Rect(r) => {
            let b = lrect(v, r.inflate(it.width / 2.0));
            window.paint_quad(quad(b, px(0.), hsla(0., 0., 0., 0.), px(w), col, BorderStyle::Solid));
        }
        Kind::Ellipse(r) => {
            let (cx, cy) = ((r.l + r.r) / 2.0, (r.t + r.b) / 2.0);
            let (rx, ry) = (r.width() / 2.0, r.height() / 2.0);
            let n = 96;
            let pts: Vec<Point<Pixels>> = (0..n)
                .map(|i| {
                    let a = i as f32 / n as f32 * std::f32::consts::TAU;
                    lp(v, (cx + rx * a.cos(), cy + ry * a.sin()))
                })
                .collect();
            if let Some(p) = path_of(&pts, true, w) {
                window.paint_path(p, col);
            }
        }
        Kind::Pencil(pts) => freehand(window, v, pts, w, col),
        Kind::Marker(pts) => freehand(window, v, pts, w * MARKER_FACTOR, hsla_of(it.color, MARKER_ALPHA)),
        Kind::Number { at, arrow, label, layout, .. } => {
            if let Some(tip) = arrow
                && ((tip.0 - at.0).powi(2) + (tip.1 - at.1).powi(2)).sqrt() > it.width
            {
                let aw = model::number_arrow_width(it.width);
                let shape = model::arrow_shape(*at, *tip, aw);
                if let Some(p) = path_of(&[lp(v, *at), lp(v, shape.shaft_end)], false, aw / s) {
                    window.paint_path(p, col);
                }
                let mut pb = PathBuilder::fill();
                pb.add_polygon(&[lp(v, shape.tip), lp(v, shape.left), lp(v, shape.right)], true);
                if let Ok(p) = pb.build() {
                    window.paint_path(p, col);
                }
            }
            let r = px(it.width / s);
            if let Some(pill) = model::step_label_pill(*at, it.width, label, layout.width, editing) {
                window.paint_quad(fill(lrect(v, pill), col).corner_radii(r));
            } else {
                let c = lp(v, *at);
                window.paint_quad(fill(Bounds::new(point(c.x - r, c.y - r), size(r * 2.0, r * 2.0)), col).corner_radii(r));
            }
        }
        // (only one with no picture yet comes here: while it is dragged, a frame; the picture is made when the button comes up)
        Kind::Censor { r, .. } => {
            let b = lrect(v, *r);
            window.paint_quad(fill(b, hsla(0., 0., 0., 0.35)));
            window.paint_quad(outline(b, accent, BorderStyle::Dashed));
        }
        // (zoomed in, the screen's picture is smoothed and bleeds half a pixel past the fill: it is laid half a pixel wider)
        Kind::Fill(r) => window.paint_quad(fill(lrect(v, r.inflate(if s < 1.0 { 0.5 } else { 0.0 })), col)),
        Kind::Erase(pts) => freehand(window, v, pts, w, col),
        // (only one with no picture yet comes here: its ring)
        Kind::Lens { at } => {
            let b = lrect(v, FRect::from_pts(*at, *at).inflate(it.width));
            window.paint_quad(quad(b, px(it.width / s), hsla(0., 0., 0., 0.), px(model::lens_ring(it.width) / s), col, BorderStyle::Solid));
        }
        // (a picture element of the layer, not paint)
        Kind::Piece { .. } | Kind::Recolour { .. } => {}
        Kind::Spotlight(r) => {
            // (its dim is painted for all of them together; the frame shows where this one is)
            window.paint_quad(outline(lrect(v, *r), hsla(0., 0., 1., 0.7), BorderStyle::Dashed));
        }
        Kind::Text { .. } => {}
    }
}

fn dot(window: &mut Window, c: Point<Pixels>, r: f32, col: Hsla) {
    let r = px(r.max(0.5));
    window.paint_quad(fill(Bounds::new(point(c.x - r, c.y - r), size(r * 2.0, r * 2.0)), col).corner_radii(r));
}

/// A freehand line through the middle of each segment, the curve the file draws.
fn freehand(window: &mut Window, v: &View, pts: &[model::PtF], w: f32, col: Hsla) {
    match pts {
        [] => {}
        [only] => dot(window, lp(v, *only), w / 2.0, col),
        [a, b] => {
            if let Some(p) = path_of(&[lp(v, *a), lp(v, *b)], false, w) {
                window.paint_path(p, col);
            }
            dot(window, lp(v, *a), w / 2.0, col);
            dot(window, lp(v, *b), w / 2.0, col);
        }
        _ => {
            let mut pb = PathBuilder::stroke(px(w));
            pb.move_to(lp(v, pts[0]));
            for i in 1..pts.len() - 1 {
                let mid = ((pts[i].0 + pts[i + 1].0) / 2.0, (pts[i].1 + pts[i + 1].1) / 2.0);
                pb.curve_to(lp(v, mid), lp(v, pts[i]));
            }
            pb.line_to(lp(v, pts[pts.len() - 1]));
            if let Ok(p) = pb.build() {
                window.paint_path(p, col);
            }
            dot(window, lp(v, pts[0]), w / 2.0, col);
            dot(window, lp(v, pts[pts.len() - 1]), w / 2.0, col);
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
