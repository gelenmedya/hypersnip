//! The annotation session as the overlay holds it, and how the overlay draws it: the document, the pointer gesture, the previews of the
//! censors and the layer of shapes, text and handles over the frozen picture. The model is `crate::annot`; this is the GPUI half.
//!
//! WHAT IS DRAWN HOW. Shapes are paths and quads painted in a canvas (cheap, on the GPU, the same geometry the file gets, see
//! `annot::line`); text and the digits of numbered markers are ordinary text elements; the censors are small pictures
//! made by the very code the file uses (`annot::raster`). The order is the file's (`model::paint_order`): canvases, text and pictures
//! take turns, so that a piece or an eraser stroke covers the text and the censors made before it. A censor that is being
//! dragged or resized shows a plain frame instead of a picture: the picture is made when the button comes up (a blur of a big
//! rectangle must not run on every mouse move).
//!
//! The layer is clipped to the snip's rectangle: what lies outside it is not in the file.

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::Arc;

use gpui_kit::*;

use super::finish::Source;
use super::plan;
use crate::annot::boxed::{BoxLook, Boxed, Inside};
use crate::annot::shapes::{Entry, Form};
use crate::annot::edit::Editor;
use crate::annot::gdi_text::FAMILY;
use crate::annot::text_layout::Layout;
use crate::annot::model::{CODE_GROUND, PtF};
use crate::annot::gesture::Gesture;
use crate::annot::line::{self, Choice, Drawn, Head, LabelChoice, LabelLook, Look, Place, Placed, Pieces, Route, Shape, Side};
use crate::annot::raster;
use crate::annot::model::{self, CensorMode, Color, Doc, FRect, Grip, Handle, Item, Kind, Link, MARKER_ALPHA, MARKER_FACTOR, PieceLook, SPOTLIGHT_DIM, Shown, Tool, handle_points};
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

/// The panel beside the bar.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Options {
    Line,
    Box,
    /// The picker of shapes.
    Shapes,
    /// Font and size of a line's text, beside the strip at that text.
    Text,
    /// The pictures kept for later.
    Buffer,
}

/// The buffer as this session last listed it.
#[derive(Default)]
pub struct Shelf {
    pub entries: Vec<Kept>,
    pub error: Option<ShelfError>,
    /// The picture saved last, marked in the panel.
    pub newest: Option<u64>,
    /// Which listing this is: one that comes back late is not put over a newer one. 0: not listed yet.
    pub seq: u64,
}

/// A picture of the buffer as the panel shows it.
pub struct Kept {
    pub id: u64,
    /// The saved picture's size, and its thumbnail with the thumbnail's.
    pub size: (u32, u32),
    pub thumb: Arc<RenderImage>,
    pub thumb_size: (u32, u32),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ShelfError {
    Save,
    Read,
    Remove,
}

/// The strip at the selected piece: what it shows and where it stands (screen pixels).
pub struct PieceStrip {
    pub monitor: Rect,
    pub strip: Rect,
    pub look: PieceLook,
    pub cropping: bool,
}

impl Options {
    /// Its size, logical px.
    pub fn size(self) -> (f32, f32) {
        match self {
            Options::Line => (plan::LINE_PANEL_W, plan::LINE_PANEL_H),
            Options::Box => (plan::BOX_PANEL_W, plan::BOX_PANEL_H),
            // (its buttons may be smaller on a small monitor, see `plan::picker_rect`)
            Options::Shapes => plan::picker_size(plan::PICKER_BUTTON as f32),
            Options::Text => (plan::TEXT_CARD_W, plan::TEXT_CARD_H),
            Options::Buffer => (plan::BUFFER_PANEL_W, plan::BUFFER_PANEL_H),
        }
    }
}

/// What a see-through rectangle's picture is made of. The rectangle is as it lies from the picture's top-left, so that moving it by
/// whole pixels makes no new one.
#[derive(Clone, PartialEq)]
struct BoxKey {
    boxed: Boxed,
    color: Color,
    width: f32,
}

/// What a resized or formatted piece's picture is made of: all of the item but where it is, so that dragging draws nothing anew.
#[derive(Clone, Copy, PartialEq)]
struct PieceKey {
    bitmap: u64,
    size: (u32, u32),
    shown: Shown,
    look: PieceLook,
    color: Color,
    width: f32,
}

/// Such a picture, what it is of, and where its top-left lies from the piece's.
type PieceImage = (PieceKey, Arc<RenderImage>, (i32, i32));

/// A rectangle's picture without its text.
struct Ground {
    key: BoxKey,
    size: (u32, u32),
    pixels: tiny_skia::Pixmap,
}

/// What a line's text picture is made of. The line is as it lies from the picture's top-left.
#[derive(Clone, PartialEq)]
struct LabelKey {
    shape: Shape,
    color: Color,
    width: f32,
}

/// The strip at the selected line's text: what it shows and where it and its card stand (screen pixels).
pub struct LabelStrip {
    pub monitor: Rect,
    pub strip: Rect,
    pub card: Rect,
    pub look: LabelLook,
    pub placed: Placed,
}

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
    /// Where the annotation bar stands (it stays there when the snip is resized), and which options are open beside it.
    pub(super) bar: Rect,
    pub(super) panel: Option<Options>,
    pub(super) shelf: Shelf,
    /// The pictures of the see-through rectangles, by item: made as they are drawn, so that a draft or a dragged one is never stale.
    boxes: RefCell<HashMap<u32, (BoxKey, Arc<RenderImage>)>>,
    /// The pictures of the resized and formatted pieces, by item.
    formatted: RefCell<HashMap<u32, PieceImage>>,
    /// The pictures of the lines' texts, by item.
    labels: RefCell<HashMap<u32, (LabelKey, Arc<RenderImage>)>>,
    /// Those of them that were replaced, until they are let go of with the others.
    replaced: RefCell<Vec<Arc<RenderImage>>>,
    /// The last of them without its text, so that a key typed into it draws only the letters anew.
    ground: RefCell<Option<Ground>>,
    /// The snip as it is under a magnifying glass, kept while the glass is dragged over it.
    under: Option<Under>,
    /// The pictures of the pieces, by the bitmap's id; they live as long as the session (undo may bring any of them back).
    pub(super) images: HashMap<u64, Arc<RenderImage>>,
}

impl Annot {
    pub fn new(sel: Rect, limit: Rect, unit: f32) -> Annot {
        Annot { doc: Doc::new(sel, limit, unit, model::STANDARD[0]), gesture: Gesture::default(), patches: HashMap::new(), images: HashMap::new(), retired: Vec::new(), boxes: RefCell::default(), formatted: RefCell::default(), labels: RefCell::default(), replaced: RefCell::default(), ground: RefCell::default(), zoom: 1.0, focus: (0.0, 0.0), zoomed_sel: sel, pan: None, bar: Rect::default(), panel: None, shelf: Shelf::default(), stepped: None, under: None }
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

    /// A tool was picked, by its key or its button (the one that is on, too).
    pub fn pick_tool(&mut self, t: Tool) {
        self.doc.finish_edit();
        self.gesture.abort(&mut self.doc);
        self.doc.tool = t;
        self.doc.area = None;
        self.doc.crop = None;
        self.panel = None;
        // (a drawing tool starts afresh: the colour and size it is given must not recolour the item last drawn)
        if t != Tool::Select {
            self.doc.selected = None;
        }
    }

    /// The Shapes tool's button in the bar: picks the tool and opens the picker, or closes it again.
    pub fn picker_button(&mut self) {
        if self.doc.tool == Tool::Shape && self.panel == Some(Options::Shapes) {
            self.panel = None;
        } else {
            self.pick_tool(Tool::Shape);
            self.panel = Some(Options::Shapes);
        }
    }

    /// A shape was chosen in the picker: the next drag draws it. A selected one stays as it is, and is let go of.
    pub fn choose_shape(&mut self, entry: &'static Entry) {
        self.pick_tool(Tool::Shape);
        self.doc.shape = entry;
    }

    /// Which options the bar offers for what is selected or being drawn.
    pub fn options_offered(&self) -> Option<Options> {
        if self.doc.line_look().is_some() {
            Some(Options::Line)
        } else {
            self.doc.box_look().map(|_| Options::Box)
        }
    }

    /// The picture of a see-through rectangle, and where it lies (picture pixels).
    fn box_image(&self, it: &Item, b: &Boxed) -> Option<(Arc<RenderImage>, FRect)> {
        let (at, (w, h)) = raster::box_place(b, it.width);
        let place = FRect { l: at.0 as f32, t: at.1 as f32, r: (at.0 + w as i32) as f32, b: (at.1 + h as i32) as f32 };
        let key = BoxKey { boxed: b.translate((-place.l, -place.t)), color: it.color, width: it.width };
        if let Some((k, image)) = self.boxes.borrow().get(&it.id)
            && *k == key
        {
            return Some((image.clone(), place));
        }
        let picture = self.box_pixels(&key, (w, h))?;
        let image = image_of(picture, b.look.opacity)?;
        if let Some((_, old)) = self.boxes.borrow_mut().insert(it.id, (key, image.clone())) {
            self.replaced.borrow_mut().push(old);
        }
        Some((image, place))
    }

    /// The picture of a resized or formatted piece, the file's own, and where it lies (picture pixels). `None` for one that is as
    /// it was taken: that is its bitmap.
    fn piece_image(&self, it: &Item) -> Option<(Arc<RenderImage>, FRect)> {
        let Kind::Piece { at, size, shown, bitmap, look, .. } = &it.kind else { return None };
        if it.kind.untouched() {
            return None;
        }
        let key = PieceKey { bitmap: bitmap.id, size: *size, shown: *shown, look: *look, color: it.color, width: it.width };
        let place = |image: &Arc<RenderImage>, off: (i32, i32)| {
            let (l, t, s) = (at.0 + off.0 as f32, at.1 + off.1 as f32, image.size(0));
            (image.clone(), FRect { l, t, r: l + i32::from(s.width) as f32, b: t + i32::from(s.height) as f32 })
        };
        if let Some((k, image, off)) = self.formatted.borrow().get(&it.id) {
            if *k == key {
                return Some(place(image, *off));
            }
            // (a large piece takes a good part of a second to draw: while its corner is dragged the picture it had is stretched,
            // and drawn anew when the button comes up)
            if self.gesture.resizing_piece() == Some(it.id) {
                // (a picture stretched over another crop would show the wrong pixels: the bitmap is shown, clipped)
                if k.shown != *shown {
                    return None;
                }
                let (sx, sy) = (size.0 as f32 / k.size.0 as f32, size.1 as f32 / k.size.1 as f32);
                let (l, t, s) = (at.0 + off.0 as f32 * sx, at.1 + off.1 as f32 * sy, image.size(0));
                return Some((image.clone(), FRect { l, t, r: l + i32::from(s.width) as f32 * sx, b: t + i32::from(s.height) as f32 * sy }));
            }
        }
        // (one not drawn yet is its bitmap, stretched, until then)
        if self.gesture.resizing_piece() == Some(it.id) {
            return None;
        }
        let (picture, off) = raster::piece_picture(it)?;
        let image = image_of(picture, look.opacity)?;
        let shown = place(&image, off);
        if let Some((_, old, _)) = self.formatted.borrow_mut().insert(it.id, (key, image, off)) {
            self.replaced.borrow_mut().push(old);
        }
        Some(shown)
    }

    /// The picture of a line's text, and where it lies (picture pixels).
    fn label_image(&self, it: &Item, s: &Shape) -> Option<(Arc<RenderImage>, FRect)> {
        let (at, (w, h)) = raster::line_place(s, it.width);
        let place = FRect { l: at.0 as f32, t: at.1 as f32, r: (at.0 + w as i32) as f32, b: (at.1 + h as i32) as f32 };
        let key = LabelKey { shape: s.translate((-place.l, -place.t)), color: it.color, width: it.width };
        if let Some((k, image)) = self.labels.borrow().get(&it.id)
            && *k == key
        {
            return Some((image.clone(), place));
        }
        let (picture, _) = raster::line_picture(s, it.color, it.width)?;
        let image = image_of(picture, 100)?;
        if let Some((_, old)) = self.labels.borrow_mut().insert(it.id, (key, image.clone())) {
            self.replaced.borrow_mut().push(old);
        }
        Some((image, place))
    }

    /// The strip at the selected line's text: none while typing or dragging, or with the line options open.
    pub fn label_strip(&self, monitors: &[Monitor]) -> Option<LabelStrip> {
        if self.gesture.active() || self.doc.editing().is_some() || !matches!(self.panel, None | Some(Options::Text)) {
            return None;
        }
        let (id, look, placed) = self.doc.label_shown()?;
        let bounds = self.doc.item(id)?.bounds();
        let (_, t) = self.to_screen((bounds.l, bounds.t));
        let (_, b) = self.to_screen((bounds.r, bounds.b));
        let (x, y) = self.to_screen(placed.centre);
        let bar_on = monitors.get(plan::notice_monitor(&self.doc.sel, monitors))?;
        let m = monitors.iter().find(|m| m.rect.contains(x.round() as i32, y.round() as i32)).unwrap_or(bar_on);
        // (where the bar stands: it does not follow a snip that is resized)
        let bar = self.bar;
        let half = (plan::TEXT_STRIP_W * plan::scale_of(m) / 2.0).round() as i32;
        // (above the text and the line, else below both, its middle at the text's)
        let text = Rect::new(x.round() as i32 - half, t.round() as i32, x.round() as i32 + half, b.round() as i32);
        let strip = plan::strip_rect(&text, m, &bar, plan::TEXT_STRIP_W);
        let card = plan::card_rect(&strip, m, &bar, Options::Text.size());
        Some(LabelStrip { monitor: m.rect, strip, card, look, placed })
    }

    /// The buffer was listed again: the old thumbnails are let go of.
    pub fn restock(&mut self, seq: u64, entries: Vec<Kept>) {
        if seq < self.shelf.seq {
            self.retired.extend(entries.into_iter().map(|k| k.thumb));
            return;
        }
        self.shelf.seq = seq;
        self.retired.extend(std::mem::replace(&mut self.shelf.entries, entries).into_iter().map(|k| k.thumb));
    }

    /// Ends crop mode; whether there was one.
    pub fn leave_crop(&mut self) -> bool {
        if self.doc.cropping().is_none() {
            return false;
        }
        self.gesture.abort(&mut self.doc);
        self.doc.crop = None;
        true
    }

    /// The strip at the selected piece: none while dragging, with a panel of the bar open, or while typing.
    pub fn piece_strip(&self, monitors: &[Monitor]) -> Option<PieceStrip> {
        if self.gesture.active() || self.doc.editing().is_some() || self.panel.is_some() {
            return None;
        }
        let (id, look) = self.doc.piece_shown()?;
        let bounds = self.doc.item(id)?.bounds();
        let (l, t) = self.to_screen((bounds.l, bounds.t));
        let (r, b) = self.to_screen((bounds.r, bounds.b));
        let (x, y) = (((l + r) / 2.0).round() as i32, ((t + b) / 2.0).round() as i32);
        let bar_on = monitors.get(plan::notice_monitor(&self.doc.sel, monitors))?;
        let m = monitors.iter().find(|m| m.rect.contains(x, y)).unwrap_or(bar_on);
        let half = (plan::PIECE_STRIP_W * plan::scale_of(m) / 2.0).round() as i32;
        // (above the piece, else below it, its middle at the piece's)
        let piece = Rect::new(x - half, t.floor() as i32, x + half, b.ceil() as i32);
        Some(PieceStrip { monitor: m.rect, strip: plan::strip_rect(&piece, m, &self.bar, plan::PIECE_STRIP_W), look, cropping: self.doc.cropping() == Some(id) })
    }

    /// The pixels of the file for `key`, whose place is the picture's own.
    fn box_pixels(&self, key: &BoxKey, size: (u32, u32)) -> Option<tiny_skia::Pixmap> {
        let b = &key.boxed;
        if !b.has_text() {
            return raster::box_ground(b, key.color, key.width, size);
        }
        let bare = BoxKey { boxed: Boxed { text: String::new(), em: 0.0, layout: Default::default(), ..b.clone() }, ..*key };
        let mut ground = self.ground.borrow_mut();
        if !ground.as_ref().is_some_and(|g| g.key == bare && g.size == size) {
            *ground = Some(Ground { pixels: raster::box_ground(b, key.color, key.width, size)?, key: bare, size });
        }
        let mut picture = ground.as_ref()?.pixels.clone();
        raster::box_text(&mut picture, b, key.color, key.width);
        Some(picture)
    }

    /// Escape: a drag in the air is dropped first, then the options close, then the typing ends, then the selection goes. False when
    /// there was none of these, and the snip itself is cancelled.
    pub fn escape(&mut self) -> bool {
        if self.gesture.active() {
            self.gesture.abort(&mut self.doc);
            return true;
        }
        self.panel.take().is_some() || self.doc.escape()
    }

    /// The pictures to let go of.
    pub fn take_retired(&mut self) -> Vec<Arc<RenderImage>> {
        let (doc, replaced) = (&self.doc, self.replaced.get_mut());
        // (and the pictures of rectangles that are gone or solid again)
        self.boxes.get_mut().retain(|id, (_, image)| {
            let wanted = doc.items.iter().chain(doc.draft.iter()).any(|i| i.id == *id && matches!(&i.kind, Kind::Boxed(b) if b.as_picture()));
            if !wanted {
                replaced.push(image.clone());
            }
            wanted
        });
        if self.boxes.get_mut().is_empty() {
            *self.ground.get_mut() = None;
        }
        self.formatted.get_mut().retain(|id, (_, image, _)| {
            let wanted = doc.items.iter().any(|i| i.id == *id && matches!(i.kind, Kind::Piece { .. }));
            if !wanted {
                replaced.push(image.clone());
            }
            wanted
        });
        self.labels.get_mut().retain(|id, (_, image)| {
            let wanted = doc.items.iter().any(|i| i.id == *id && matches!(&i.kind, Kind::Arrow(s) | Kind::Line(s) if s.label.has_text()));
            if !wanted {
                replaced.push(image.clone());
            }
            wanted
        });
        self.retired.append(replaced);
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

/// A picture of the file's as one the toolkit shows, at `opacity` percent.
fn image_of(picture: tiny_skia::Pixmap, opacity: u8) -> Option<Arc<RenderImage>> {
    let (w, h) = (picture.width(), picture.height());
    let mut data = picture.take();
    // (the toolkit takes B G R A with the colour not multiplied by the alpha; the opacity goes into the alpha)
    for p in data.as_chunks_mut::<4>().0 {
        let a = u32::from(p[3]);
        let straight = |c: u8| (u32::from(c) * 255 + a / 2).checked_div(a).unwrap_or(0).min(255) as u8;
        let alpha = (a * u32::from(opacity) + 50) / 100;
        *p = [straight(p[2]), straight(p[1]), straight(p[0]), alpha as u8];
    }
    Some(Arc::new(RenderImage::new(vec![image::Frame::new(image::RgbaImage::from_raw(w, h, data)?)])))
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
    /// The selected item, and what it can be dragged by.
    selected: Option<(Item, Vec<(Grip, PtF)>)>,
    /// It is a piece in crop mode: its handles are crop marks.
    cropping: bool,
    /// The boxes of call-outs without a border that are selected or being drawn: their edge is shown, and is not in the picture.
    edges: Vec<Vec<PtF>>,
    accent: Hsla,
    /// Picture pixels of a logical pixel on the screen (see `Doc::reach_unit`).
    unit: f32,
}

/// The layer of one window: censor previews, shapes, text and the selected item's frame, drawn through `v` and cut to `clip` (window
/// coordinates). The snip on its monitor is `v = a.view(&m)` cut to the snip; the loupe is the same with a closer view in a small box.
/// `sources`: given when the view is zoomed, the captured screen is then drawn through it too.
pub fn layer(a: &Annot, v: View, clip: Bounds<Pixels>, win_w: f32, win_h: f32, accent: Hsla, sources: Option<&[Source]>) -> Div {
    let doc = &a.doc;
    let s = v.scale;
    let sel_l = clip;
    let (sx, sy, sw, sh) = (f32::from(sel_l.origin.x), f32::from(sel_l.origin.y), f32::from(sel_l.size.width), f32::from(sel_l.size.height));
    let bare = |it: &Item| match &it.kind {
        Kind::Boxed(b) if b.form.is_callout() && !b.geometry().border => Some(b.closed_outline()),
        _ => None,
    };
    let typed = doc.editing().filter(|id| Some(*id) != doc.selected);
    let edges = [doc.selected, typed].into_iter().flatten().filter_map(|id| doc.item(id)).chain(doc.draft.iter()).filter_map(bare).collect();
    let top = Paintable { edges, v, clip, sel: doc.sel, crop: doc.crop_draft, area: doc.area, fill: doc.fill_draft, selected: doc.selected.and_then(|id| doc.item(id)).map(|it| (it.clone(), doc.grips_of(it))), cropping: doc.cropping().is_some(), accent, unit: doc.reach_unit() };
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

    // `image` placed as `all`, of which only `cut` shows
    let clipped = |image: &Arc<RenderImage>, all: FRect, cut: FRect| {
        let (all, cut) = (lrect(&v, all), lrect(&v, cut));
        let whole = img(image.clone()).absolute().left(all.origin.x - cut.origin.x).top(all.origin.y - cut.origin.y).w(all.size.width).h(all.size.height).object_fit(ObjectFit::Fill);
        div().absolute().left(cut.origin.x).top(cut.origin.y).w(cut.size.width).h(cut.size.height).overflow_hidden().child(whole)
    };
    // where the whole bitmap of a piece would lie, its shown part being at `r`
    let uncropped = |r: FRect, scale: f32, shown: Shown, bitmap: &model::Bitmap| {
        let (l, t) = (r.l - shown.x as f32 * scale, r.t - shown.y as f32 * scale);
        FRect { l, t, r: l + bitmap.w as f32 * scale, b: t + bitmap.h as f32 * scale }
    };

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
        // a picture, or what covers: the text made before it goes under it (a censor only comes after a text it hides); a filled
        // rectangle covers too
        let filled = matches!(&it.kind, Kind::Boxed(b) if b.filled());
        if (it.kind.covers() || matches!(it.kind, Kind::Censor { .. }) || filled) && !texts.is_empty() {
            flush!();
        }
        match &it.kind {
            Kind::Piece { bitmap, .. } | Kind::Recolour { bitmap, .. } => {
                flush!();
                // (in crop mode the hidden part of the picture lies faded around the frame; on the screen only)
                if doc.cropping() == Some(it.id)
                    && let Kind::Piece { scale, shown, .. } = &it.kind
                    && let Some(image) = a.images.get(&bitmap.id)
                {
                    let r = it.picture_rect();
                    let all = uncropped(r, *scale, *shown, bitmap);
                    for part in model::subtract_rects(all, &[r]) {
                        inner = inner.child(clipped(image, all, part).opacity(0.35));
                    }
                }
                if let Some((image, place)) = a.piece_image(it) {
                    inner = inner.child(picture(&image, place));
                } else if let Some(image) = a.images.get(&bitmap.id) {
                    match &it.kind {
                        // (a piece not drawn yet, while it is dragged: its whole bitmap at its scale, cut off at its edges)
                        Kind::Piece { scale, shown, look, .. } if !it.kind.untouched() => {
                            let r = it.picture_rect();
                            let faded = f32::from(look.opacity) / 100.0;
                            inner = inner.child(clipped(image, uncropped(r, *scale, *shown, bitmap), r).opacity(faded));
                            // (the border goes with the edges; the shadow comes back with the drawn picture)
                            if let Some(dash) = look.border {
                                let (color, width) = (it.color, it.width);
                                let mut frame = Boxed::new(r.inflate(width / 2.0));
                                frame.look.dash = dash;
                                let border = canvas_of(Box::new(move |window, _| paint_box(window, &v, &frame, color, width)));
                                inner = inner.child(div().absolute().size_full().opacity(faded).child(border));
                            }
                        }
                        _ => inner = inner.child(picture(image, it.picture_rect())),
                    }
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
            Kind::Boxed(b) => {
                let open = doc.editor().filter(|_| doc.editing() == Some(it.id));
                let words = || {
                    let mut t = TextPaint::new(open, v, b.text_origin(it.width), b.layout.clone(), b.ink(it.color), None, accent);
                    t.turn = (b.angle != 0.0).then(|| (b.middle(), b.angle));
                    t
                };
                if b.as_picture() {
                    flush!();
                    if let Some((image, place)) = a.box_image(it, b) {
                        inner = inner.child(picture(&image, place));
                    }
                    // (the letters are in the picture: only the caret and the selection are painted over it)
                    if open.is_some() {
                        texts.push(text_of(TextPaint { letters: false, ..words() }));
                    }
                } else {
                    run.push(Op::Item { item: it.clone(), editing: false });
                    if b.has_text() || open.is_some() {
                        texts.push(text_of(words()));
                        // (what comes next goes over these letters)
                        boxed = true;
                    }
                }
            }
            Kind::Arrow(shape) | Kind::Line(shape) => {
                run.push(Op::Item { item: it.clone(), editing: false });
                let open = doc.editor().filter(|_| doc.editing() == Some(it.id));
                if shape.label.has_text() || open.is_some() {
                    flush!();
                    if shape.label.has_text()
                        && let Some((image, place)) = a.label_image(it, shape)
                    {
                        inner = inner.child(picture(&image, place));
                    }
                    // (the letters are in the picture: only the caret and the selection are painted over it)
                    if open.is_some() {
                        let at = shape.place_label(it.width);
                        let mut words = TextPaint::new(open, v, at.origin(), shape.label.layout.clone(), it.color, None, accent);
                        (words.turn, words.letters) = ((at.angle != 0.0).then_some((at.centre, at.angle)), false);
                        texts.push(text_of(words));
                        boxed = true;
                    }
                }
            }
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

/// A small picture of a rectangle in the look `look`, as the options show it.
pub fn box_choice_picture(look: BoxLook, color: Color) -> impl IntoElement {
    const WIDTH: f32 = 1.3;
    let paint = move |b: Bounds<Pixels>, _: (), window: &mut Window, _: &mut App| {
        let v = View { left: -f32::from(b.origin.x), top: -f32::from(b.origin.y), scale: 1.0 };
        let mut boxed = Boxed::new(FRect { l: 3.0, t: 2.0, r: SMALL_LINE.0 - 3.0, b: SMALL_LINE.1 - 2.0 });
        boxed.look = look;
        paint_box(window, &v, &boxed, color, WIDTH);
    };
    canvas(|_, _, _| (), paint).w(px(SMALL_LINE.0)).h(px(SMALL_LINE.1)).flex_shrink_0()
}

/// A piece's border in this style, as a small framed box: narrow enough to stand apart in a button of the strip at a piece.
pub fn border_picture(dash: crate::annot::line::Dash, color: Color) -> impl IntoElement {
    const SIZE: (f32, f32) = (18.0, 14.0);
    let paint = move |b: Bounds<Pixels>, _: (), window: &mut Window, _: &mut App| {
        let v = View { left: -f32::from(b.origin.x), top: -f32::from(b.origin.y), scale: 1.0 };
        let mut boxed = Boxed::new(FRect { l: 1.0, t: 1.0, r: SIZE.0 - 1.0, b: SIZE.1 - 1.0 });
        boxed.look.dash = dash;
        paint_box(window, &v, &boxed, color, 1.3);
    };
    canvas(|_, _, _| (), paint).w(px(SIZE.0)).h(px(SIZE.1)).flex_shrink_0()
}

/// A shape as the picker draws it, in a square of `size` logical px.
struct Icon {
    /// The closed outlines and open lines, and what is dotted: the box of a call-out without a border.
    solid: Vec<(Vec<PtF>, bool)>,
    dotted: Option<Vec<PtF>>,
}

fn icon_of(entry: &Entry, size: u32) -> Icon {
    let (w, h) = (size as f32, size as f32 * 0.82);
    // (a call-out leaves room for its tip)
    let (r, tip) = if entry.form.is_bubble() {
        (FRect { l: 1.0, t: 1.0, r: w - 1.0, b: h * 0.72 }, Some((w * 0.22, h - 0.5)))
    } else if entry.form.is_callout() {
        (FRect { l: w * 0.4, t: 1.0, r: w - 1.0, b: h * 0.66 }, Some((1.0, h - 1.0)))
    } else {
        (FRect { l: 1.0, t: 1.0, r: w - 1.0, b: h - 1.0 }, None)
    };
    let mut b = Boxed::of(Tool::Shape, entry.form, r);
    b.look.radius = if entry.rounded { h * 0.22 } else { 0.0 };
    if let Some(tip) = tip {
        b = b.with_tip(tip);
    }
    let down = (size as f32 - h) / 2.0;
    let moved = |v: Vec<PtF>| -> Vec<PtF> { v.into_iter().map(|p| (p.0, p.1 + down)).collect() };
    let g = b.geometry();
    let dotted = (!g.border).then(|| moved(vec![(r.l, r.t), (r.r, r.t), (r.r, r.b), (r.l, r.b), (r.l, r.t)]));
    let rings = if g.border { g.rings } else { Vec::new() };
    let solid = rings.into_iter().map(|v| (moved(v), true)).chain(g.lines.into_iter().map(|v| (moved(v), false))).collect();
    Icon { solid, dotted }
}

thread_local! {
    /// The pictures of the entries by size, made once: the overlay is painted on every movement of the pointer.
    static ICONS: RefCell<HashMap<(&'static str, u32), Rc<Icon>>> = RefCell::default();
}

pub fn shape_icon(entry: &'static Entry, size: u32, col: Hsla) -> impl IntoElement {
    let icon = ICONS.with(|all| all.borrow_mut().entry((entry.id, size)).or_insert_with(|| Rc::new(icon_of(entry, size))).clone());
    let paint = move |b: Bounds<Pixels>, _: (), window: &mut Window, _: &mut App| {
        let v = View { left: -f32::from(b.origin.x), top: -f32::from(b.origin.y), scale: 1.0 };
        let mut path = PathBuilder::stroke(px(1.2));
        for (line, closed) in &icon.solid {
            path.add_polygon(&line.iter().map(|p| lp(&v, *p)).collect::<Vec<_>>(), *closed);
        }
        if let Some(outline) = &icon.dotted {
            for side in outline.windows(2) {
                for (a, z) in model::dashed_segments(side[0], side[1], 1.5, 2.0) {
                    path.add_polygon(&[lp(&v, a), lp(&v, z)], false);
                }
            }
        }
        if let Ok(p) = path.build() {
            window.paint_path(p, col);
        }
    };
    canvas(|_, _, _| (), paint).w(px(size as f32)).h(px(size as f32)).flex_shrink_0()
}

/// A small picture of a line, `SMALL_LINE` in size.
const SMALL_LINE: (f32, f32) = (34.0, 18.0);

fn small_line(shape: Shape, head: f32, pattern: f32, col: Hsla) -> impl IntoElement {
    const WIDTH: f32 = 1.7;
    let paint = move |b: Bounds<Pixels>, _: (), window: &mut Window, _: &mut App| {
        let v = View { left: -f32::from(b.origin.x), top: -f32::from(b.origin.y), scale: 1.0 };
        paint_line(window, &v, &line::drawn_sized(&shape, WIDTH, head, pattern), WIDTH, col);
    };
    canvas(|_, _, _| (), paint).w(px(SMALL_LINE.0)).h(px(SMALL_LINE.1)).flex_shrink_0()
}

/// The ends of a small picture's line: level, or rising to show its route.
fn small_shape(look: Look, rising: bool) -> Shape {
    let (a, b) = if rising { ((4.0, 15.0), (30.0, 3.0)) } else { ((3.0, 9.0), (31.0, 9.0)) };
    let bends = if rising && look.route == Route::Curved { vec![(12.0, 6.0), (22.0, 12.0)] } else { Vec::new() };
    Shape { bends, ..Shape::new(a, b, look) }
}

/// One choice of the line options as a small line.
pub fn choice_picture(choice: Choice, col: Hsla) -> impl IntoElement {
    small_line(small_shape(Look::default().with(choice), matches!(choice, Choice::Route(_))), 10.0, 1.0, col)
}

/// Everything that is chosen, as one small line. (Smaller ends and closer dashes: all of it must fit.)
pub fn look_picture(look: Look, col: Hsla) -> impl IntoElement {
    small_line(small_shape(look, look.route != Route::Straight), 7.0, 0.5, col)
}

/// A choice of the strip at a line's text, drawn in 30 x 18: the line, and the text as a block. `steep`: the line stands upright, and
/// above and below are left and right of it.
pub fn label_choice_picture(choice: LabelChoice, steep: bool, col: Hsla) -> impl IntoElement {
    let paint = move |bounds: Bounds<Pixels>, _: (), window: &mut Window, _: &mut App| {
        let v = View { left: -f32::from(bounds.origin.x), top: -f32::from(bounds.origin.y), scale: 1.0 };
        let stroke = |window: &mut Window, a: PtF, b: PtF| strokes(window, &v, [[a, b].as_slice()], 1.5, false, col);
        let block = |window: &mut Window, l: f32, t: f32, w: f32, h: f32| {
            window.paint_quad(fill(lrect(&v, FRect { l, t, r: l + w, b: t + h }), col).corner_radii(px(1.)));
        };
        match choice {
            LabelChoice::Side(side) if steep => {
                if side == Side::On {
                    stroke(window, (15.0, 1.0), (15.0, 4.0));
                    stroke(window, (15.0, 14.0), (15.0, 17.0));
                    block(window, 13.3, 5.0, 3.4, 8.0);
                } else {
                    stroke(window, (15.0, 1.0), (15.0, 17.0));
                    block(window, if side == Side::Above { 8.6 } else { 18.0 }, 4.0, 3.4, 10.0);
                }
            }
            LabelChoice::Side(Side::On) => {
                stroke(window, (2.0, 9.0), (8.0, 9.0));
                stroke(window, (22.0, 9.0), (28.0, 9.0));
                block(window, 10.0, 7.3, 10.0, 3.4);
            }
            LabelChoice::Side(side) => {
                stroke(window, (2.0, 9.0), (28.0, 9.0));
                block(window, 10.0, if side == Side::Above { 3.0 } else { 11.6 }, 10.0, 3.4);
            }
            LabelChoice::Place(place) => {
                stroke(window, (2.0, 9.0), (28.0, 9.0));
                block(window, if place == Place::Left { 2.0 } else if place == Place::Right { 18.0 } else { 10.0 }, 3.0, 10.0, 3.4);
            }
            LabelChoice::Turn(_) => {
                stroke(window, (3.0, 16.0), (27.0, 4.0));
                let angle = -0.46;
                let corners = [(9.0, 3.5), (19.0, 3.5), (19.0, 6.9), (9.0, 6.9)].map(|p| lp(&v, crate::annot::boxed::turn(p, (14.0, 5.2), angle)));
                let mut pb = PathBuilder::fill();
                pb.add_polygon(&corners, true);
                if let Ok(p) = pb.build() {
                    window.paint_path(p, col);
                }
            }
            LabelChoice::Font(_) | LabelChoice::Size(_) => {}
        }
    };
    canvas(|_, _, _| (), paint).w(px(30.)).h(px(18.)).flex_shrink_0()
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
    /// Turned around this point by this angle (a rectangle's text).
    turn: Option<(PtF, f32)>,
    /// Off when the letters are in a picture already.
    letters: bool,
}

impl TextPaint {
    /// `open`: the editor, when this is the text being typed.
    fn new(open: Option<&Editor>, v: View, at: PtF, layout: Arc<Layout>, ink: Color, ground: Option<(FRect, Color, f32)>, accent: Hsla) -> TextPaint {
        // (on whole pixels, as in the file)
        let at = (at.0.round(), at.1.round());
        TextPaint { v, at, layout, ink, ground, caret: open.map(|e| e.caret()), selection: open.map(|e| e.selection()), accent, turn: None, letters: true }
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
        // (a turned box is no quad: it is painted as a path)
        let area = |window: &mut Window, l: f32, top: f32, r: f32, b: f32, col: Hsla| match t.turn {
            None => window.paint_quad(fill(rect(l, top, r, b), col)),
            Some((middle, angle)) => {
                let corners = [(l, top), (r, top), (r, b), (l, b)].map(|p| lp(&v, crate::annot::boxed::turn((t.at.0 + p.0, t.at.1 + p.1), middle, angle)));
                let mut pb = PathBuilder::fill();
                pb.add_polygon(&corners, true);
                if let Ok(p) = pb.build() {
                    window.paint_path(p, col);
                }
            }
        };
        for row in t.layout.rows.iter().filter(|_| t.letters) {
            for run in row.runs.iter().filter(|r| r.style.code) {
                area(window, run.x, row.top, run.x + run.width(), row.top + row.height, hsla_of(t.ink, CODE_GROUND));
            }
        }
        if let Some(sel) = t.selection.clone().filter(|r| !r.is_empty()) {
            for (l, top, r, b) in t.layout.selection_boxes(sel) {
                area(window, l, top, r, b, Hsla { a: 0.4, ..t.accent });
            }
        }
        for row in t.layout.rows.iter().filter(|_| t.letters) {
            for run in &row.runs {
                if run.text.trim().is_empty() && !run.style.strike {
                    continue;
                }
                let mut f = font(run.face.family());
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
                // (two logical pixels, whatever the zoom)
                area(window, x - s, row.top, x + s, row.top + row.height, hsla_of(t.ink, 1.0));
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
/// A crop handle, unlike the square resize ones: a dark bracket in a corner, a dark bar on a side, edged white to be seen on
/// anything.
fn paint_crop_mark(window: &mut Window, at: Point<Pixels>, h: Handle) {
    for r in model::crop_mark(h) {
        let bounds = Bounds::new(point(at.x + px(r.l), at.y + px(r.t)), size(px(r.width()), px(r.height())));
        window.paint_quad(quad(bounds, px(1.), hsla(0., 0., 0.1, 1.), px(1.), hsla(0., 0., 1., 1.), BorderStyle::Solid));
    }
}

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
        for edge in &f.edges {
            if let Some(p) = path_of(&edge.iter().map(|p| lp(&v, *p)).collect::<Vec<_>>(), false, 1.0) {
                window.paint_path(p, hsla(0., 0., 0.5, 0.8));
            }
        }
        if let Some((it, grips)) = &f.selected {
            match &it.kind {
                // (a turned rectangle's frame turns with it)
                Kind::Boxed(b) if b.angle != 0.0 => {
                    let out = 3.0 * f.unit + it.width / 2.0;
                    let frame = b.r.inflate(out);
                    let corners = [(frame.l, frame.t), (frame.r, frame.t), (frame.r, frame.b), (frame.l, frame.b), (frame.l, frame.t)];
                    let turned: Vec<PtF> = corners.into_iter().map(|p| b.to_picture(p)).collect();
                    for side in turned.windows(2) {
                        for (a, z) in model::dashed_segments(side[0], side[1], 6.0 * f.unit, 4.0 * f.unit) {
                            if let Some(p) = path_of(&[lp(&v, a), lp(&v, z)], false, 1.0) {
                                window.paint_path(p, f.accent);
                            }
                        }
                    }
                }
                _ => window.paint_quad(outline(lrect(&v, it.picture_rect().inflate(3.0 * f.unit)), f.accent, BorderStyle::Dashed)),
            }
            let upright = matches!(&it.kind, Kind::Arrow(s) | Kind::Line(s) if s.across());
            for &(grip, p) in grips {
                let at = lp(&v, p);
                let white = hsla(0., 0., 1., 1.);
                if f.cropping
                    && let Grip::Edge(h) = grip
                {
                    paint_crop_mark(window, at, h);
                    continue;
                }
                // (half its width and height, its corners, what it is filled with and its edge)
                let (w, h, round, ground, edge, line) = match grip {
                    Grip::Bend(_) => (5.5, 5.5, 5.5, white, 2.0, f.accent),
                    Grip::NewBend(_) => (4.5, 4.5, 4.5, f.accent, 1.5, white),
                    Grip::Middle if upright => (3.5, 10.0, 3.5, white, 1.5, f.accent),
                    Grip::Middle => (10.0, 3.5, 3.5, white, 1.5, f.accent),
                    Grip::Round => (4.0, 4.0, 4.0, f.accent, 1.5, white),
                    Grip::Rotate => (5.5, 5.5, 5.5, white, 2.0, f.accent),
                    _ => (4.5, 4.5, 2.0, white, 1.0, f.accent),
                };
                // (a call-out's tip: a diamond, unlike the square resize handles)
                if grip == Grip::Tip {
                    let (x, y, d) = (f32::from(at.x), f32::from(at.y), 6.5);
                    let corners = [(x - d, y), (x, y - d), (x + d, y), (x, y + d)].map(|(x, y)| point(px(x), px(y)));
                    let mut inside = PathBuilder::fill();
                    inside.add_polygon(&corners, true);
                    if let Ok(p) = inside.build() {
                        window.paint_path(p, f.accent);
                    }
                    if let Some(p) = path_of(&corners, true, 1.5) {
                        window.paint_path(p, white);
                    }
                    continue;
                }
                window.paint_quad(quad(Bounds::new(point(at.x - px(w), at.y - px(h)), size(px(w * 2.0), px(h * 2.0))), px(round), ground, px(edge), line, BorderStyle::Solid));
            }
        }
    });
}

fn paint_item(it: &Item, v: &View, s: f32, editing: bool, accent: Hsla, window: &mut Window) {
    let col = hsla_of(it.color, 1.0);
    let w = it.width / s;
    match &it.kind {
        Kind::Line(shape) | Kind::Arrow(shape) => paint_line(window, v, &line::drawn(shape, it.width), it.width, col),
        Kind::Boxed(b) => paint_box(window, v, b, it.color, it.width),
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

/// Where a polyline turns so sharply that the two strokes leave a notch between them (a curve's pieces do not).
fn is_corner(a: PtF, b: PtF, c: PtF) -> bool {
    let (u, v) = ((b.0 - a.0, b.1 - a.1), (c.0 - b.0, c.1 - b.1));
    u.0 * v.0 + u.1 * v.1 < 0.95 * u.0.hypot(u.1) * v.0.hypot(v.1)
}

/// Strokes of `width` picture pixels with round corners, as in the file. (The toolkit's strokes have flat ends and pointed corners: a
/// line is cut at its corners, and a dot goes on each.) `caps`: round ends too.
fn strokes<'a>(window: &mut Window, v: &View, lines: impl IntoIterator<Item = &'a [PtF]>, width: f32, caps: bool, col: Hsla) {
    let w = width / v.scale;
    let mut b = PathBuilder::stroke(px(w));
    let mut dots = Vec::new();
    for line in lines.into_iter().filter(|l| l.len() > 1) {
        let mut from = 0;
        for i in 1..line.len() {
            if i + 1 == line.len() || is_corner(line[i - 1], line[i], line[i + 1]) {
                let points: Vec<Point<Pixels>> = line[from..=i].iter().map(|p| lp(v, *p)).collect();
                b.add_polygon(&points, false);
                if i + 1 < line.len() {
                    dots.push(line[i]);
                }
                from = i;
            }
        }
        if caps {
            dots.extend([line[0], line[line.len() - 1]]);
        }
    }
    if let Ok(p) = b.build() {
        window.paint_path(p, col);
    }
    for p in dots {
        dot(window, lp(v, p), w / 2.0, col);
    }
}

/// A line or an arrow, the same geometry as in the file (see `raster::draw_line`).
fn paint_line(window: &mut Window, v: &View, d: &Drawn, width: f32, col: Hsla) {
    let closed = |points: &[PtF]| -> Vec<PtF> { points.iter().chain(points.first()).copied().collect() };
    match &d.pieces {
        Pieces::Solid => strokes(window, v, [d.shaft.as_slice()], width, true, col),
        Pieces::Cut(parts) => strokes(window, v, parts.iter().map(Vec::as_slice), width, true, col),
        Pieces::Dashes(dashes) => strokes(window, v, dashes.iter().map(Vec::as_slice), width, false, col),
        Pieces::Dots(dots) => dots.iter().for_each(|p| dot(window, lp(v, *p), width / v.scale / 2.0, col)),
    }
    for head in &d.heads {
        match head {
            Head::Filled(points) => {
                let mut pb = PathBuilder::fill();
                pb.add_polygon(&points.iter().map(|p| lp(v, *p)).collect::<Vec<_>>(), true);
                if let Ok(p) = pb.build() {
                    window.paint_path(p, col);
                }
                strokes(window, v, [closed(points).as_slice()], line::rim(width), true, col);
            }
            Head::Hollow(points) => strokes(window, v, [closed(points).as_slice()], line::thin(width), true, col),
            Head::Open(points) => strokes(window, v, [points.as_slice()], width, true, col),
            Head::Disc(c, r) => dot(window, lp(v, *c), r / v.scale, col),
        }
    }
}

/// A rectangle, the same geometry as in the file (see `raster::draw_box`).
fn paint_box(window: &mut Window, v: &View, b: &Boxed, color: Color, width: f32) {
    let col = hsla_of(color, 1.0);
    let w = width / v.scale;
    if b.is_plain() && b.form == Form::Ellipse {
        let (r, m) = (b.r, b.middle());
        let (rx, ry) = (r.width() / 2.0, r.height() / 2.0);
        let n = 96;
        let pts: Vec<Point<Pixels>> = (0..n)
            .map(|i| {
                let a = i as f32 / n as f32 * std::f32::consts::TAU;
                lp(v, (m.0 + rx * a.cos(), m.1 + ry * a.sin()))
            })
            .collect();
        if let Some(p) = path_of(&pts, true, w) {
            window.paint_path(p, col);
        }
        return;
    }
    if b.is_plain() {
        let r = lrect(v, b.r.inflate(width / 2.0));
        window.paint_quad(quad(r, px(0.), hsla(0., 0., 0., 0.), px(w), col, BorderStyle::Solid));
        return;
    }
    // (by the nonzero rule, as the file fills: the toolkit's own is even-odd, which leaves a gap where two parts overlap)
    let filled = |window: &mut Window, rings: &[Vec<PtF>], col: Hsla| {
        let mut pb = PathBuilder::fill().with_style(PathStyle::Fill(FillOptions { fill_rule: FillRule::NonZero }));
        for ring in rings {
            pb.add_polygon(&ring.iter().map(|p| lp(v, *p)).collect::<Vec<_>>(), true);
        }
        if let Ok(p) = pb.build() {
            window.paint_path(p, col);
        }
    };
    if let Some((rings, ground)) = b.ground_area() {
        filled(window, &rings, hsla_of(ground, 1.0));
    }
    let paint = hsla_of(b.look.paint.unwrap_or(color), 1.0);
    match b.inside(width) {
        Some(Inside::Area(rings)) => filled(window, &rings, paint),
        // (a few lines to a path: the toolkit counts a path's corners in 16 bits)
        Some(Inside::Lines { lines, width }) => lines.chunks(16).for_each(|c| strokes(window, v, c.iter().map(Vec::as_slice), width, true, paint)),
        Some(Inside::Dots { at, r }) => at.iter().for_each(|p| dot(window, lp(v, *p), r / v.scale, paint)),
        None => {}
    }
    match b.border(width) {
        Pieces::Solid | Pieces::Cut(_) => {
            let (rings, lines) = b.edges();
            let mut path = PathBuilder::stroke(px(w));
            for (line, closed) in rings.iter().map(|r| (r, true)).chain(lines.iter().map(|l| (l, false))) {
                path.add_polygon(&line.iter().map(|p| lp(v, *p)).collect::<Vec<_>>(), closed);
            }
            if let Ok(p) = path.build() {
                window.paint_path(p, col);
            }
        }
        Pieces::Dashes(dashes) => strokes(window, v, dashes.iter().map(Vec::as_slice), width, false, col),
        Pieces::Dots(dots) => dots.iter().for_each(|p| dot(window, lp(v, *p), w / 2.0, col)),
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

    use super::{Annot, CensorMode, FRect, Kind, Monitor, Rect, Source};
    use crate::annot::model::{Color, Tool};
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
    fn the_tools_key_lets_go_of_the_arrow_before_the_next_ones_colour() {
        let mut a = Annot::new(Rect::new(0, 0, 400, 400), Rect::new(0, 0, 500, 500), 1.0);
        let (red, blue) = (Color(255, 0, 0), Color(0, 0, 255));
        let arrow = |a: &mut Annot, y: f32| {
            a.gesture.press_counted(&mut a.doc, (50.0, y), false, 1);
            a.gesture.released(&mut a.doc, (200.0, y), false);
        };
        a.pick_tool(Tool::Arrow);
        a.doc.set_color(red);
        arrow(&mut a, 50.0);
        a.panel = Some(super::Options::Line);
        a.pick_tool(Tool::Arrow);
        assert!(a.doc.selected.is_none() && a.panel.is_none());
        a.doc.set_color(blue);
        arrow(&mut a, 150.0);
        assert_eq!(a.doc.items.iter().map(|i| i.color).collect::<Vec<_>>(), [red, blue]);
        // the select tool keeps it, to go on with
        a.pick_tool(Tool::Select);
        assert_eq!(a.doc.selected, Some(a.doc.items[1].id));
    }

    #[test]
    fn the_shape_button_opens_the_picker_and_a_choice_closes_it_and_escape_closes_only_it() {
        let mut a = Annot::new(Rect::new(0, 0, 400, 300), Rect::new(0, 0, 1920, 1080), 1.0);
        a.picker_button();
        assert_eq!((a.doc.tool, a.panel), (Tool::Shape, Some(super::Options::Shapes)));
        a.picker_button();
        assert_eq!(a.panel, None, "the same button again");
        a.picker_button();
        assert!(a.escape() && a.panel.is_none() && a.doc.tool == Tool::Shape);
        assert!(!a.escape(), "now the snip");
        // a selected triangle stays one when another shape is chosen
        let it = a.doc.new_item(Kind::shape(FRect { l: 10.0, t: 10.0, r: 90.0, b: 90.0 }, a.doc.shape, 1.0));
        let id = a.doc.add(it.clone());
        a.doc.selected = Some(id);
        a.picker_button();
        a.choose_shape(crate::annot::shapes::entry_named("hexagon").unwrap());
        assert_eq!((a.panel, a.doc.selected, a.doc.shape.id), (None, None, "hexagon"));
        assert_eq!(a.doc.item(id), Some(&it));
        // the key picks the tool without the picker
        a.pick_tool(Tool::Rect);
        a.pick_tool(Tool::Shape);
        assert_eq!((a.panel, a.doc.shape.id), (None, "hexagon"));
    }

    #[test]
    fn escape_drops_the_drag_then_closes_the_line_options_then_lets_go_of_the_line() {
        let mut a = Annot::new(Rect::new(0, 0, 400, 400), Rect::new(0, 0, 500, 500), 1.0);
        a.doc.tool = Tool::Arrow;
        a.gesture.press_counted(&mut a.doc, (50.0, 50.0), false, 1);
        a.gesture.released(&mut a.doc, (200.0, 50.0), false);
        assert!(a.doc.selected.is_some());
        a.panel = Some(super::Options::Line);
        a.gesture.press_counted(&mut a.doc, (200.0, 50.0), false, 1);
        assert!(a.escape() && !a.gesture.active() && a.panel.is_some(), "the drag");
        assert!(a.escape() && a.panel.is_none() && a.doc.selected.is_some(), "the panel, and nothing else");
        assert!(a.escape() && a.doc.selected.is_none());
        assert!(!a.escape(), "now the snip");
    }

    #[test]
    fn a_censor_beyond_the_screen_gets_no_preview_instead_of_a_wrong_one() {
        let src = sources();
        let mut a = Annot::new(Rect::new(100, 100, 140, 140), Rect::new(100, 100, 140, 140), 1.0);
        let id = censor_item(&mut a, FRect { l: 300.0, t: 300.0, r: 320.0, b: 320.0 }, CensorMode::Blur);
        a.refresh_patches(&src);
        assert!(!a.patches.contains_key(&id));
    }

    fn named_arrow(a: &mut Annot) -> u32 {
        a.doc.tool = Tool::Arrow;
        a.gesture.press_counted(&mut a.doc, (50.0, 200.0), false, 1);
        a.gesture.released(&mut a.doc, (350.0, 200.0), false);
        let id = a.doc.selected.unwrap();
        a.doc.edit_text(id);
        a.doc.type_text("place order");
        a.doc.finish_edit();
        id
    }

    #[test]
    fn the_strip_of_a_piece_stands_above_it_else_below_and_is_gone_while_dragging_or_with_a_panel_open() {
        let monitors = [Monitor { rect: Rect::new(0, 0, 1920, 1080), scale: 1.0 }];
        let mut a = Annot::new(Rect::new(0, 0, 1920, 900), monitors[0].rect, 1.0);
        a.bar = Rect::new(600, 912, 1370, 1000);
        assert!(a.piece_strip(&monitors).is_none());
        a.insert(Frame::filled(200, 100, [9, 9, 9, 255]));
        let piece = a.doc.items[0].picture_rect();
        let shown = a.piece_strip(&monitors).expect("a selected piece");
        assert!(shown.strip.bottom <= piece.t as i32 && shown.strip.intersect(&a.bar).is_empty(), "above: {:?}", shown.strip);
        // at the top of the screen there is no room above
        a.doc.nudge((0.0, -2000.0));
        let piece = a.doc.items[0].picture_rect();
        let below = a.piece_strip(&monitors).unwrap().strip;
        assert!(below.top >= piece.b as i32, "below: {below:?}");
        a.panel = Some(super::Options::Buffer);
        assert!(a.piece_strip(&monitors).is_none());
        assert!(a.escape() && a.panel.is_none() && a.doc.selected.is_some(), "the panel alone");
        let middle = ((piece.l + piece.r) / 2.0, (piece.t + piece.b) / 2.0);
        a.gesture.press(&mut a.doc, middle, false);
        assert!(a.piece_strip(&monitors).is_none(), "while the button is down");
        a.gesture.released(&mut a.doc, middle, false);
        assert!(a.escape() && a.piece_strip(&monitors).is_none());
    }

    #[test]
    fn the_strip_shows_for_a_selected_named_line_only_and_escape_closes_its_card_first() {
        let monitors = [crate::snip::geom::Monitor { rect: Rect::new(0, 0, 500, 500), scale: 1.0 }];
        let mut a = Annot::new(Rect::new(0, 0, 400, 400), Rect::new(0, 0, 500, 500), 1.0);
        assert!(a.label_strip(&monitors).is_none());
        let id = named_arrow(&mut a);
        let shown = a.label_strip(&monitors).expect("a named arrow");
        // above the text and the line
        assert!((shown.strip.bottom as f32) < shown.placed.centre.1 - shown.placed.h / 2.0, "{:?} {:?}", shown.strip, shown.placed);
        // not while typing, not with the line options open, not while a drag is under way
        a.doc.edit_text(id);
        assert!(a.label_strip(&monitors).is_none());
        a.doc.finish_edit();
        a.panel = Some(super::Options::Line);
        assert!(a.label_strip(&monitors).is_none());
        a.panel = None;
        let at = shown.placed.centre;
        a.gesture.press_counted(&mut a.doc, at, false, 1);
        assert!(a.label_strip(&monitors).is_none());
        a.gesture.released(&mut a.doc, at, false);
        // the card first, then the selection
        a.panel = Some(super::Options::Text);
        assert!(a.escape() && a.panel.is_none() && a.doc.selected == Some(id));
        assert!(a.escape() && a.doc.selected.is_none());
        assert!(a.label_strip(&monitors).is_none());
    }

    #[test]
    fn the_picture_of_a_lines_text_is_kept_until_something_of_it_changes() {
        let mut a = Annot::new(Rect::new(0, 0, 400, 400), Rect::new(0, 0, 500, 500), 1.0);
        let id = named_arrow(&mut a);
        let image = |a: &Annot| {
            let it = a.doc.item(id).unwrap();
            let Kind::Arrow(s) = &it.kind else { panic!() };
            a.label_image(it, s).unwrap()
        };
        let (first, at) = image(&a);
        assert!(Arc::ptr_eq(&first, &image(&a).0));
        a.doc.nudge((10.0, 0.0));
        let (moved, now) = image(&a);
        assert!(Arc::ptr_eq(&first, &moved) && now.l == at.l + 10.0, "moved by whole pixels: the same picture elsewhere");
        a.doc.choose_label(crate::annot::line::LabelChoice::Side(crate::annot::line::Side::Below));
        assert!(image(&a).1.t > at.t);
        a.doc.set_color(Color(0, 0, 255));
        assert!(!Arc::ptr_eq(&first, &image(&a).0));
        assert_eq!(a.take_retired().len(), 2, "those replaced are let go of");
    }

    #[test]
    fn the_strip_keeps_clear_of_the_bar_where_it_stands_after_the_snip_changed() {
        let monitors = [crate::snip::geom::Monitor { rect: Rect::new(0, 0, 800, 600), scale: 1.0 }];
        let mut a = Annot::new(Rect::new(0, 0, 400, 400), Rect::new(0, 0, 800, 600), 1.0);
        named_arrow(&mut a);
        let free = a.label_strip(&monitors).unwrap().strip;
        a.bar = free;
        a.doc.sel = Rect::new(0, 0, 780, 580);
        let shown = a.label_strip(&monitors).unwrap();
        assert!(shown.strip.intersect(&a.bar).is_empty() && shown.card.intersect(&a.bar).is_empty(), "{:?} {:?}", shown.strip, a.bar);
    }

    #[test]
    fn a_tool_letter_picks_its_tool_and_the_named_line_keeps_its_text() {
        let mut a = Annot::new(Rect::new(0, 0, 400, 400), Rect::new(0, 0, 500, 500), 1.0);
        let id = named_arrow(&mut a);
        a.pick_tool(Tool::of_letter('r').unwrap());
        assert_eq!((a.doc.tool, a.doc.editing(), a.doc.selected), (Tool::Rect, None, None));
        let Kind::Arrow(s) = &a.doc.item(id).unwrap().kind else { panic!() };
        assert_eq!(s.label.text, "place order");
    }

    #[test]
    fn above_and_below_are_named_left_and_right_on_a_steep_line() {
        use crate::annot::line::{LabelChoice, Side};
        for (side, level, steep) in [(Side::Above, "Above the line", "Left of the line"), (Side::Below, "Below the line", "Right of the line")] {
            assert_eq!((crate::text::label_choice(LabelChoice::Side(side), false), crate::text::label_choice(LabelChoice::Side(side), true)), (level, steep));
        }
    }
}
